//! In-game saves made up of several files inside a game’s private storage.
use std::io::{self, Read};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy)]
pub struct Layout {
    pub folder: &'static str,
    // None for a dedicated save folder without per-title subdirectories.
    titles: Option<&'static str>,
    user_only: bool,
}

pub const SCUMMVM: Layout = Layout {
    folder: "scummvm",
    titles: None,
    user_only: false,
};
pub const VITA: Layout = Layout {
    folder: "vita3k",
    titles: Some("ux0/user/00/savedata"),
    user_only: false,
};
// 00050000 holds application saves. System accounts, installed titles, DLC,
// updates, and the per-title meta folder never travel with a Wii U save.
pub const CEMU: Layout = Layout {
    folder: "Cemu",
    titles: Some("mlc01/usr/save/00050000"),
    user_only: true,
};

pub fn layout(core: &str) -> Option<Layout> {
    match core {
        "scummvm" => Some(SCUMMVM),
        "vita3k" => Some(VITA),
        "cemu" => Some(CEMU),
        _ => None,
    }
}

impl Layout {
    fn valid_title(self, id: &str) -> bool {
        !self.user_only || (id.len() == 8 && id.bytes().all(|c| c.is_ascii_hexdigit()))
    }

    fn is_save_file(self, name: &str) -> bool {
        if name
            .split('/')
            .any(|p| matches!(p, "" | "." | "..") || p.contains(['\\', ':']))
        {
            return false;
        }
        let Some(titles) = self.titles else {
            return true;
        };
        let Some((id, file)) = name
            .strip_prefix(titles)
            .and_then(|s| s.strip_prefix('/'))
            .and_then(|s| s.split_once('/'))
        else {
            return false;
        };
        self.valid_title(id) && (!self.user_only || file.starts_with("user/"))
    }

    fn title_folders(self, root: &Path) -> Vec<PathBuf> {
        let Some(titles) = self.titles else {
            return if root.symlink_metadata().is_ok_and(|m| m.is_dir()) {
                vec![root.to_owned()]
            } else {
                Vec::new()
            };
        };
        std::fs::read_dir(root.join(titles))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| {
                e.file_type().is_ok_and(|t| t.is_dir())
                    && self.valid_title(&e.file_name().to_string_lossy())
            })
            .map(|e| {
                if self.user_only {
                    e.path().join("user")
                } else {
                    e.path()
                }
            })
            .filter(|path| path.symlink_metadata().is_ok_and(|m| m.is_dir()))
            .collect()
    }

    /// The game's save files, by their names in a zip, sorted.
    fn save_files(self, root: &Path) -> io::Result<Vec<(String, Vec<u8>)>> {
        let mut files = Vec::new();
        for folder in self.title_folders(root) {
            crate::azahar_saves::files_in(&folder, &mut files)?;
        }
        let mut named: Vec<(String, PathBuf)> = files
            .into_iter()
            .filter_map(|path| {
                let parts: Vec<String> = path
                    .strip_prefix(root)
                    .ok()?
                    .components()
                    .map(|c| c.as_os_str().to_str().map(String::from))
                    .collect::<Option<_>>()?;
                Some((parts.join("/"), path))
            })
            .filter(|(name, _)| self.is_save_file(name))
            .collect();
        named.sort();
        named
            .into_iter()
            .map(|(name, path)| Ok((name, std::fs::read(path)?)))
            .collect()
    }

    /// The game's saves as a zip that comes out the same whenever they haven't changed.
    /// `None` when there are none.
    pub fn pack(self, root: &Path) -> io::Result<Option<Vec<u8>>> {
        crate::azahar_saves::zip_files(&self.save_files(root)?)
    }

    /// Packs the game's saves into `zip`, writing it only when they changed, as Azahar's are.
    pub fn pack_into(self, root: &Path, zip: &Path) -> io::Result<()> {
        let files = self.save_files(root)?;
        let unchanged = std::fs::read(zip)
            .ok()
            .and_then(|bytes| self.read_zip(&bytes).ok())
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
    pub fn read_zip(self, bytes: &[u8]) -> io::Result<Vec<(String, Vec<u8>)>> {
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
            if !self.is_save_file(&name) {
                return Err(bad(format!("{name} is outside the game save folder")));
            }
            let mut body = Vec::new();
            entry.read_to_end(&mut body)?;
            files.push((name, body));
        }
        if files.is_empty() {
            return Err(bad("no save files in archive".into()));
        }
        Ok(files)
    }

    /// Puts a save zip's files in place of the game's saves. Other system files stay; a
    /// zip with anything other than saves changes nothing.
    pub fn unpack(self, root: &Path, bytes: &[u8]) -> io::Result<()> {
        let files = self.read_zip(bytes)?;
        for folder in self.title_folders(root) {
            std::fs::remove_dir_all(folder)?;
        }
        for (name, body) in files {
            let path = root.join(name);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(path, body)?;
        }
        Ok(())
    }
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
    fn cemu_syncs_all_users_but_no_system_data_or_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let user = "mlc01/usr/save/00050000/1010ed00/user/80000001/userdata.dat";
        let common = "mlc01/usr/save/00050000/1010ed00/user/common/data";
        let meta = "mlc01/usr/save/00050000/1010ed00/meta/meta.xml";
        let system = "mlc01/usr/save/00050010/1004a200/user/common/db/FFL_HDB.dat";
        for name in [meta, system] {
            put(root, name, b"local");
        }
        assert!(CEMU.pack(root).unwrap().is_none());
        for name in [user, common] {
            put(root, name, b"progress");
        }
        let zip = CEMU.pack(root).unwrap().unwrap();
        assert_eq!(CEMU.read_zip(&zip).unwrap().len(), 2);
        for bad in [
            system,
            meta,
            "mlc01/usr/save/00050000/1010ed00/user/../bad",
            "mlc01/usr/save/00050000/invalid/user/data",
        ] {
            assert!(CEMU.unpack(root, &zip_of(&[(bad, b"bad")])).is_err());
        }
        put(root, user, b"new");
        CEMU.unpack(root, &zip).unwrap();
        assert_eq!(std::fs::read(root.join(user)).unwrap(), b"progress");
        assert_eq!(std::fs::read(root.join(meta)).unwrap(), b"local");
        assert_eq!(CEMU.pack(root).unwrap().unwrap(), zip);
    }

    #[test]
    fn only_savedata_counts() {
        assert!(VITA.is_save_file(SAVE));
        for name in [
            TROPHY,
            REGISTRY,
            "ux0/user/00/savedata/PCSE00286",
            "ux0/user/00/savedata/../x/y",
            "ux0/user/00/savedata/PCSE00286/../../../../vd0/x",
            "ux0/app/PCSE00286/eboot.bin",
        ] {
            assert!(!VITA.is_save_file(name), "{name}");
        }
    }

    #[test]
    fn saves_round_trip_and_leave_the_rest_alone() {
        let here = tempfile::tempdir().unwrap();
        put(here.path(), SAVE, b"progress");
        put(here.path(), TROPHY, b"mine");
        put(here.path(), REGISTRY, b"settings");
        let zip = VITA.pack(here.path()).unwrap().unwrap();
        let files = VITA.read_zip(&zip).unwrap();
        assert_eq!(files, [(SAVE.to_string(), b"progress".to_vec())]);

        let there = tempfile::tempdir().unwrap();
        put(there.path(), TROPHY, b"theirs");
        put(
            there.path(),
            "ux0/user/00/savedata/PCSE00286/Old.bin",
            b"stale",
        );
        VITA.unpack(there.path(), &zip).unwrap();
        assert_eq!(std::fs::read(there.path().join(SAVE)).unwrap(), b"progress");
        assert_eq!(std::fs::read(there.path().join(TROPHY)).unwrap(), b"theirs");
        assert!(!there.path().join(REGISTRY).exists());
        assert!(!there
            .path()
            .join("ux0/user/00/savedata/PCSE00286/Old.bin")
            .exists());

        let empty = tempfile::tempdir().unwrap();
        assert!(VITA.pack(empty.path()).unwrap().is_none());
    }

    #[test]
    fn a_zip_reaching_outside_savedata_is_refused() {
        for name in [REGISTRY, "../x", TROPHY] {
            let zip = zip_of(&[(SAVE, b"progress"), (name, b"bad")]);
            assert!(VITA.read_zip(&zip).is_err(), "{name}");
            let dir = tempfile::tempdir().unwrap();
            put(dir.path(), SAVE, b"kept");
            assert!(VITA.unpack(dir.path(), &zip).is_err());
            assert_eq!(std::fs::read(dir.path().join(SAVE)).unwrap(), b"kept");
        }
    }
}
