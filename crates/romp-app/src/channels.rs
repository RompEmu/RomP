// Nothing calls these yet; the sync in the next task uses them.
#![allow(dead_code)]

use crate::romm::snapshots::{Channel, Snapshot};
use crate::saves::{owns, STATE_SLOTS};
use std::collections::BTreeMap;

/// `SAVE_SLOT_MAX_LENGTH` in RomM's `backend/models/assets.py`; the server refuses longer labels.
const LABEL_MAX_CHARS: usize = 255;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Item {
    Save,
    State(String),
}

#[derive(Debug, Default, PartialEq)]
pub struct Decision {
    pub take: Vec<Item>,
    pub push: Vec<Item>,
    pub conflicts: Vec<Item>,
}

/// One side's content: the save's hash and each of RomP's slots' hashes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Content {
    pub save: Option<String>,
    pub states: BTreeMap<String, String>,
}

fn all_items() -> Vec<Item> {
    std::iter::once(Item::Save)
        .chain(STATE_SLOTS.iter().map(|s| Item::State(s.to_string())))
        .collect()
}

fn value<'a>(content: &'a Content, item: &Item) -> Option<&'a str> {
    match item {
        Item::Save => content.save.as_deref(),
        Item::State(slot) => content.states.get(slot).map(String::as_str),
    }
}

/// Spec section 4. `held_remote` and `held_local` differ only in the save (clock-only saves).
pub fn decide(
    held_remote: &Content,
    held_local: &Content,
    here: &Content,
    current: &Content,
) -> Decision {
    let mut out = Decision::default();
    for item in all_items() {
        let (mine, theirs) = (value(here, &item), value(current, &item));
        if mine == theirs {
            continue;
        }
        // A save is never sent or taken as a removal: a missing one comes back, a new one goes up.
        if item == Item::Save {
            match (mine, theirs) {
                (None, _) => {
                    out.take.push(item);
                    continue;
                }
                (_, None) => {
                    out.push.push(item);
                    continue;
                }
                _ => {}
            }
        }
        let changed_here = mine != value(held_local, &item);
        let changed_there = theirs != value(held_remote, &item);
        match (changed_here, changed_there) {
            (false, false) => {}
            (false, true) => out.take.push(item),
            (true, false) => out.push.push(item),
            (true, true) => out.conflicts.push(item),
        }
    }
    out
}

/// Spec section 7 step 3: with no held record, a differing save is a conflict, a differing state is pushed.
pub fn decide_adoption(here: &Content, current: &Content) -> Decision {
    let mut out = Decision::default();
    for item in all_items() {
        match (&item, value(here, &item), value(current, &item)) {
            (_, mine, theirs) if mine == theirs => {}
            (_, None, Some(_)) => out.take.push(item),
            (_, Some(_), None) => out.push.push(item),
            (Item::Save, _, _) => out.conflicts.push(item),
            _ => out.push.push(item),
        }
    }
    out
}

/// The bank to send for RomP's core: `current`'s slots with RomP's own (`STATE_SLOTS`) replaced by `here`.
pub fn merged_bank(
    current: &BTreeMap<String, String>,
    here: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut bank: BTreeMap<String, String> = current
        .iter()
        .filter(|(slot, _)| !STATE_SLOTS.contains(&slot.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    for slot in STATE_SLOTS {
        if let Some(hash) = here.get(slot) {
            bank.insert(slot.to_string(), hash.clone());
        }
    }
    bank
}

fn cut(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

pub fn channel_label(variant: Option<&str>) -> String {
    cut(variant.unwrap_or("default"), LABEL_MAX_CHARS)
}

pub fn own_line_label(label: &str, save_emulator: &str) -> String {
    let suffix = format!(" (RomP {save_emulator})");
    let room = LABEL_MAX_CHARS.saturating_sub(suffix.chars().count());
    format!("{}{suffix}", cut(label, room))
}

/// Own channels only, matched on label without case; the oldest wins, and the first among equals.
pub fn pick_channel<'a>(channels: &'a [Channel], label: &str) -> Option<&'a Channel> {
    let wanted = label.to_lowercase();
    channels
        .iter()
        .filter(|c| c.is_own && c.label.to_lowercase() == wanted)
        .reduce(|best, c| {
            if c.created_at < best.created_at {
                c
            } else {
                best
            }
        })
}

/// Spec section 2, "Another emulator's line".
pub fn another_emulators(current: Option<&Snapshot>, save_emulator: &str, card_game: bool) -> bool {
    let Some(save) = current.and_then(|s| s.save.as_ref()) else {
        return false;
    };
    if save.format.as_deref() == Some("neutral") && !card_game {
        return true;
    }
    match save.emulator.as_deref().or(save.core.as_deref()) {
        Some(tag) => !owns(save_emulator, Some(tag)),
        None => false,
    }
}

pub fn content_of(snapshot: Option<&Snapshot>, core: &str) -> Content {
    let Some(snapshot) = snapshot else {
        return Content::default();
    };
    let states = snapshot
        .states
        .get(core)
        .map(|slots| {
            slots
                .iter()
                .filter(|(slot, _)| STATE_SLOTS.contains(&slot.as_str()))
                .map(|(slot, s)| (slot.clone(), s.content_hash.clone().unwrap_or_default()))
                .collect()
        })
        .unwrap_or_default();
    Content {
        save: snapshot.save.as_ref().and_then(|s| s.content_hash.clone()),
        states,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::romm::snapshots::{SnapshotSave, SnapshotState};

    fn c(save: Option<&str>, states: &[(&str, &str)]) -> Content {
        Content {
            save: save.map(String::from),
            states: states
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }

    fn st(slot: &str) -> Item {
        Item::State(slot.to_string())
    }

    fn d(take: Vec<Item>, push: Vec<Item>, conflicts: Vec<Item>) -> Decision {
        Decision {
            take,
            push,
            conflicts,
        }
    }

    #[test]
    fn decide_table() {
        let base = c(Some("s0"), &[("auto", "a0"), ("slot-1", "b0")]);
        let rows: Vec<(&str, Content, Content, Content, Content, Decision)> = vec![
            (
                "nothing differs",
                base.clone(),
                base.clone(),
                base.clone(),
                base.clone(),
                d(vec![], vec![], vec![]),
            ),
            (
                "only romm changed save",
                base.clone(),
                base.clone(),
                base.clone(),
                c(Some("s1"), &[("auto", "a0"), ("slot-1", "b0")]),
                d(vec![Item::Save], vec![], vec![]),
            ),
            (
                "only here changed slot-1",
                base.clone(),
                base.clone(),
                c(Some("s0"), &[("auto", "a0"), ("slot-1", "b1")]),
                base.clone(),
                d(vec![], vec![st("slot-1")], vec![]),
            ),
            (
                "save here, auto on romm",
                base.clone(),
                base.clone(),
                c(Some("s1"), &[("auto", "a0"), ("slot-1", "b0")]),
                c(Some("s0"), &[("auto", "a1"), ("slot-1", "b0")]),
                d(vec![st("auto")], vec![Item::Save], vec![]),
            ),
            (
                "both changed differently",
                base.clone(),
                base.clone(),
                c(Some("s1"), &[("auto", "a0"), ("slot-1", "b0")]),
                c(Some("s2"), &[("auto", "a0"), ("slot-1", "b0")]),
                d(vec![], vec![], vec![Item::Save]),
            ),
            (
                "both changed the same",
                base.clone(),
                base.clone(),
                c(Some("s1"), &[("auto", "a0"), ("slot-1", "b0")]),
                c(Some("s1"), &[("auto", "a0"), ("slot-1", "b0")]),
                d(vec![], vec![], vec![]),
            ),
            (
                "slot gone from romm",
                base.clone(),
                base.clone(),
                base.clone(),
                c(Some("s0"), &[("auto", "a0")]),
                d(vec![st("slot-1")], vec![], vec![]),
            ),
            (
                "slot gone here",
                base.clone(),
                base.clone(),
                c(Some("s0"), &[("auto", "a0")]),
                base.clone(),
                d(vec![], vec![st("slot-1")], vec![]),
            ),
            (
                "clock-only save: here equals held local, held remote differs",
                c(Some("r"), &[]),
                c(Some("l"), &[]),
                c(Some("l"), &[]),
                c(Some("r"), &[]),
                d(vec![], vec![], vec![]),
            ),
            (
                "slots come out in slot order, save first",
                c(Some("s0"), &[]),
                c(Some("s0"), &[]),
                c(Some("s1"), &[("slot-2", "x"), ("auto", "y")]),
                c(Some("s0"), &[]),
                d(vec![], vec![Item::Save, st("auto"), st("slot-2")], vec![]),
            ),
            (
                "save missing here comes back",
                c(Some("s0"), &[]),
                c(Some("s0"), &[]),
                c(None, &[]),
                c(Some("s0"), &[]),
                d(vec![Item::Save], vec![], vec![]),
            ),
            (
                "save missing here and changed on romm comes back",
                c(Some("s0"), &[]),
                c(Some("s0"), &[]),
                c(None, &[]),
                c(Some("s1"), &[]),
                d(vec![Item::Save], vec![], vec![]),
            ),
            (
                "save missing on both is nothing",
                c(Some("s0"), &[]),
                c(Some("s0"), &[]),
                c(None, &[]),
                c(None, &[]),
                d(vec![], vec![], vec![]),
            ),
            (
                "save missing on romm is pushed, not a conflict",
                c(Some("s0"), &[]),
                c(Some("s0"), &[]),
                c(Some("s1"), &[]),
                c(None, &[]),
                d(vec![], vec![Item::Save], vec![]),
            ),
            (
                "save missing on romm and unchanged here is pushed",
                c(Some("s0"), &[]),
                c(Some("s0"), &[]),
                c(Some("s0"), &[]),
                c(None, &[]),
                d(vec![], vec![Item::Save], vec![]),
            ),
            (
                "equal content with a stale held remote is nothing",
                c(Some("s0"), &[("auto", "a0")]),
                c(Some("s0"), &[("auto", "a0")]),
                c(Some("s0"), &[("auto", "a1")]),
                c(Some("s0"), &[("auto", "a1")]),
                d(vec![], vec![], vec![]),
            ),
            (
                "equal content when only romm moved is nothing",
                c(Some("s0"), &[("auto", "a0")]),
                c(Some("s0"), &[("auto", "a1")]),
                c(Some("s0"), &[("auto", "a1")]),
                c(Some("s0"), &[("auto", "a1")]),
                d(vec![], vec![], vec![]),
            ),
            (
                "state conflict",
                c(None, &[("auto", "a0")]),
                c(None, &[("auto", "a0")]),
                c(None, &[("auto", "a1")]),
                c(None, &[("auto", "a2")]),
                d(vec![], vec![], vec![st("auto")]),
            ),
            (
                "slot removed here and changed on romm conflicts",
                c(None, &[("auto", "a0")]),
                c(None, &[("auto", "a0")]),
                c(None, &[]),
                c(None, &[("auto", "a1")]),
                d(vec![], vec![], vec![st("auto")]),
            ),
            (
                "slot new and equal on both sides is nothing",
                c(None, &[]),
                c(None, &[]),
                c(None, &[("auto", "a1")]),
                c(None, &[("auto", "a1")]),
                d(vec![], vec![], vec![]),
            ),
            (
                "held remote save differs from held local and save changed here pushes",
                c(Some("r"), &[]),
                c(Some("l"), &[]),
                c(Some("l2"), &[]),
                c(Some("r"), &[]),
                d(vec![], vec![Item::Save], vec![]),
            ),
        ];
        for (name, hr, hl, here, cur, want) in rows {
            assert_eq!(decide(&hr, &hl, &here, &cur), want, "{name}");
        }
    }

    #[test]
    fn adoption_table() {
        let rows = vec![
            (
                "differing save conflicts",
                c(Some("a"), &[]),
                c(Some("b"), &[]),
                d(vec![], vec![], vec![Item::Save]),
            ),
            (
                "differing state pushes",
                c(Some("a"), &[("auto", "x")]),
                c(Some("a"), &[("auto", "y")]),
                d(vec![], vec![st("auto")], vec![]),
            ),
            (
                "equal is nothing",
                c(Some("a"), &[("auto", "x")]),
                c(Some("a"), &[("auto", "x")]),
                d(vec![], vec![], vec![]),
            ),
            (
                "current empty pushes everything here",
                c(Some("a"), &[("auto", "x")]),
                c(None, &[]),
                d(vec![], vec![Item::Save, st("auto")], vec![]),
            ),
            (
                "save only on romm takes",
                c(None, &[]),
                c(Some("a"), &[]),
                d(vec![Item::Save], vec![], vec![]),
            ),
            (
                "slot only on romm takes",
                c(None, &[]),
                c(None, &[("slot-2", "q")]),
                d(vec![st("slot-2")], vec![], vec![]),
            ),
            (
                "slot only here pushes",
                c(None, &[("slot-3", "q")]),
                c(None, &[]),
                d(vec![], vec![st("slot-3")], vec![]),
            ),
        ];
        for (name, here, cur, want) in rows {
            assert_eq!(decide_adoption(&here, &cur), want, "{name}");
        }
    }

    #[test]
    fn merged_bank_keeps_slots_that_are_not_ours() {
        let map = |p: &[(&str, &str)]| -> BTreeMap<String, String> {
            p.iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect()
        };
        let got = merged_bank(
            &map(&[("0", "a"), ("auto", "b"), ("slot-1", "c")]),
            &map(&[("auto", "x")]),
        );
        assert_eq!(got, map(&[("0", "a"), ("auto", "x")]));
    }

    fn channel(id: &str, label: &str, own: bool, at: &str) -> Channel {
        Channel {
            id: id.into(),
            label: label.into(),
            is_own: own,
            is_hardcore: false,
            rom_file_id: None,
            created_at: at.into(),
            current: None,
        }
    }

    #[test]
    fn pick_channel_table() {
        let chans = vec![
            channel("theirs", "default", false, "2020-01-01T00:00:00Z"),
            channel("new", "Default", true, "2024-01-01T00:00:00Z"),
            channel("old", "default", true, "2023-01-01T00:00:00Z"),
            channel("other", "other", true, "2019-01-01T00:00:00Z"),
        ];
        let id = |c: Option<&Channel>| c.map(|c| c.id.clone());
        assert_eq!(id(pick_channel(&chans, "default")), Some("old".into()));
        assert_eq!(id(pick_channel(&chans[..1], "default")), None);
        assert_eq!(
            id(pick_channel(&chans[1..2], "DEFAULT")),
            Some("new".into())
        );
        let tie = vec![
            channel("first", "x", true, "2023-01-01T00:00:00Z"),
            channel("second", "x", true, "2023-01-01T00:00:00Z"),
        ];
        assert_eq!(id(pick_channel(&tie, "x")), Some("first".into()));
    }

    #[test]
    fn labels() {
        assert_eq!(channel_label(None), "default");
        assert_eq!(channel_label(Some("hard")), "hard");
        assert_eq!(own_line_label("default", "mgba"), "default (RomP mgba)");
        let long = "é".repeat(300);
        assert_eq!(channel_label(Some(&long)).chars().count(), LABEL_MAX_CHARS);
        let own = own_line_label(&long, "mgba");
        assert_eq!(own.chars().count(), LABEL_MAX_CHARS);
        assert!(own.ends_with(" (RomP mgba)"));
    }

    fn snap(emulator: Option<&str>, core: Option<&str>, format: Option<&str>) -> Snapshot {
        Snapshot {
            id: 1,
            kind: "channel".into(),
            parent_snapshot_id: None,
            channel_id: None,
            device: None,
            is_hardcore: false,
            is_pinned: false,
            created_at: "2024-01-01T00:00:00Z".into(),
            save: Some(SnapshotSave {
                id: 2,
                content_hash: Some("h".into()),
                shape: None,
                format: format.map(String::from),
                emulator: emulator.map(String::from),
                core: core.map(String::from),
                download_path: String::new(),
            }),
            states: BTreeMap::new(),
        }
    }

    #[test]
    fn another_emulators_table() {
        let rows = [
            ("no current", None, false, false),
            ("owned", Some(snap(Some("mgba"), None, None)), false, false),
            (
                "other emulator",
                Some(snap(Some("snes9x"), None, None)),
                false,
                true,
            ),
            (
                "falls back to core",
                Some(snap(None, Some("snes9x"), None)),
                false,
                true,
            ),
            (
                "no tags is ours",
                Some(snap(None, None, None)),
                false,
                false,
            ),
            (
                "neutral counts",
                Some(snap(Some("mgba"), None, Some("neutral"))),
                false,
                true,
            ),
            (
                "neutral on a card game",
                Some(snap(Some("mgba"), None, Some("neutral"))),
                true,
                false,
            ),
        ];
        for (name, s, card, want) in rows {
            assert_eq!(another_emulators(s.as_ref(), "mgba", card), want, "{name}");
        }
    }

    #[test]
    fn content_of_takes_only_our_slots_of_the_core() {
        let mut s = snap(None, None, None);
        let state = |h: Option<&str>| SnapshotState {
            id: 1,
            content_hash: h.map(String::from),
            download_path: String::new(),
            screenshot: None,
        };
        s.states.insert(
            "mgba".into(),
            BTreeMap::from([
                ("auto".into(), state(Some("a"))),
                ("slot-1".into(), state(None)),
                ("0".into(), state(Some("z"))),
            ]),
        );
        s.states.insert(
            "other".into(),
            BTreeMap::from([("auto".into(), state(Some("q")))]),
        );
        let got = content_of(Some(&s), "mgba");
        assert_eq!(got, c(Some("h"), &[("auto", "a"), ("slot-1", "")]));
        assert_eq!(content_of(None, "mgba"), Content::default());
    }
}
