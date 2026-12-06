//! Save state names as RomM's own clients write them: Argosy's
//! `<game> [<time>].state0` and `.state.auto`, and the web player's `<game> [<time>].state`.

use std::time::{Duration, UNIX_EPOCH};

use crate::saves::STATE_SLOTS;

/// What a state's name says: RomP's slot, the playthrough it belongs to (none for the
/// game's own), and when it was written, in ms since 1970 (UTC).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateName {
    pub slot: &'static str,
    pub playthrough: Option<String>,
    pub written_ms: Option<i64>,
}

/// A part of a state's name, with nothing in it that could be read as its time or a path.
pub fn safe(part: &str) -> String {
    part.trim()
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:*?\"<>|[]".contains(c) {
                '-'
            } else {
                c
            }
        })
        .collect()
}

/// The name a state of `slot` goes to RomM under. RomP's slots 1 to 5 are the shared 0 to 4.
pub fn state_name(base: &str, playthrough: Option<&str>, slot: &str, written_ms: i64) -> String {
    let base = safe(base);
    let ms = written_ms.max(0);
    let secs = u64::try_from(ms / 1000).unwrap_or_default();
    let iso = crate::sync::iso_utc(UNIX_EPOCH + Duration::from_secs(secs));
    let time = iso[..19].replace('T', "_").replace(':', "-");
    let ext = match slot
        .strip_prefix("slot-")
        .and_then(|n| n.parse::<u8>().ok())
    {
        Some(n) => format!("state{}", n.saturating_sub(1)),
        None => "state.auto".to_string(),
    };
    let channel = playthrough
        .map(|p| format!(".{}", safe(p)))
        .unwrap_or_default();
    format!("{base} [{time}-{:03}]{channel}.{ext}", ms % 1000)
}

pub fn parse_state_name(name: &str) -> Option<StateName> {
    let (rest, slot) = if let Some(rest) = name.strip_suffix(".state.auto") {
        (rest, STATE_SLOTS[0])
    } else {
        let (rest, number) = name.rsplit_once(".state")?;
        let index = if number.is_empty() {
            0
        } else if number.bytes().all(|b| b.is_ascii_digit()) {
            number.parse::<usize>().ok()?
        } else {
            return None;
        };
        (rest, *STATE_SLOTS.get(index + 1)?)
    };
    // The first bracket holding a time, as Argosy reads it: a game's own name may have others.
    let tagged = rest.match_indices(" [").find_map(|(start, _)| {
        let (inner, after) = rest[start + 2..].split_once(']')?;
        let written = parse_time(inner)?;
        let playthrough = match after {
            "" => None,
            _ => Some(after.strip_prefix('.')?.to_string()),
        };
        Some((written, playthrough))
    });
    let (written_ms, playthrough) = match tagged {
        Some((written, playthrough)) => (Some(written), playthrough),
        None => (None, None),
    };
    Some(StateName {
        slot,
        playthrough: playthrough.filter(|p| !p.eq_ignore_ascii_case("autosave")),
        written_ms,
    })
}

/// `yyyy-MM-dd_HH-mm-ss` (Argosy) or `yyyy-MM-dd HH-mm-ss` (the web player), with `-SSS` or not.
fn parse_time(text: &str) -> Option<i64> {
    if !matches!(text.len(), 19 | 23) || !matches!(text.as_bytes().get(10), Some(b'_' | b' ')) {
        return None;
    }
    let millis = match text.get(19..) {
        Some("") => String::new(),
        Some(ms) => format!(".{}", ms.strip_prefix('-')?),
        None => return None,
    };
    let iso = format!(
        "{}T{}{millis}Z",
        &text[..10],
        text[11..19].replace('-', ":")
    );
    crate::sync::parse_iso(&iso)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_romms_clients() {
        let at = crate::sync::parse_iso("2026-11-06T01:02:03.456Z").unwrap();
        assert_eq!(
            state_name("Zelda", None, "auto", at),
            "Zelda [2026-11-06_01-02-03-456].state.auto"
        );
        assert_eq!(
            state_name("Zelda", None, "slot-1", at),
            "Zelda [2026-11-06_01-02-03-456].state0"
        );
        assert_eq!(
            state_name("Zelda", None, "slot-5", at),
            "Zelda [2026-11-06_01-02-03-456].state4"
        );
        assert_eq!(
            state_name("Zelda", Some("Disc 2"), "slot-2", at),
            "Zelda [2026-11-06_01-02-03-456].Disc 2.state1"
        );
        assert_eq!(
            state_name("A/B [x]", None, "slot-1", at),
            "A-B -x- [2026-11-06_01-02-03-456].state0"
        );
    }

    #[test]
    fn every_clients_names_read_back() {
        let p = |n| parse_state_name(n).map(|s| (s.slot, s.playthrough, s.written_ms));
        let ms = crate::sync::parse_iso;
        assert_eq!(
            p("Zelda [2026-10-19_15-00-58].state0"),
            Some(("slot-1", None, ms("2026-10-19T15:00:58Z")))
        );
        assert_eq!(
            p("Zelda [2026-10-23 13-29-53-473].state"),
            Some(("slot-1", None, ms("2026-10-23T13:29:53.473Z")))
        );
        assert_eq!(
            p("Zelda [2026-11-06_00-14-31].AUTOSAVE.state.auto"),
            Some(("auto", None, ms("2026-11-06T00:14:31Z")))
        );
        assert_eq!(
            p("Zelda [2026-11-06_00-14-31].challenge.state2"),
            Some((
                "slot-3",
                Some("challenge".into()),
                ms("2026-11-06T00:14:31Z")
            ))
        );
        assert_eq!(p("Zelda.state4"), Some(("slot-5", None, None)));
        assert_eq!(p("Zelda [2026-11-06_00-14-31].state7"), None);
        assert_eq!(p("Zelda [bad].state0").map(|s| s.1), Some(None));
        assert_eq!(p("notes.txt"), None);
    }

    #[test]
    fn brackets_in_a_name_dont_hide_its_time() {
        let at = crate::sync::parse_iso("2026-11-06T01:02:03.456Z").unwrap();
        let name = state_name("Game (Disc 1) [!]", Some("Game (Disc 2) [!]"), "slot-1", at);
        let parsed = parse_state_name(&name).unwrap();
        assert_eq!(
            (parsed.playthrough.as_deref(), parsed.written_ms),
            (Some("Game (Disc 2) -!-"), Some(at))
        );
        assert_eq!(
            parse_state_name("Zelda [!] [2026-11-06_00-14-31].state0")
                .unwrap()
                .written_ms,
            crate::sync::parse_iso("2026-11-06T00:14:31Z")
        );
    }

    #[test]
    fn a_built_name_reads_back() {
        let at = crate::sync::parse_iso("2026-11-06T01:02:03.456Z").unwrap();
        let parsed = parse_state_name(&state_name(
            "Mario 3 [v1.1]",
            Some("Disc 2.v2"),
            "slot-4",
            at,
        ))
        .unwrap();
        assert_eq!(
            (
                parsed.slot,
                parsed.playthrough.as_deref(),
                parsed.written_ms
            ),
            ("slot-4", Some("Disc 2.v2"), Some(at))
        );
    }
}
