//! A PS Vita game's saves, kept by Vita3K as folders, travel to RomM as one zip.
use std::io::{self, Read};
use std::path::{Path, PathBuf};

/// The folder in a game's save folder that Vita3K keeps the game's user data in.
pub const FOLDER: &str = "vita3k";
const SAVEDATA: [&str; 4] = ["ux0", "user", "00", "savedata"];

/// Whether a `/`-separated path, relative to Vita3K's folder, is a file in a game's saves:
/// `ux0/user/00/savedata/<title id>/…`. Trophies and the registry beside them stay local.
fn is_save_file(name: &str) -> bool {
    let parts: Vec<&str> = name.split('/').collect();
    let plain = |p: &&str| !p.is_empty() && *p != "." && *p != ".." && !p.contains('\\');
    parts.iter().all(plain) && parts.len() > 5 && parts[..4] == SAVEDATA
}

fn savedata(vita3k: &Path) -> PathBuf {
    SAVEDATA
        .iter()
        .fold(vita3k.to_path_buf(), |dir, part| dir.join(part))
}

fn title_folders(vita3k: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(savedata(vita3k))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect();
    found.sort();
    found
}

/// The game's save files, by their names in a zip, sorted.
fn save_files(vita3k: &Path) -> io::Result<Vec<(String, Vec<u8>)>> {
    let mut files = Vec::new();
    for folder in title_folders(vita3k) {
        crate::azahar_saves::files_in(&folder, &mut files)?;
    }
    let mut named: Vec<(String, PathBuf)> = files
        .into_iter()
        .filter_map(|path| {
            let parts: Vec<String> = path
                .strip_prefix(vita3k)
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

/// The game's saves as a zip that comes out the same whenever they haven't changed.
/// `None` when there are none.
pub fn pack(vita3k: &Path) -> io::Result<Option<Vec<u8>>> {
    crate::azahar_saves::zip_files(&save_files(vita3k)?)
}

/// Packs the game's saves into `zip`, writing it only when they changed, as Azahar's are.
pub fn pack_into(vita3k: &Path, zip: &Path) -> io::Result<()> {
    let files = save_files(vita3k)?;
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
    match crate::azahar_saves::zip_files(&files)? {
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
            return Err(bad(format!("{name} isn't a PS Vita save")));
        }
        let mut body = Vec::new();
        entry.read_to_end(&mut body)?;
        files.push((name, body));
    }
    Ok(files)
}

/// Puts a save zip's files in place of the game's saves. Trophies and the registry stay; a
/// zip with anything other than saves changes nothing.
pub fn unpack(vita3k: &Path, bytes: &[u8]) -> io::Result<()> {
    let files = read_zip(bytes)?;
    for folder in title_folders(vita3k) {
        std::fs::remove_dir_all(folder)?;
    }
    for (name, body) in files {
        let path = vita3k.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, body)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const SAVE: &str = "ux0/user/00/savedata/PCSE00286/MainData.bin";
    const TROPHY: &str = "ux0/user/00/trophy/data/NPWR04600_00/TROPUSR.DAT";
    const REGISTRY: &str = "vd0/registry/system.dreg";

    fn put(root: &Path, name: &str, body: &[u8]) {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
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
    fn only_savedata_counts() {
        assert!(is_save_file(SAVE));
        for name in [
            TROPHY,
            REGISTRY,
            "ux0/user/00/savedata/PCSE00286",
            "ux0/user/00/savedata/../x/y",
            "ux0/user/00/savedata/PCSE00286/../../../../vd0/x",
            "ux0/app/PCSE00286/eboot.bin",
        ] {
            assert!(!is_save_file(name), "{name}");
        }
    }

    #[test]
    fn saves_round_trip_and_leave_the_rest_alone() {
        let here = tempfile::tempdir().unwrap();
        put(here.path(), SAVE, b"progress");
        put(here.path(), TROPHY, b"mine");
        put(here.path(), REGISTRY, b"settings");
        let zip = pack(here.path()).unwrap().unwrap();
        let files = read_zip(&zip).unwrap();
        assert_eq!(files, [(SAVE.to_string(), b"progress".to_vec())]);

        let there = tempfile::tempdir().unwrap();
        put(there.path(), TROPHY, b"theirs");
        put(
            there.path(),
            "ux0/user/00/savedata/PCSE00286/Old.bin",
            b"stale",
        );
        unpack(there.path(), &zip).unwrap();
        assert_eq!(std::fs::read(there.path().join(SAVE)).unwrap(), b"progress");
        assert_eq!(std::fs::read(there.path().join(TROPHY)).unwrap(), b"theirs");
        assert!(!there.path().join(REGISTRY).exists());
        assert!(!there
            .path()
            .join("ux0/user/00/savedata/PCSE00286/Old.bin")
            .exists());

        let empty = tempfile::tempdir().unwrap();
        assert!(pack(empty.path()).unwrap().is_none());
    }

    #[test]
    fn a_zip_reaching_outside_savedata_is_refused() {
        for name in [REGISTRY, "../x", TROPHY] {
            let zip = zip_of(&[(SAVE, b"progress"), (name, b"bad")]);
            assert!(read_zip(&zip).is_err(), "{name}");
            let dir = tempfile::tempdir().unwrap();
            put(dir.path(), SAVE, b"kept");
            assert!(unpack(dir.path(), &zip).is_err());
            assert_eq!(std::fs::read(dir.path().join(SAVE)).unwrap(), b"kept");
        }
    }
}
