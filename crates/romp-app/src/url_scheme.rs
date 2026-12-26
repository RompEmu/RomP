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

/// Points `romm://` links at this RomP, for this user only. Done at each start, as the folder
/// can move.
#[cfg(windows)]
pub fn register() {
    if let Err(e) = std::env::current_exe()
        .and_then(|exe| register_in(r"Software\Classes\romm", &exe).map_err(std::io::Error::other))
    {
        tracing::warn!("registering romm:// links: {e}");
    }
}

#[cfg(not(windows))]
pub fn register() {}

#[cfg(windows)]
fn register_in(key: &str, exe: &Path) -> windows_registry::Result<()> {
    use windows_registry::CURRENT_USER;

    let open = format!(r"{key}\shell\open\command");
    let current = CURRENT_USER
        .open(&open)
        .and_then(|command| command.get_string(""))
        .ok();
    let wanted = command(exe);
    if current.as_deref() == Some(&*wanted) || !may_replace(current.as_deref()) {
        return Ok(());
    }
    let scheme = CURRENT_USER.create(key)?;
    scheme.set_string("", "URL:RomM")?;
    scheme.set_string("URL Protocol", "")?;
    CURRENT_USER
        .create(format!(r"{key}\DefaultIcon"))?
        .set_string("", format!("\"{}\",0", exe.display()))?;
    CURRENT_USER.create(open)?.set_string("", wanted)
}

/// `--` keeps a link with quotes in it from adding options, such as a core to load.
#[cfg(any(windows, test))]
fn command(exe: &Path) -> String {
    format!("\"{}\" -- \"%1\"", exe.display())
}

/// Whether RomP may take the links over: from no app, a RomP, or an app that's gone. Another
/// RomM app that has them keeps them.
#[cfg(any(windows, test))]
fn may_replace(current: Option<&str>) -> bool {
    let Some(current) = current.map(str::trim).filter(|c| !c.is_empty()) else {
        return true;
    };
    let Some((program, _)) = current
        .strip_prefix('"')
        .and_then(|rest| rest.split_once('"'))
    else {
        return false;
    };
    let program = Path::new(program);
    program
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("romp.exe"))
        || !program.exists()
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
    fn links_are_taken_only_from_a_romp_or_an_app_that_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let app = |name: &str| format!("\"{}\" \"%1\"", dir.path().join(name).display());
        for name in ["other.exe", "romp.exe"] {
            std::fs::write(dir.path().join(name), "").unwrap();
        }
        assert!(may_replace(None));
        assert!(may_replace(Some("")));
        assert!(may_replace(Some(&app("romp.exe"))));
        assert!(may_replace(Some(&app("gone.exe"))));
        assert!(!may_replace(Some(&app("other.exe"))));
        assert!(!may_replace(Some("other.exe %1")));
    }

    #[cfg(windows)]
    #[test]
    fn the_registry_follows_a_moved_folder() {
        use windows_registry::CURRENT_USER;

        let key = format!(r"Software\Classes\romp-test-{}", std::process::id());
        let registered = || {
            CURRENT_USER
                .open(format!(r"{key}\shell\open\command"))
                .and_then(|k| k.get_string(""))
                .unwrap()
        };
        for exe in [r"C:\RomP\romp.exe", r"D:\My Games\romp.exe"] {
            register_in(&key, Path::new(exe)).unwrap();
            assert_eq!(registered(), command(Path::new(exe)));
        }
        let scheme = CURRENT_USER.open(&key).unwrap();
        assert_eq!(scheme.get_string("URL Protocol").unwrap(), "");
        CURRENT_USER.remove_tree(&key).unwrap();
    }
}
