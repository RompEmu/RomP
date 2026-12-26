//! Tells Windows that RomP opens `romm://` links. The release is a zip with no installer to do
//! it. On macOS `Info.plist` does, and on Linux the `.desktop` file.

#[cfg(any(windows, test))]
use std::path::Path;

/// Read only the game id. Match the authority and path before URL normalization
/// so credentials, ports and paths such as /other/../123 cannot become play links.
pub fn game_in(link: &str) -> Option<i64> {
    const PREFIX: &str = "romm://play/";
    let (prefix, rest) = link.split_at_checked(PREFIX.len())?;
    if !prefix.eq_ignore_ascii_case(PREFIX)
        || link.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let id = rest.split(['?', '#']).next()?;
    if !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    id.parse().ok().filter(|&id| id > 0)
}

#[cfg(windows)]
pub mod windows;

#[cfg(any(windows, test))]
const PROG_ID: &str = "RomP.romm";

/// `--` keeps a link with quotes in it from adding options, such as a core to load.
#[cfg(any(windows, test))]
fn command(exe: &Path) -> String {
    format!("\"{}\" -- \"%1\"", exe.display())
}

/// An existing command belongs to RomP only if it matches the command we
/// write. A missing or inaccessible program may be on a disconnected drive.
#[cfg(any(windows, test))]
fn ours(current: &str, exe: &Path) -> bool {
    if current == command(exe) {
        return true;
    }
    let Some(program) = current
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix(r#"" -- "%1""#))
    else {
        return false;
    };
    !program.contains('"')
        && Path::new(program)
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("romp.exe"))
}

#[cfg(any(windows, test))]
#[derive(Debug, PartialEq)]
enum Registration {
    // No other handler. Maintain RomP's direct registration as the zip moves.
    Direct,
    // The player picked RomP in Windows Default Apps.
    Selected,
    // Leave the current app alone and offer to open Default Apps.
    Ask,
}

#[cfg(any(windows, test))]
fn registration(current: Option<&str>, choice: Option<&str>, exe: &Path) -> Registration {
    if let Some(id) = choice {
        if id.eq_ignore_ascii_case(PROG_ID) {
            return Registration::Selected;
        }
        if !id.eq_ignore_ascii_case("romm") {
            return Registration::Ask;
        }
    }
    match current {
        None => Registration::Direct,
        Some(cmd) if ours(cmd, exe) => Registration::Direct,
        _ => Registration::Ask,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_game_from_a_play_link() {
        assert_eq!(game_in("ROMM://PLAY/123"), Some(123));
        assert_eq!(game_in("romm://play/123"), Some(123));
        assert_eq!(game_in("romm://play/123?save_id=456"), Some(123));
    }

    #[test]
    fn ignores_anything_else() {
        for link in [
            "",
            "123",
            "https://play/123",
            "romm://install/123",
            "romm://play",
            "romm://play/",
            "romm://play/0",
            "romm://play/-1",
            "romm://play/+1",
            "romm://play/12/3",
            "romm://play/../123x",
            "romm://play/../123",
            "romm://play/4/%2e%2e/123",
            "romm://user:pass@play/123",
            "romm://@play/123",
            "romm://play:80/123",
            "romm://play:/123",
            "romm://play/123/",
            "romm://play/1\n23",
            "romm://play/123?x=\r",
            "romm://play/123 ",
            "romm://play/99999999999999999999",
        ] {
            assert_eq!(game_in(link), None, "{link}");
        }
    }

    #[test]
    fn the_link_is_only_ever_an_argument() {
        assert_eq!(
            command(Path::new("C:/My Games/romp.exe")),
            r#""C:/My Games/romp.exe" -- "%1""#
        );
    }

    #[test]
    fn only_a_romp_command_follows_a_moved_folder() {
        let exe = Path::new("D:/Games/romp.exe");
        let old = command(Path::new("C:/Old/romp.exe"));
        assert_eq!(registration(None, None, exe), Registration::Direct);
        assert_eq!(registration(Some(&old), None, exe), Registration::Direct);
        for other in [
            "",
            "other.exe %1",
            r#""C:/Other/romp.exe" "%1""#,
            r#""E:/Other/app.exe" -- "%1""#,
        ] {
            assert_eq!(registration(Some(other), None, exe), Registration::Ask);
        }
    }

    #[test]
    fn a_windows_choice_takes_precedence_over_the_scheme() {
        let exe = Path::new("D:/Games/romp.exe");
        assert_eq!(
            registration(Some(&command(exe)), Some("Other.App"), exe),
            Registration::Ask
        );
        assert_eq!(
            registration(None, Some("Other.App"), exe),
            Registration::Ask
        );
        assert_eq!(
            registration(Some("other.exe %1"), Some(PROG_ID), exe),
            Registration::Selected
        );
    }
}
