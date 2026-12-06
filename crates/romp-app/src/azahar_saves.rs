//! A 3DS game's saves, kept by Azahar as folders, travel to RomM as one zip.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// The folder in a game's save folder that Azahar keeps everything in.
pub const FOLDER: &str = "Azahar";
const TITLES: [&str; 2] = ["sdmc", "Nintendo 3DS"];

/// Whether a `/`-separated path, relative to Azahar's folder, is a file in a game's save data
/// or extra data: `sdmc/Nintendo 3DS/<a>/<b>/title/<hi>/<lo>/data/…` or `…/<b>/extdata/…`.
fn is_save_file(name: &str) -> bool {
    let parts: Vec<&str> = name.split('/').collect();
    let plain = |p: &&str| !p.is_empty() && *p != "." && *p != ".." && !p.contains('\\');
    if !parts.iter().all(plain) || parts.len() < 5 || parts[..2] != TITLES {
        return false;
    }
    match parts[4] {
        "title" => parts.len() > 8 && parts[7] == "data",
        "extdata" => parts.len() > 5,
        _ => false,
    }
}

fn dirs(path: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect();
    found.sort();
    found
}

/// Every `title/<hi>/<lo>/<leaf>` and `extdata` folder in Azahar's folder; `leaf` picks
/// `data` (saves) or `content` (installed games).
fn title_folders(azahar: &Path, leaf: &str) -> Vec<PathBuf> {
    let ids = azahar.join(TITLES[0]).join(TITLES[1]);
    let mut found = Vec::new();
    for a in dirs(&ids) {
        for b in dirs(&a) {
            for hi in dirs(&b.join("title")) {
                for lo in dirs(&hi) {
                    found.push(lo.join(leaf));
                }
            }
            if leaf == "data" {
                found.push(b.join("extdata"));
            }
        }
    }
    found.retain(|p| p.is_dir());
    found
}

pub(crate) fn files_in(dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            files_in(&entry.path(), out)?;
        } else if kind.is_file() {
            out.push(entry.path());
        }
    }
    Ok(())
}

/// The game's save files, by their names in a zip, sorted.
fn save_files(azahar: &Path) -> io::Result<Vec<(String, Vec<u8>)>> {
    let mut files = Vec::new();
    for folder in title_folders(azahar, "data") {
        files_in(&folder, &mut files)?;
    }
    let mut named: Vec<(String, PathBuf)> = files
        .into_iter()
        .filter_map(|path| {
            let parts: Vec<String> = path
                .strip_prefix(azahar)
                .ok()?
                .components()
                .map(|c| c.as_os_str().to_str().map(String::from))
                .collect::<Option<_>>()?;
            Some((parts.join("/"), path))
        })
        .filter(|(name, _)| is_save_file(name))
        .collect();
    named.sort();
    named
        .into_iter()
        .map(|(name, path)| Ok((name, std::fs::read(path)?)))
        .collect()
}

/// The game's saves as a zip that comes out the same whenever they haven't changed: sorted,
/// with fixed times and permissions. `None` when there are none.
pub fn pack(azahar: &Path) -> io::Result<Option<Vec<u8>>> {
    zip_files(&save_files(azahar)?)
}

pub(crate) fn zip_files(files: &[(String, Vec<u8>)]) -> io::Result<Option<Vec<u8>>> {
    if files.is_empty() {
        return Ok(None);
    }
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .last_modified_time(zip::DateTime::default())
        .unix_permissions(0o644);
    let mut out = io::Cursor::new(Vec::new());
    let mut zip = zip::ZipWriter::new(&mut out);
    for (name, body) in files {
        zip.start_file(name.as_str(), options)
            .map_err(io::Error::other)?;
        zip.write_all(body)?;
    }
    zip.finish().map_err(io::Error::other)?;
    Ok(Some(out.into_inner()))
}

/// Packs the game's saves into `zip`, writing it only when they changed. With no saves, any
/// zip there is left as it is.
/// The zip there is kept whenever it holds the same files, however it was packed, so a
/// save downloaded from RomM stays as it came and nothing is compressed for nothing.
pub fn pack_into(azahar: &Path, zip: &Path) -> io::Result<()> {
    let files = save_files(azahar)?;
    let unchanged = std::fs::read(zip)
        .ok()
        .and_then(|bytes| read_zip(&bytes).ok())
        .is_some_and(|mut there| {
            there.sort();
            there == files
        });
    if unchanged {
        return Ok(());
    }
    match zip_files(&files)? {
        Some(bytes) => crate::saves::replace_file(zip, &bytes),
        None => Ok(()),
    }
}

/// The files of a save zip, refused whole if any entry lies outside a game's saves.
pub fn read_zip(bytes: &[u8]) -> io::Result<Vec<(String, Vec<u8>)>> {
    let bad = |why: String| io::Error::new(io::ErrorKind::InvalidData, why);
    let mut archive =
        zip::ZipArchive::new(io::Cursor::new(bytes)).map_err(|e| bad(e.to_string()))?;
    let mut files = Vec::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| bad(e.to_string()))?;
        let name = entry.name().map_err(|e| bad(e.to_string()))?.to_string();
        if entry.is_dir() {
            continue;
        }
        if !is_save_file(&name) {
            return Err(bad(format!("{name} isn't a 3DS save")));
        }
        let mut body = Vec::new();
        entry.read_to_end(&mut body)?;
        files.push((name, body));
    }
    Ok(files)
}

/// Puts a save zip's files in place of the game's saves. Installed games stay; a zip with
/// anything other than saves changes nothing.
pub fn unpack(azahar: &Path, bytes: &[u8]) -> io::Result<()> {
    let files = read_zip(bytes)?;
    for folder in title_folders(azahar, "data") {
        std::fs::remove_dir_all(folder)?;
    }
    for (name, body) in files {
        let path = azahar.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, body)?;
    }
    Ok(())
}

/// Removes the games Azahar installed from CIAs, keeping their saves.
pub fn remove_installed(azahar: &Path) -> io::Result<()> {
    for folder in title_folders(azahar, "content") {
        std::fs::remove_dir_all(folder)?;
    }
    Ok(())
}

/// Frees the space a deleted game's CIA installs took, for the game and each file it was
/// started with. Its saves stay.
pub fn remove_installed_for_game(save_dir: &Path) {
    let variants = std::fs::read_dir(save_dir.join(crate::saves::VARIANTS))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path());
    for game in std::iter::once(save_dir.to_path_buf()).chain(variants) {
        if let Err(e) = remove_installed(&game.join(FOLDER)) {
            tracing::warn!("removing installed 3DS games in {}: {e}", game.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const SAVE: &str = "sdmc/Nintendo 3DS/0000/0000/title/00040000/00055d00/data/00000001/main";
    const EXTDATA: &str = "sdmc/Nintendo 3DS/0000/0000/extdata/00000000/0000055d/00000000/00000001";
    const INSTALLED: &str =
        "sdmc/Nintendo 3DS/0000/0000/title/00040000/00055d00/content/00000000.app";

    fn put(root: &Path, name: &str, body: &[u8]) {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }

    fn names(zip: &[u8]) -> Vec<String> {
        let archive = zip::ZipArchive::new(std::io::Cursor::new(zip)).unwrap();
        archive
            .file_names()
            .map(|n| n.unwrap().into_owned())
            .collect()
    }

    fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(&mut out);
        for (name, body) in entries {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(body).unwrap();
        }
        zip.finish().unwrap();
        out.into_inner()
    }

    #[test]
    fn no_saves_means_no_zip() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(pack(dir.path()).unwrap(), None);
        assert_eq!(pack(&dir.path().join("missing")).unwrap(), None);
        put(dir.path(), INSTALLED, b"game");
        put(dir.path(), "shaders/vulkan/cache", b"x");
        assert_eq!(pack(dir.path()).unwrap(), None);
    }

    #[test]
    fn packing_twice_gives_the_same_bytes() {
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SAVE, b"save");
        put(dir.path(), EXTDATA, b"extra");
        let first = pack(dir.path()).unwrap().unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(3600);
        for name in [SAVE, EXTDATA] {
            let file = std::fs::File::options()
                .write(true)
                .open(dir.path().join(name))
                .unwrap();
            file.set_modified(later).unwrap();
        }
        assert_eq!(pack(dir.path()).unwrap().unwrap(), first);
    }

    #[test]
    fn only_saves_go_in() {
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SAVE, b"save");
        put(dir.path(), EXTDATA, b"extra");
        put(dir.path(), INSTALLED, b"game");
        put(dir.path(), "config/qt-config.ini", b"x");
        put(dir.path(), "log/azahar_log.txt", b"x");
        let zip = pack(dir.path()).unwrap().unwrap();
        assert_eq!(names(&zip), [EXTDATA, SAVE]);
    }

    #[test]
    fn saves_round_trip() {
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        put(a.path(), SAVE, b"save");
        put(a.path(), EXTDATA, b"extra");
        let zip = pack(a.path()).unwrap().unwrap();
        unpack(&b.path().join("Azahar"), &zip).unwrap();
        assert_eq!(pack(&b.path().join("Azahar")).unwrap().unwrap(), zip);
    }

    #[test]
    fn unpacking_replaces_saves_and_leaves_installed_content() {
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        put(a.path(), SAVE, b"new");
        put(b.path(), SAVE, b"old");
        let stale = SAVE.replace("/main", "/stale");
        put(b.path(), &stale, b"stale");
        put(b.path(), EXTDATA, b"old extra");
        put(b.path(), INSTALLED, b"game");
        unpack(b.path(), &pack(a.path()).unwrap().unwrap()).unwrap();
        assert_eq!(std::fs::read(b.path().join(SAVE)).unwrap(), b"new");
        assert!(!b.path().join(stale).exists());
        assert!(!b.path().join(EXTDATA).exists());
        assert_eq!(std::fs::read(b.path().join(INSTALLED)).unwrap(), b"game");
    }

    #[test]
    fn unsafe_entries_are_refused_and_nothing_changes() {
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SAVE, b"mine");
        let escape = format!("{SAVE}/../../../../../../../../../../escaped");
        for bad in [
            "../x",
            "/abs",
            "config/qt-config.ini",
            INSTALLED,
            escape.as_str(),
            "sdmc/Nintendo 3DS/0000/0000/title/00040000/00055d00/data",
        ] {
            let zip = zip_of(&[(SAVE, b"theirs"), (bad, b"x")]);
            assert!(unpack(dir.path(), &zip).is_err(), "{bad}");
            assert_eq!(std::fs::read(dir.path().join(SAVE)).unwrap(), b"mine");
        }
        assert!(unpack(dir.path(), b"not a zip").is_err());
        assert_eq!(std::fs::read(dir.path().join(SAVE)).unwrap(), b"mine");
    }

    #[test]
    fn pack_into_leaves_an_unchanged_zip_alone() {
        let dir = tempfile::tempdir().unwrap();
        let azahar = dir.path().join(FOLDER);
        let zip = dir.path().join("azahar-saves.zip");
        pack_into(&azahar, &zip).unwrap();
        assert!(!zip.exists(), "no saves, no zip");
        put(&azahar, SAVE, b"save");
        pack_into(&azahar, &zip).unwrap();
        let past = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        std::fs::File::options()
            .write(true)
            .open(&zip)
            .unwrap()
            .set_modified(past)
            .unwrap();
        pack_into(&azahar, &zip).unwrap();
        assert_eq!(std::fs::metadata(&zip).unwrap().modified().unwrap(), past);
        put(&azahar, SAVE, b"played");
        pack_into(&azahar, &zip).unwrap();
        assert_ne!(std::fs::metadata(&zip).unwrap().modified().unwrap(), past);
    }

    #[test]
    fn deleting_a_game_frees_every_installed_copy_of_it() {
        let dir = tempfile::tempdir().unwrap();
        let variant = dir.path().join(crate::saves::VARIANTS).join("Disc");
        for game in [dir.path(), variant.as_path()] {
            put(&game.join(FOLDER), SAVE, b"save");
            put(&game.join(FOLDER), INSTALLED, b"game");
        }
        remove_installed_for_game(dir.path());
        for game in [dir.path(), variant.as_path()] {
            assert!(game.join(FOLDER).join(SAVE).exists());
            assert!(!game.join(FOLDER).join(INSTALLED).exists());
        }
        remove_installed_for_game(&dir.path().join("never played"));
    }

    #[test]
    fn pack_into_leaves_a_zip_with_the_same_saves_alone_however_it_was_packed() {
        let dir = tempfile::tempdir().unwrap();
        let azahar = dir.path().join(FOLDER);
        put(&azahar, SAVE, b"save");
        let zip = dir.path().join("azahar-saves.zip");
        let mut out = std::io::Cursor::new(Vec::new());
        let mut writer = zip::ZipWriter::new(&mut out);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        writer.start_file(SAVE, options).unwrap();
        writer.write_all(b"save").unwrap();
        writer.finish().unwrap();
        let stored = out.into_inner();
        std::fs::write(&zip, &stored).unwrap();
        pack_into(&azahar, &zip).unwrap();
        assert_eq!(std::fs::read(&zip).unwrap(), stored);
    }

    #[test]
    fn removing_installed_content_keeps_saves() {
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SAVE, b"save");
        put(dir.path(), INSTALLED, b"game");
        remove_installed(dir.path()).unwrap();
        remove_installed(&dir.path().join("missing")).unwrap();
        assert!(dir.path().join(SAVE).exists());
        assert!(!dir.path().join(INSTALLED).parent().unwrap().exists());
    }
}
