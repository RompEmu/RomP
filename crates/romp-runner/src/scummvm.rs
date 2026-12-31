use crate::state::write_atomic;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// ScummVM puts scummvm.ini in its system directory. Its saved paths take
/// precedence over the save directory supplied by the frontend.
pub fn prepare_dirs(system: &Path, game: &Path) -> io::Result<(PathBuf, PathBuf)> {
    let shared = system.join("scummvm_libretro");
    let config = game.join("scummvm-config");
    // Only this folder is packed into the save ZIP.
    let saves = game.join("scummvm");
    fs::create_dir_all(&saves)?;
    fs::create_dir_all(&config)?;

    let ini = config.join("scummvm.ini");
    let local = read_settings(&ini)?;
    // Import preferences once, without changing the old shared file.
    let previous = match local {
        Some(ref settings) => settings,
        None => &read_settings(&shared.join("scummvm.ini"))?.unwrap_or_default(),
    };
    let settings = game_settings(previous, &shared, &saves)?;
    if local.as_ref() != Some(&settings) {
        write_atomic(&ini, settings.as_bytes())?;
    }
    Ok((config, saves))
}

fn read_settings(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(settings) => Ok(Some(settings)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn game_settings(previous: &str, shared: &Path, saves: &Path) -> io::Result<String> {
    let assets = shared.join("scummvm");
    let mut defaults = vec![
        ("savepath", saves.to_owned()),
        ("themepath", assets.join("theme")),
        ("extrapath", assets.join("extra")),
        ("soundfont", assets.join("extra").join("Roland_SC-55.sf2")),
    ];
    let mut settings = String::new();
    let mut global = false;
    let mut insert = None;
    for line in previous.trim_start_matches('\u{feff}').lines() {
        let trimmed = line.trim();
        if let Some((key, value)) = trimmed.split_once('=') {
            let key = key.trim();
            // A target can override the global save path too. Let every
            // target use the same directory for this copy of the game.
            if key.eq_ignore_ascii_case("savepath") {
                continue;
            }
            if global {
                let path = Path::new(value.trim());
                if key.eq_ignore_ascii_case("libretro_playlist_path") && path == shared {
                    continue;
                }
                if let Some(i) = defaults
                    .iter()
                    .position(|(name, _)| key.eq_ignore_ascii_case(name))
                {
                    // Keep custom resource paths, but repair paths after a move.
                    if !path.exists() {
                        continue;
                    }
                    defaults.remove(i);
                }
            }
        }
        settings.push_str(line);
        settings.push('\n');
        if trimmed.starts_with('[') {
            global = trimmed.eq_ignore_ascii_case("[scummvm]");
            if global {
                insert = Some(settings.len());
            }
        }
    }
    let at = insert.unwrap_or_else(|| {
        settings.push_str("[scummvm]\n");
        settings.len()
    });
    let mut paths = String::new();
    for (name, path) in defaults {
        let Some(value) = path.to_str().filter(|s| !s.contains(['\n', '\r'])) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid ScummVM path",
            ));
        };
        paths.push_str(&format!("{name}={value}\n"));
    }
    settings.insert_str(at, &paths);
    Ok(settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_loom_versions_keeps_their_slots_and_settings_separate() {
        let root = tempfile::tempdir().unwrap();
        let system = root.path().join("system");
        let shared = system.join("scummvm_libretro");
        let mac = root.path().join("mac");
        let dos = root.path().join("dos");
        let old_saves = mac.join("scummvm");
        fs::create_dir_all(&old_saves).unwrap();
        fs::write(old_saves.join("loom.s00"), b"Mac").unwrap();
        fs::create_dir_all(&shared).unwrap();
        let legacy = format!(
            "[scummvm]\r\nsavepath={}\r\nsubtitles=true\r\n[loom]\r\nSavePath = {}\r\nengineid=scumm\r\n",
            old_saves.display(), old_saves.display()
        );
        fs::write(shared.join("scummvm.ini"), &legacy).unwrap();

        let (config, saves) = prepare_dirs(&system, &dos).unwrap();
        assert_eq!(saves, dos.join("scummvm"));
        assert!(!config.starts_with(&saves));
        let ini = config.join("scummvm.ini");
        let text = fs::read_to_string(&ini).unwrap();
        assert_eq!(text.to_lowercase().matches("savepath").count(), 1);
        assert!(text.contains(&format!("savepath={}\n", saves.display())));
        assert!(text.contains("subtitles=true\n[loom]\nengineid=scumm"));
        assert!(!text.contains(old_saves.to_str().unwrap()));
        fs::write(saves.join("loom.s00"), b"DOS").unwrap();
        fs::write(&ini, text.replace("subtitles=true", "subtitles=false")).unwrap();

        let (other, slots) = prepare_dirs(&system, &mac).unwrap();
        assert_ne!(other, config);
        assert_eq!(fs::read(slots.join("loom.s00")).unwrap(), b"Mac");
        assert_eq!(
            prepare_dirs(&system, &dos).unwrap(),
            (config, saves.clone())
        );
        assert_eq!(fs::read(saves.join("loom.s00")).unwrap(), b"DOS");
        assert!(fs::read_to_string(ini).unwrap().contains("subtitles=false"));
        assert_eq!(
            fs::read_to_string(shared.join("scummvm.ini")).unwrap(),
            legacy
        );
    }

    #[test]
    fn new_games_use_shared_resources_and_repair_a_moved_save_path() {
        let root = tempfile::tempdir().unwrap();
        let system = root.path().join("system");
        let assets = system.join("scummvm_libretro").join("scummvm");
        fs::create_dir_all(assets.join("theme")).unwrap();
        fs::create_dir_all(assets.join("extra")).unwrap();
        let game = root.path().join("game");
        let (config, _) = prepare_dirs(&system, &game).unwrap();
        let ini = config.join("scummvm.ini");
        let settings = fs::read_to_string(&ini).unwrap();
        assert!(settings.starts_with("[scummvm]\n"));
        assert!(settings.contains(&format!("extrapath={}\n", assets.join("extra").display())));
        assert!(settings.contains(&format!("themepath={}\n", assets.join("theme").display())));
        let soundfont = assets.join("extra").join("Roland_SC-55.sf2");
        assert!(settings.contains(&format!("soundfont={}\n", soundfont.display())));
        assert!(!config.join("scummvm").exists());

        let moved = root.path().join("new location");
        fs::rename(&game, &moved).unwrap();
        let (config, saves) = prepare_dirs(&system, &moved).unwrap();
        let settings = fs::read_to_string(config.join("scummvm.ini")).unwrap();
        assert!(settings.contains(&format!("savepath={}\n", saves.display())));
    }
}
