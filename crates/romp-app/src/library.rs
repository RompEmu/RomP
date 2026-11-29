//! RomM's own library folder, when this computer can open it: RomM runs here, or its library
//! is mounted here. Games found in it play from it. RomP only ever reads it.

use crate::layout::PlannedFile;
use crate::romm::types::RomFile;
use std::path::{Component, Path, PathBuf};

/// Where RomM keeps a file, under its library folder. RomM names the place from the library's
/// top, such as `roms/psx/Game`, so both of its folder layouts land right.
pub fn file_in(root: &Path, file: &RomFile) -> Option<PathBuf> {
    let rel = Path::new(&file.file_path).join(&file.file_name);
    let safe =
        !file.file_name.is_empty() && rel.components().all(|c| matches!(c, Component::Normal(_)));
    safe.then(|| root.join(rel))
}

fn is_there(root: &Path, file: &RomFile) -> bool {
    let size = file.file_size_bytes.max(0) as u64;
    file_in(root, file)
        .and_then(|path| std::fs::metadata(path).ok())
        .is_some_and(|found| found.is_file() && found.len() == size)
}

/// Whether every one of these files is in the folder, at the size RomM gives. The size stands
/// in for a hash, which a disc image is too slow to take each time a game's page opens.
pub fn holds(root: &Path, files: &[PlannedFile]) -> bool {
    !files.is_empty() && files.iter().all(|f| is_there(root, &f.file))
}

/// Whether the folder is laid out as RomM lays out a library: `roms` at the top, or inside
/// each console's folder.
pub fn looks_like_romm(root: &Path) -> bool {
    if root.join("roms").is_dir() {
        return true;
    }
    std::fs::read_dir(root).is_ok_and(|entries| {
        entries
            .flatten()
            .any(|entry| entry.path().join("roms").is_dir())
    })
}

/// Whether a game's recorded place is inside the folder, so RomM's and not RomP's to delete.
pub fn contains(root: &Path, path: &Path) -> bool {
    !root.as_os_str().is_empty() && path.starts_with(root)
}

/// What a game's cover says: whether it can be played from this computer now, and whether that
/// is from RomM's folder. `inside` is whether its place is in the folder that is set, `open`
/// whether that folder can be opened.
pub fn marks(downloaded: bool, inside: bool, open: bool) -> (bool, bool) {
    (downloaded && (open || !inside), open && inside)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_in_a_folder_that_cant_be_opened_is_only_on_the_server_for_now() {
        assert_eq!(marks(true, false, false), (true, false), "RomP's own copy");
        assert_eq!(marks(true, true, true), (true, true), "in RomM's folder");
        assert_eq!(
            marks(true, true, false),
            (false, false),
            "folder not mounted"
        );
        assert_eq!(marks(false, false, true), (false, false));
    }

    fn file(path: &str, name: &str, size: i64) -> RomFile {
        RomFile {
            id: 1,
            file_name: name.into(),
            file_path: path.into(),
            file_size_bytes: size,
            missing_from_fs: false,
            sha1_hash: None,
            category: None,
        }
    }

    fn planned(file: RomFile) -> PlannedFile {
        PlannedFile {
            rel_path: PathBuf::from(&file.file_name),
            file,
        }
    }

    fn library_with(rel: &str, bytes: &[u8]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
        dir
    }

    #[test]
    fn a_file_is_where_romm_says_under_the_folder() {
        let root = Path::new("/mnt/romm");
        assert_eq!(
            file_in(root, &file("roms/snes", "Game.sfc", 1)),
            Some(PathBuf::from("/mnt/romm/roms/snes/Game.sfc"))
        );
        assert_eq!(
            file_in(root, &file("snes/roms/Game/hack", "Hack.sfc", 1)),
            Some(PathBuf::from("/mnt/romm/snes/roms/Game/hack/Hack.sfc"))
        );
    }

    #[test]
    fn a_path_that_leaves_the_folder_is_refused() {
        let root = Path::new("/mnt/romm");
        assert_eq!(file_in(root, &file("roms/../../etc", "passwd", 1)), None);
        assert_eq!(file_in(root, &file("/etc", "passwd", 1)), None);
        assert_eq!(file_in(root, &file("roms/snes", "", 1)), None);
        assert_eq!(file_in(root, &file("roms/snes", "../x.sfc", 1)), None);
    }

    #[test]
    fn a_game_is_held_when_every_file_is_there_at_romms_size() {
        let dir = library_with("roms/psx/Game/Game.cue", b"cue!");
        std::fs::write(dir.path().join("roms/psx/Game/Game.bin"), b"track").unwrap();
        let cue = planned(file("roms/psx/Game", "Game.cue", 4));
        let bin = planned(file("roms/psx/Game", "Game.bin", 5));
        assert!(holds(dir.path(), &[cue.clone(), bin.clone()]));
        let missing = planned(file("roms/psx/Game", "Other.bin", 5));
        assert!(!holds(dir.path(), &[cue.clone(), missing]));
        let wrong_size = planned(file("roms/psx/Game", "Game.bin", 6));
        assert!(!holds(dir.path(), &[cue, wrong_size]));
        assert!(!holds(dir.path(), &[]));
    }

    #[test]
    fn a_folder_that_is_gone_holds_nothing() {
        let game = planned(file("roms/snes", "Game.sfc", 4));
        assert!(!holds(Path::new("/nowhere/at/all"), &[game]));
        assert!(!looks_like_romm(Path::new("/nowhere/at/all")));
    }

    #[test]
    fn a_folder_named_like_the_game_is_not_the_game() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("roms/snes/Game.sfc")).unwrap();
        assert!(!holds(
            dir.path(),
            &[planned(file("roms/snes", "Game.sfc", 0))]
        ));
    }

    #[test]
    fn both_of_romms_layouts_look_like_a_library() {
        let top = library_with("roms/snes/Game.sfc", b"x");
        assert!(looks_like_romm(top.path()));
        let per_console = library_with("snes/roms/Game.sfc", b"x");
        assert!(looks_like_romm(per_console.path()));
        let other = library_with("photos/cat.jpg", b"x");
        assert!(!looks_like_romm(other.path()));
    }

    #[test]
    fn only_places_inside_the_folder_are_romms() {
        let root = Path::new("/mnt/romm");
        assert!(contains(root, Path::new("/mnt/romm/roms/snes/Game.sfc")));
        assert!(!contains(root, Path::new("/mnt/romm-other/Game.sfc")));
        assert!(!contains(Path::new(""), Path::new("/mnt/romm/Game.sfc")));
    }
}
