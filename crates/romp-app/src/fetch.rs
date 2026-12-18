use crate::download::{already_there, download_file, DownloadError, Foreign};
use crate::layout::{
    file_choices, files_for, is_playlist, launch_target, m3u, plan, playlist_files, safe_component,
    Launch, PlannedFile,
};
use crate::romm::client::Client;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

const CONTENT_HASHED: [&str; 2] = ["zip", "7z"];

/// Formats only another emulator reads: (extension, that emulator, what RomP plays instead).
const FOREIGN_FORMATS: [(&str, &str, &str); 1] = [("bigpimg", "BigPEmu", ".cue, .cdi or .chd")];

pub fn foreign_format(file_name: &str) -> Option<Foreign> {
    let ext = Path::new(file_name)
        .extension()?
        .to_string_lossy()
        .to_ascii_lowercase();
    FOREIGN_FORMATS
        .iter()
        .find(|(e, _, _)| *e == ext)
        .map(|(e, owner, instead)| Foreign {
            ext: format!(".{e}"),
            owner,
            instead,
        })
}

// RomM hashes the ROM inside an archive, not the archive's own bytes.
fn verifiable_sha1<'a>(file_name: &str, sha1: Option<&'a str>) -> Option<&'a str> {
    let ext = Path::new(file_name)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    sha1.filter(|_| !CONTENT_HASHED.contains(&ext.as_str()))
}

/// What a download left: the file to start, whether anything had to be fetched for it, and the
/// files the game could start with instead (see `layout::file_choices`).
#[derive(Debug)]
pub struct Downloaded {
    pub launch: PathBuf,
    pub fetched: bool,
    pub choices: Vec<PathBuf>,
}

/// RomM's library folder on this computer, to start a game from in place of downloading it.
#[derive(Debug, Clone, Copy)]
pub struct Library<'a> {
    pub root: &'a Path,
    /// Look only: a game that isn't in the folder fails with `NotInLibrary`, and isn't downloaded.
    pub only: bool,
}

/// Whether a game may start from RomM's folder. xemu and RPCS3 run outside the sandbox that
/// keeps an emulator from writing beside its game, so their games are downloaded.
pub fn plays_in_place(platform: &str) -> bool {
    platform != crate::xemu::PLATFORM && platform != crate::rpcs3::PLATFORM
}

/// Where a game's files go, and where they may already be.
#[derive(Debug, Clone, Copy)]
pub struct Folders<'a> {
    /// RomP's own games folder for this server.
    pub roms: &'a Path,
    pub library: Option<Library<'a>>,
}

pub async fn download_files(
    client: &Client,
    rom_id: i64,
    folders: Folders<'_>,
    only: Option<&[i64]>,
    pick: Option<&Path>,
    progress: &(dyn Fn(u64, u64) + Send + Sync),
    cancel: &AtomicBool,
) -> Result<Downloaded, DownloadError> {
    let rom = client
        .rom_detail(rom_id)
        .await
        .map_err(DownloadError::Network)?;
    if !safe_component(&rom.platform_slug) {
        return Err(DownloadError::UnsafePath);
    }
    let files = plan(&rom).map_err(|_| DownloadError::UnsafePath)?;
    // Said before a byte is fetched, rather than by the emulator after the whole download.
    if let Some(found) = files.iter().find_map(|f| foreign_format(&f.file.file_name)) {
        return Err(DownloadError::Foreign(found));
    }
    // Resolve companions after both the local choice and RomM's device
    // selection, so neither can drop a key or fetch one for another disc.
    let (keys, files): (Vec<_>, Vec<_>) = files.into_iter().partition(|f| {
        rom.platform_slug == "wiiu"
            && f.rel_path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("key"))
    });
    let choices = file_choices(&rom, &files);
    // A file the player chose to start with is all that's needed of the game, and before they
    // choose, the one RomP starts by itself: a folder can hold dozens of hacks or disc sets.
    let pick = pick.filter(|p| choices.iter().any(|c| c == p));
    let pick = match only {
        Some(_) => pick,
        None => pick.or(choices.first().map(PathBuf::as_path)),
    };
    let dir = folders
        .roms
        .join(&rom.platform_slug)
        .join(rom.id.to_string());
    // A look that can't end in the folder ends here, before anything could be downloaded.
    if folders.library.is_some_and(|l| l.only) && !plays_in_place(&rom.platform_slug) {
        return Err(DownloadError::NotInLibrary);
    }
    let library = folders
        .library
        .filter(|_| plays_in_place(&rom.platform_slug));
    let mut fetched = false;
    let files: Vec<_> = match pick {
        Some(pick) => {
            let needed = if is_playlist(pick) {
                let text = match library.and_then(|l| playlist_in(l.root, pick, &files)) {
                    Some(text) => text,
                    None if library.is_some_and(|l| l.only) => {
                        return Err(DownloadError::NotInLibrary)
                    }
                    None => {
                        let text;
                        (text, fetched) =
                            read_playlist(client, rom.id, &dir, pick, &files, cancel).await?;
                        text
                    }
                };
                playlist_files(pick, &text, &files)
            } else {
                files_for(pick, &files)
            };
            files
                .into_iter()
                .filter(|f| needed.contains(&f.rel_path))
                .collect()
        }
        None => files,
    };
    // RomM's "Install on device" names the files to send: the game, its updates and DLC.
    let mut files: Vec<_> = match only {
        Some(ids) => files
            .into_iter()
            .filter(|f| ids.contains(&f.file.id))
            .collect(),
        None => files,
    };
    if files.is_empty() {
        return Err(DownloadError::Io("nothing to download".into()));
    }
    if !keys.is_empty() {
        let mut companions = Vec::new();
        for disc in &files {
            if let Some(key) = crate::layout::disc_key(&disc.rel_path, &keys) {
                // Older Cemu builds only look for <disc>.key, even for
                // dumps that RomM stores with a generic game.key.
                let mut companion = key.clone();
                companion.rel_path = disc.rel_path.with_extension("key");
                companions.push(companion);
            }
        }
        files.extend(companions);
    }
    // A whole copy of RomP's own is kept and played: only what's missing is looked for in RomM's.
    let own_copy = files.iter().all(|f| {
        let size = f.file.file_size_bytes.max(0) as u64;
        std::fs::metadata(dir.join(&f.rel_path)).is_ok_and(|m| m.is_file() && m.len() == size)
    });
    if let Some(library) = library.filter(|_| !own_copy) {
        if let Some(launch) = in_library(library.root, &rom, pick, &files) {
            tracing::info!(rom = rom.id, file = %launch.display(), "found in RomM's library folder, so not downloaded");
            // What a paused download left in RomP's own folder would have no button to delete it.
            let _ = tokio::fs::remove_dir_all(&dir).await;
            return Ok(Downloaded {
                launch,
                fetched: false,
                choices,
            });
        }
        let looked = files
            .first()
            .and_then(|f| crate::library::file_in(library.root, &f.file));
        tracing::info!(rom = rom.id, looked = ?looked, "not all in RomM's library folder");
    }
    // A look never downloads, whatever it found or didn't.
    if library.is_some_and(|l| l.only) {
        return Err(DownloadError::NotInLibrary);
    }
    let total: u64 = files
        .iter()
        .map(|f| f.file.file_size_bytes.max(0) as u64)
        .sum();
    let mut done = 0u64;
    for planned in &files {
        let base = done;
        let dest = dir.join(&planned.rel_path);
        let sha1 = verifiable_sha1(&planned.file.file_name, planned.file.sha1_hash.as_deref());
        let size = Some(planned.file.file_size_bytes.max(0) as u64);
        fetched |= !already_there(&dest, sha1, size).await;
        download_file(
            client,
            client.rom_file_url(rom.id, &planned.file),
            &dest,
            sha1,
            size,
            &|n| progress(base + n, total),
            cancel,
        )
        .await?;
        done += planned.file.file_size_bytes.max(0) as u64;
    }
    let rels: Vec<(PathBuf, u64)> = files
        .iter()
        .map(|f| (f.rel_path.clone(), f.file.file_size_bytes.max(0) as u64))
        .collect();
    let target = match pick {
        Some(pick) => Some(Launch::File(pick.to_path_buf())),
        None => launch_target(&rom, &rels),
    };
    let launch = match target {
        Some(Launch::File(rel)) => dir.join(rel),
        Some(Launch::Playlist { name, discs }) => {
            let path = dir.join(name);
            tokio::fs::write(&path, m3u(&discs))
                .await
                .map_err(|e| DownloadError::Io(e.to_string()))?;
            path
        }
        None => return Err(DownloadError::Io("nothing to launch".into())),
    };
    Ok(Downloaded {
        launch,
        fetched,
        choices,
    })
}

/// The file to start a game from in RomM's folder, when everything it needs is there. A game
/// RomP would have to write a playlist for isn't started from there: the playlist would sit in
/// RomP's folder, and the game's sandbox only admits the folder of the file it starts.
fn in_library(
    root: &Path,
    rom: &crate::romm::types::RomDetail,
    pick: Option<&Path>,
    files: &[crate::layout::PlannedFile],
) -> Option<PathBuf> {
    if !crate::library::holds(root, files) {
        return None;
    }
    let rels: Vec<(PathBuf, u64)> = files
        .iter()
        .map(|f| (f.rel_path.clone(), f.file.file_size_bytes.max(0) as u64))
        .collect();
    let start = match pick {
        Some(pick) => pick.to_path_buf(),
        None => match launch_target(rom, &rels)? {
            Launch::File(rel) => rel,
            Launch::Playlist { .. } => return None,
        },
    };
    let planned = files.iter().find(|f| f.rel_path == start)?;
    crate::library::file_in(root, &planned.file)
}

/// The text of a playlist that is in RomM's folder at the size RomM gives.
fn playlist_in(root: &Path, m3u: &Path, files: &[crate::layout::PlannedFile]) -> Option<String> {
    let planned = files.iter().find(|f| f.rel_path == m3u)?;
    if !crate::library::holds(root, std::slice::from_ref(planned)) {
        return None;
    }
    std::fs::read_to_string(crate::library::file_in(root, &planned.file)?).ok()
}

/// Downloads the playlist `m3u` ahead of the rest, since it says which of the game's files it
/// starts, and gives its text and whether it had to be fetched.
async fn read_playlist(
    client: &Client,
    rom_id: i64,
    dir: &Path,
    m3u: &Path,
    files: &[PlannedFile],
    cancel: &AtomicBool,
) -> Result<(String, bool), DownloadError> {
    let Some(planned) = files.iter().find(|f| f.rel_path == m3u) else {
        return Ok((String::new(), false));
    };
    let dest = dir.join(m3u);
    let size = Some(planned.file.file_size_bytes.max(0) as u64);
    let sha1 = verifiable_sha1(&planned.file.file_name, planned.file.sha1_hash.as_deref());
    let fetched = !already_there(&dest, sha1, size).await;
    download_file(
        client,
        client.rom_file_url(rom_id, &planned.file),
        &dest,
        sha1,
        size,
        &|_| {},
        cancel,
    )
    .await?;
    let bytes = tokio::fs::read(&dest)
        .await
        .map_err(|e| DownloadError::Io(e.to_string()))?;
    Ok((String::from_utf8_lossy(&bytes).into_owned(), fetched))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_emulators_own_format_is_named_before_downloading() {
        let found = foreign_format("Battle Morph.bigpimg").unwrap();
        assert_eq!(found.owner, "BigPEmu");
        assert_eq!(found.instead, ".cue, .cdi or .chd");
        assert!(foreign_format("Battle Morph.BIGPIMG").is_some());
        assert!(foreign_format("Battle Morph.cue").is_none());
        assert!(foreign_format("bigpimg").is_none());
        let text = DownloadError::Foreign(found).to_string();
        assert!(text.contains("BigPEmu") && text.contains(".bigpimg") && text.contains(".chd"));
    }
    use crate::romm::client::tests::base_of;
    use wiremock::matchers::{method, path, path_regex, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn files_already_here_are_not_fetched_again_and_say_so() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/roms/7"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "id": 7, "platform_id": 32, "platform_slug": "psx", "fs_name": "Arc", "fs_path": "roms/psx",
                "has_multiple_files": false,
                "files": [
                    {"id": 1, "file_name": "Arc.chd", "file_path": "roms/psx", "file_size_bytes": 4, "sha1_hash": null}
                ]})))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(query_param("file_ids", "1"))
            .respond_with(ResponseTemplate::new(200).set_body_string("disc"))
            .expect(1)
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let client = Client::new(base_of(&server, "/")).with_token("t".into());
        let first = download_files(
            &client,
            7,
            Folders {
                roms: dir.path(),
                library: None,
            },
            Some(&[1]),
            None,
            &|_, _| {},
            &AtomicBool::new(false),
        )
        .await
        .unwrap();
        assert!(first.fetched);
        let again = download_files(
            &client,
            7,
            Folders {
                roms: dir.path(),
                library: None,
            },
            Some(&[1]),
            None,
            &|_, _| {},
            &AtomicBool::new(false),
        )
        .await
        .unwrap();
        assert!(!again.fetched);
        assert_eq!(again.launch, first.launch);
    }

    #[tokio::test]
    async fn wii_u_keys_follow_the_selected_disc_without_becoming_games() {
        let server = romm_listing(
            "wiiu",
            "Racer",
            &[
                ("EU", "Racer.wux", 4),
                ("EU", "game.key", 4),
                ("EU", "Racer.key", 4),
                ("US", "Racer.WUD", 4),
                ("US", "game.key", 4),
                ("US", "other.key", 4),
            ],
        )
        .await;
        downloads(&server, 4).await;
        let client = Client::new(base_of(&server, "/"));
        for (ids, pick, expected) in [
            (None, Some(Path::new("EU/Racer.wux")), "EU/Racer.key"),
            (Some(&[4_i64][..]), None, "US/Racer.key"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let game = download_files(
                &client,
                7,
                Folders {
                    roms: dir.path(),
                    library: None,
                },
                ids,
                pick,
                &|_, _| {},
                &AtomicBool::new(false),
            )
            .await
            .unwrap();
            assert!(game.launch.is_file());
            assert!(dir.path().join("wiiu/7").join(expected).is_file());
            assert_eq!(game.choices.len(), 2);
            assert!(game.choices.iter().all(|p| p.extension().unwrap() != "key"));
        }
    }

    #[tokio::test]
    async fn only_the_files_romm_chose_come_down() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/roms/7"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "id": 7, "platform_id": 32, "platform_slug": "psx", "fs_name": "Arc", "fs_path": "roms/psx",
                "has_multiple_files": true,
                "files": [
                    {"id": 1, "file_name": "Arc (Disc 1).chd", "file_path": "roms/psx/Arc", "file_size_bytes": 3, "sha1_hash": null},
                    {"id": 2, "file_name": "Arc (Disc 2).chd", "file_path": "roms/psx/Arc", "file_size_bytes": 4, "sha1_hash": null}
                ]})))
            .mount(&server)
            .await;
        for (id, body, times) in [("1", "one", 0), ("2", "disc", 1)] {
            Mock::given(method("GET"))
                .and(query_param("file_ids", id))
                .respond_with(ResponseTemplate::new(200).set_body_string(body))
                .expect(times)
                .mount(&server)
                .await;
        }
        let dir = tempfile::tempdir().unwrap();
        let client = Client::new(base_of(&server, "/")).with_token("t".into());
        let launch = download_files(
            &client,
            7,
            Folders {
                roms: dir.path(),
                library: None,
            },
            Some(&[2]),
            None,
            &|_, _| {},
            &AtomicBool::new(false),
        )
        .await
        .unwrap()
        .launch;
        let game_dir = dir.path().join("psx/7");
        assert!(launch.starts_with(&game_dir));
        assert!(game_dir.join("Arc (Disc 2).chd").exists());
        assert!(!game_dir.join("Arc (Disc 1).chd").exists());
    }

    /// A RomM that lists one game's files and fails the test if any of them is downloaded.
    async fn romm_listing(
        platform: &str,
        fs_name: &str,
        files: &[(&str, &str, usize)],
    ) -> MockServer {
        let server = MockServer::start().await;
        let dir = format!("roms/{platform}/{fs_name}");
        let listed: Vec<_> = files
            .iter()
            .enumerate()
            .map(|(i, (sub, name, size))| {
                let path = if sub.is_empty() {
                    dir.clone()
                } else {
                    format!("{dir}/{sub}")
                };
                serde_json::json!({"id": i + 1, "file_name": name, "file_path": path,
                    "file_size_bytes": size, "sha1_hash": null})
            })
            .collect();
        Mock::given(method("GET"))
            .and(path("/api/roms/7"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "id": 7, "platform_id": 3, "platform_slug": platform, "fs_name": fs_name,
                "fs_path": format!("roms/{platform}"), "has_multiple_files": true,
                "files": listed})))
            .mount(&server)
            .await;
        server
    }

    async fn downloads(server: &MockServer, times: u64) {
        Mock::given(method("GET"))
            .and(path_regex("/api/roms/7/content/.*"))
            .respond_with(ResponseTemplate::new(200).set_body_string("disc"))
            .expect(times)
            .mount(server)
            .await;
    }

    fn put(library: &Path, rel: &str, bytes: &str) {
        let file = library.join(rel);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, bytes).unwrap();
    }

    async fn play(
        server: &MockServer,
        roms: &Path,
        library: Library<'_>,
        pick: Option<&str>,
    ) -> Result<Downloaded, DownloadError> {
        let client = Client::new(base_of(server, "/")).with_token("t".into());
        download_files(
            &client,
            7,
            Folders {
                roms,
                library: Some(library),
            },
            None,
            pick.map(Path::new),
            &|_, _| {},
            &AtomicBool::new(false),
        )
        .await
    }

    #[tokio::test]
    async fn a_game_in_romms_folder_starts_from_there_and_nothing_comes_down() {
        let server = romm_listing("psx", "Arc", &[("", "Arc.cue", 4), ("", "Arc.bin", 4)]).await;
        downloads(&server, 0).await;
        let (roms, library) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        put(library.path(), "roms/psx/Arc/Arc.cue", "cue!");
        put(library.path(), "roms/psx/Arc/Arc.bin", "disc");
        let root = library.path();
        let done = play(&server, roms.path(), Library { root, only: false }, None)
            .await
            .unwrap();
        assert_eq!(done.launch, root.join("roms/psx/Arc/Arc.cue"));
        assert!(!done.fetched);
        assert_eq!(std::fs::read_dir(roms.path()).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn a_game_partly_in_romms_folder_comes_down_whole() {
        let server = romm_listing("psx", "Arc", &[("", "Arc.cue", 4), ("", "Arc.bin", 4)]).await;
        downloads(&server, 2).await;
        let (roms, library) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        put(library.path(), "roms/psx/Arc/Arc.cue", "cue!");
        let root = library.path();
        let done = play(&server, roms.path(), Library { root, only: false }, None)
            .await
            .unwrap();
        assert_eq!(done.launch, roms.path().join("psx/7/Arc.cue"));
        assert!(done.fetched);
        let looked = play(&server, roms.path(), Library { root, only: true }, None).await;
        assert!(matches!(looked, Err(DownloadError::NotInLibrary)));
    }

    #[tokio::test]
    async fn a_picked_playlist_in_romms_folder_starts_with_its_discs_there() {
        let files = [
            ("", "Arc.m3u", 9),
            ("", "Arc 1.chd", 4),
            ("translation", "T.m3u", 5),
            ("translation", "T.chd", 4),
        ];
        let server = romm_listing("psx", "Arc", &files).await;
        downloads(&server, 0).await;
        let (roms, library) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        put(library.path(), "roms/psx/Arc/translation/T.m3u", "T.chd");
        put(library.path(), "roms/psx/Arc/translation/T.chd", "disc");
        let root = library.path();
        let done = play(
            &server,
            roms.path(),
            Library { root, only: true },
            Some("translation/T.m3u"),
        )
        .await
        .unwrap();
        assert_eq!(done.launch, root.join("roms/psx/Arc/translation/T.m3u"));
    }

    #[tokio::test]
    async fn discs_romp_would_list_itself_and_unsandboxed_consoles_come_down() {
        let (roms, library) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let root = library.path();
        let discs = romm_listing(
            "psx",
            "Arc",
            &[("", "Arc (Disc 1).chd", 4), ("", "Arc (Disc 2).chd", 4)],
        )
        .await;
        put(root, "roms/psx/Arc/Arc (Disc 1).chd", "disc");
        put(root, "roms/psx/Arc/Arc (Disc 2).chd", "disc");
        let looked = play(&discs, roms.path(), Library { root, only: true }, None).await;
        assert!(matches!(looked, Err(DownloadError::NotInLibrary)));
        for console in ["ps3", "xbox"] {
            let server = romm_listing(console, "Game.iso", &[("", "Game.iso", 4)]).await;
            put(root, &format!("roms/{console}/Game.iso/Game.iso"), "disc");
            downloads(&server, 1).await;
            let looked = play(&server, roms.path(), Library { root, only: true }, None).await;
            assert!(
                matches!(looked, Err(DownloadError::NotInLibrary)),
                "{console}"
            );
            let done = play(&server, roms.path(), Library { root, only: false }, None)
                .await
                .unwrap();
            assert!(done.launch.starts_with(roms.path()), "{console}");
        }
    }

    #[tokio::test]
    async fn romps_own_whole_copy_is_kept_and_a_partial_one_gives_way_to_romms() {
        let server = romm_listing("psx", "Arc", &[("", "Arc.cue", 4), ("", "Arc.bin", 4)]).await;
        downloads(&server, 0).await;
        let (roms, library) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let root = library.path();
        put(root, "roms/psx/Arc/Arc.cue", "cue!");
        put(root, "roms/psx/Arc/Arc.bin", "disc");
        put(roms.path(), "psx/7/Arc.cue", "cue!");
        let partial = play(&server, roms.path(), Library { root, only: false }, None)
            .await
            .unwrap();
        assert_eq!(partial.launch, root.join("roms/psx/Arc/Arc.cue"));
        assert!(!roms.path().join("psx/7").exists());
        put(roms.path(), "psx/7/Arc.cue", "cue!");
        put(roms.path(), "psx/7/Arc.bin", "disc");
        let whole = play(&server, roms.path(), Library { root, only: false }, None)
            .await
            .unwrap();
        assert_eq!(whole.launch, roms.path().join("psx/7/Arc.cue"));
        assert!(root.join("roms/psx/Arc/Arc.bin").exists());
    }

    #[tokio::test]
    async fn a_chosen_file_is_all_that_comes_down_and_what_starts() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/roms/7"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "id": 7, "platform_id": 3, "platform_slug": "snes", "fs_name": "Metroid", "fs_path": "roms/snes",
                "has_multiple_files": true,
                "files": [
                    {"id": 1, "file_name": "Hyper.smc", "file_path": "roms/snes/Metroid", "file_size_bytes": 4, "sha1_hash": null},
                    {"id": 2, "file_name": "Original.zip", "file_path": "roms/snes/Metroid", "file_size_bytes": 3, "sha1_hash": null}
                ]})))
            .mount(&server)
            .await;
        for (id, body, times) in [("1", "hack", 0), ("2", "zip", 1)] {
            Mock::given(method("GET"))
                .and(query_param("file_ids", id))
                .respond_with(ResponseTemplate::new(200).set_body_string(body))
                .expect(times)
                .mount(&server)
                .await;
        }
        let dir = tempfile::tempdir().unwrap();
        let client = Client::new(base_of(&server, "/")).with_token("t".into());
        let done = download_files(
            &client,
            7,
            Folders {
                roms: dir.path(),
                library: None,
            },
            None,
            Some(Path::new("Original.zip")),
            &|_, _| {},
            &AtomicBool::new(false),
        )
        .await
        .unwrap();
        assert_eq!(done.launch, dir.path().join("snes/7/Original.zip"));
        assert_eq!(
            done.choices,
            [PathBuf::from("Hyper.smc"), PathBuf::from("Original.zip")]
        );
    }

    #[tokio::test]
    async fn before_a_choice_only_the_file_romp_starts_comes_down() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/roms/7"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "id": 7, "platform_id": 3, "platform_slug": "snes", "fs_name": "Metroid", "fs_path": "roms/snes",
                "has_multiple_files": true,
                "files": [
                    {"id": 1, "file_name": "Metroid.zip", "file_path": "roms/snes/Metroid", "file_size_bytes": 4, "sha1_hash": null},
                    {"id": 2, "file_name": "Hyper.smc", "file_path": "roms/snes/Metroid/hack", "file_size_bytes": 3, "sha1_hash": null}
                ]})))
            .mount(&server)
            .await;
        for (id, body, times) in [("1", "zip!", 1), ("2", "hak", 0)] {
            Mock::given(method("GET"))
                .and(query_param("file_ids", id))
                .respond_with(ResponseTemplate::new(200).set_body_string(body))
                .expect(times)
                .mount(&server)
                .await;
        }
        let dir = tempfile::tempdir().unwrap();
        let client = Client::new(base_of(&server, "/")).with_token("t".into());
        let done = download_files(
            &client,
            7,
            Folders {
                roms: dir.path(),
                library: None,
            },
            None,
            None,
            &|_, _| {},
            &AtomicBool::new(false),
        )
        .await
        .unwrap();
        assert_eq!(done.launch, dir.path().join("snes/7/Metroid.zip"));
        assert_eq!(done.choices.len(), 2);
    }

    #[tokio::test]
    async fn a_playlist_comes_down_with_the_discs_it_names() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/roms/7"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "id": 7, "platform_id": 32, "platform_slug": "psx", "fs_name": "Arc", "fs_path": "roms/psx",
                "has_multiple_files": true,
                "files": [
                    {"id": 1, "file_name": "Arc.m3u", "file_path": "roms/psx/Arc", "file_size_bytes": 3, "sha1_hash": null},
                    {"id": 2, "file_name": "Arc (Disc 1).chd", "file_path": "roms/psx/Arc/.Arc", "file_size_bytes": 3, "sha1_hash": null},
                    {"id": 3, "file_name": "T.m3u", "file_path": "roms/psx/Arc/translation", "file_size_bytes": 17, "sha1_hash": null},
                    {"id": 4, "file_name": "T (Disc 1).chd", "file_path": "roms/psx/Arc/translation/.T", "file_size_bytes": 3, "sha1_hash": null},
                    {"id": 5, "file_name": "T (Disc 2).chd", "file_path": "roms/psx/Arc/translation/.T", "file_size_bytes": 3, "sha1_hash": null}
                ]})))
            .mount(&server)
            .await;
        for (id, body, times) in [
            ("1", "x", 0),
            ("2", "one", 0),
            ("3", ".T/T (Disc 2).chd", 1),
            ("4", "t-1", 0),
            ("5", "t-2", 1),
        ] {
            Mock::given(method("GET"))
                .and(query_param("file_ids", id))
                .respond_with(ResponseTemplate::new(200).set_body_string(body))
                .expect(times)
                .mount(&server)
                .await;
        }
        let dir = tempfile::tempdir().unwrap();
        let client = Client::new(base_of(&server, "/")).with_token("t".into());
        let done = download_files(
            &client,
            7,
            Folders {
                roms: dir.path(),
                library: None,
            },
            None,
            Some(Path::new("translation/T.m3u")),
            &|_, _| {},
            &AtomicBool::new(false),
        )
        .await
        .unwrap();
        let game_dir = dir.path().join("psx/7");
        assert_eq!(done.launch, game_dir.join("translation/T.m3u"));
        assert!(done.fetched);
        assert!(game_dir.join("translation/.T/T (Disc 2).chd").exists());
        assert_eq!(
            done.choices,
            [PathBuf::from("Arc.m3u"), PathBuf::from("translation/T.m3u")]
        );
    }

    #[tokio::test]
    async fn downloads_discs_and_writes_playlist() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/roms/7"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "id": 7, "platform_id": 32, "platform_slug": "psx", "fs_name": "Arc", "fs_path": "roms/psx",
                "has_multiple_files": true,
                "files": [
                    {"id": 1, "file_name": "Arc (Disc 1).chd", "file_path": "roms/psx/Arc", "file_size_bytes": 3, "sha1_hash": null},
                    {"id": 2, "file_name": "Arc (Disc 2).chd", "file_path": "roms/psx/Arc", "file_size_bytes": 4, "sha1_hash": null}
                ]})))
            .mount(&server)
            .await;
        for (id, body) in [("1", "one"), ("2", "disc")] {
            Mock::given(method("GET"))
                .and(query_param("file_ids", id))
                .respond_with(ResponseTemplate::new(200).set_body_string(body))
                .mount(&server)
                .await;
        }
        let dir = tempfile::tempdir().unwrap();
        let client = Client::new(base_of(&server, "/")).with_token("t".into());
        let last = std::sync::Mutex::new((0, 0));
        let launch = download_files(
            &client,
            7,
            Folders {
                roms: dir.path(),
                library: None,
            },
            None,
            None,
            &|d, t| *last.lock().unwrap() = (d, t),
            &AtomicBool::new(false),
        )
        .await
        .unwrap()
        .launch;
        let game_dir = dir.path().join("psx/7");
        assert_eq!(launch, game_dir.join("Arc.m3u"));
        assert_eq!(
            std::fs::read_to_string(&launch).unwrap(),
            "Arc (Disc 1).chd\nArc (Disc 2).chd\n"
        );
        assert_eq!(
            std::fs::read_to_string(game_dir.join("Arc (Disc 2).chd")).unwrap(),
            "disc"
        );
        assert_eq!(*last.lock().unwrap(), (7, 7));
    }

    #[tokio::test]
    async fn unsafe_paths_are_refused_before_downloading() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/roms/7"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "id": 7, "platform_id": 1, "platform_slug": "snes", "fs_name": "x", "fs_path": "roms/snes",
                "has_multiple_files": false,
                "files": [{"id": 1, "file_name": "../../evil", "file_path": "roms/snes", "file_size_bytes": 1, "sha1_hash": null}]})))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let client = Client::new(base_of(&server, "/"));
        let err = download_files(
            &client,
            7,
            Folders {
                roms: dir.path(),
                library: None,
            },
            None,
            None,
            &|_, _| {},
            &AtomicBool::new(false),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, DownloadError::UnsafePath));
    }

    #[tokio::test]
    async fn unsafe_platform_slug_is_refused() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/roms/7"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "id": 7, "platform_slug": "..", "fs_name": "x", "fs_path": "roms/x",
                "has_multiple_files": false,
                "files": [{"id": 1, "file_name": "x.sfc", "file_path": "roms/x", "file_size_bytes": 1, "sha1_hash": null}]})))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let client = Client::new(base_of(&server, "/"));
        let err = download_files(
            &client,
            7,
            Folders {
                roms: dir.path(),
                library: None,
            },
            None,
            None,
            &|_, _| {},
            &AtomicBool::new(false),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, DownloadError::UnsafePath));
    }

    #[tokio::test]
    async fn archives_are_checked_by_size_because_romm_hashes_their_contents() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/roms/8"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "id": 8, "platform_slug": "genesis", "fs_name": "Pool.zip", "fs_path": "roms/genesis",
                "has_multiple_files": false,
                "files": [{"id": 1, "file_name": "Pool.zip", "file_path": "roms/genesis", "file_size_bytes": 7,
                           "sha1_hash": "443b96c518120078fb33f3ff9586a2b7ebc141c7"}]})))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(query_param("file_ids", "1"))
            .respond_with(ResponseTemplate::new(200).set_body_string("zipdata"))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let client = Client::new(base_of(&server, "/"));
        let launch = download_files(
            &client,
            8,
            Folders {
                roms: dir.path(),
                library: None,
            },
            None,
            None,
            &|_, _| {},
            &AtomicBool::new(false),
        )
        .await
        .unwrap()
        .launch;
        assert_eq!(std::fs::read(launch).unwrap(), b"zipdata");
    }
}
