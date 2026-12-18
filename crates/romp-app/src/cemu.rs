//! Cemu reads keys.txt on every launch. Never include its contents in an error.
use crate::download::{download_file, DownloadError};
use crate::romm::{client::Client, types::Firmware};
use std::collections::HashSet;
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::AtomicBool;

fn io_error(e: io::Error) -> DownloadError {
    DownloadError::Io(e.to_string())
}

fn key(line: &str) -> Option<String> {
    let value = line
        .split('#')
        .next()?
        .trim()
        .trim_start_matches('\u{feff}');
    (value.len() == 32 && value.bytes().all(|c| c.is_ascii_hexdigit()))
        .then(|| value.to_ascii_lowercase())
}

// Keep comments and manually installed keys. A partial response, error page
// or empty file must never replace a working local key list.
fn merge_keys(path: &Path, incoming: &str) -> io::Result<bool> {
    let mut text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let mut known: HashSet<_> = text.lines().filter_map(key).collect();
    let before = known.len();
    let mut found = false;
    for value in incoming.lines().filter_map(key) {
        found = true;
        if known.insert(value.clone()) {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(&value);
            text.push('\n');
        }
    }
    if !found {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "no disc keys in keys.txt",
        ));
    }
    if before == known.len() {
        return Ok(false);
    }
    let dir = path.parent().expect("Cemu system folder");
    std::fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(text.as_bytes())?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(true)
}

pub async fn fetch_keys(
    client: &Client,
    fw: &Firmware,
    dest: &Path,
    cancel: &AtomicBool,
) -> Result<bool, DownloadError> {
    // An existing unhashed file normally counts as downloaded. Stage this
    // request separately so a server-side edit is picked up even without SHA-1.
    let tmp = tempfile::tempdir().map_err(io_error)?;
    let file = tmp.path().join("keys.txt");
    download_file(
        client,
        client.firmware_url(fw),
        &file,
        fw.sha1_hash.as_deref(),
        None,
        &|_| {},
        cancel,
    )
    .await?;
    let text = tokio::fs::read_to_string(file).await.map_err(io_error)?;
    merge_keys(dest, &text).map_err(io_error)
}

async fn refresh_firmware(
    client: &Client,
    platform_id: i64,
    system: &Path,
) -> Result<bool, DownloadError> {
    let list = client
        .firmware(Some(platform_id))
        .await
        .map_err(DownloadError::Network)?;
    let Some(fw) = list
        .iter()
        .find(|fw| fw.file_name.eq_ignore_ascii_case("keys.txt"))
    else {
        return Ok(false);
    };
    fetch_keys(
        client,
        fw,
        &system.join("Cemu/keys.txt"),
        &AtomicBool::new(false),
    )
    .await
}

/// A key added to a game after its download should not require fetching
/// the disc again. Match the full relative path, including any region folder.
async fn refresh_disc(
    client: &Client,
    id: i64,
    disc: &Path,
    system: &Path,
) -> Result<bool, DownloadError> {
    if !disc
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("wux") || ext.eq_ignore_ascii_case("wud"))
    {
        return Ok(false);
    }
    let rom = client
        .rom_detail(id)
        .await
        .map_err(DownloadError::Network)?;
    if rom.platform_slug != "wiiu" {
        return Ok(false);
    }
    let files = crate::layout::plan(&rom).map_err(|_| DownloadError::UnsafePath)?;
    let Some(image) = files
        .iter()
        .filter(|f| disc.ends_with(&f.rel_path))
        .max_by_key(|f| f.rel_path.components().count())
    else {
        return Ok(false);
    };
    let Some(companion) = crate::layout::disc_key(&image.rel_path, &files) else {
        return Ok(false);
    };
    let file = &companion.file;
    if !(16..=128).contains(&file.file_size_bytes) {
        return Ok(false);
    }
    let tmp = tempfile::tempdir().map_err(io_error)?;
    let staged = tmp.path().join("disc.key");
    download_file(
        client,
        client.rom_file_url(id, file),
        &staged,
        file.sha1_hash.as_deref(),
        Some(file.file_size_bytes as u64),
        &|_| {},
        &AtomicBool::new(false),
    )
    .await?;
    let bytes = std::fs::read(&staged).map_err(io_error)?;
    // Use Cemu's key list for recovery. Never change a mounted library
    // or overwrite a key the player placed beside an image.
    let text = if bytes.len() == 16 {
        use std::fmt::Write as _;
        let mut hex = String::with_capacity(32);
        for b in bytes {
            let _ = write!(hex, "{b:02x}");
        }
        hex
    } else {
        String::from_utf8(bytes).map_err(|_| DownloadError::HashMismatch)?
    };
    merge_keys(&system.join("Cemu/keys.txt"), &text).map_err(io_error)
}

pub async fn refresh(
    client: &Client,
    platform: i64,
    id: i64,
    disc: &Path,
    system: &Path,
) -> Result<bool, DownloadError> {
    let sidecar = refresh_disc(client, id, disc, system).await;
    if matches!(sidecar, Ok(true)) {
        return Ok(true);
    }
    match refresh_firmware(client, platform, system).await {
        Ok(false) => sidecar,
        result => result,
    }
}

pub fn missing_key(message: &str) -> bool {
    message.contains("No disc key for ")
}

/// A core can echo an entire disc key through stderr or its exit message.
pub fn redact(text: &mut String) {
    let mut start = 0;
    while let Some(offset) = text.as_bytes()[start..]
        .iter()
        .position(u8::is_ascii_hexdigit)
    {
        start += offset;
        let len = text.as_bytes()[start..]
            .iter()
            .take_while(|b| b.is_ascii_hexdigit())
            .count();
        if len >= 32 {
            text.replace_range(start..start + len, "[redacted]");
            start += "[redacted]".len();
        } else {
            start += len;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::romm::client::tests::base_of;
    use wiremock::matchers::{path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn wii_u_refresh_only_adds_new_disc_keys_even_without_a_checksum() {
        let server = MockServer::start().await;
        Mock::given(path("/api/firmware"))
            .and(query_param("platform_id", "12"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                {"id": 8, "file_name": "KEYS.TXT"}, {"id": 9, "file_name":"font.ttf"}
            ])))
            .mount(&server)
            .await;
        Mock::given(path("/api/firmware/8/content/KEYS.TXT"))
            .respond_with(ResponseTemplate::new(200).set_body_string(format!(
                "{} # test\r\n{}\n",
                "A".repeat(32),
                "B".repeat(32)
            )))
            .expect(2)
            .mount(&server)
            .await;
        let client = Client::new(base_of(&server, "/"));
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Cemu/keys.txt");
        std::fs::create_dir(file.parent().unwrap()).unwrap();
        let original = format!("# local\n{}\n{}", "a".repeat(32), "c".repeat(32));
        std::fs::write(&file, &original).unwrap();
        assert!(refresh_firmware(&client, 12, dir.path()).await.unwrap());
        assert!(!refresh_firmware(&client, 12, dir.path()).await.unwrap());
        assert!(merge_keys(&file, "<html>bad gateway</html>").is_err());
        assert_eq!(
            std::fs::read_to_string(file).unwrap(),
            format!("{original}\n{}\n", "b".repeat(32))
        );
    }

    #[tokio::test]
    async fn wii_u_recovers_a_binary_key_without_downloading_the_disc() {
        let server = MockServer::start().await;
        Mock::given(path("/api/roms/7")).respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id":7,"platform_id":12,"platform_slug":"wiiu","fs_name":"Race","fs_path":"roms/wiiu","has_multiple_files":true,
            "files":[
                {"id":1,"file_name":"Race.wux","file_path":"roms/wiiu/Race/EU","file_size_bytes":10000},
                {"id":2,"file_name":"game.key","file_path":"roms/wiiu/Race/US","file_size_bytes":16},
                {"id":3,"file_name":"game.key","file_path":"roms/wiiu/Race/EU","file_size_bytes":16}
            ]
        }))).mount(&server).await;
        Mock::given(query_param("file_ids", "3"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![0xab; 16]))
            .expect(1)
            .mount(&server)
            .await;
        let client = Client::new(base_of(&server, "/"));
        let dir = tempfile::tempdir().unwrap();
        assert!(
            refresh(&client, 12, 7, Path::new("cached/EU/Race.wux"), dir.path())
                .await
                .unwrap()
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("Cemu/keys.txt"))
                .unwrap()
                .trim(),
            "ab".repeat(16)
        );
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
    }

    #[test]
    fn wii_u_diagnostics_keep_the_error_without_key_values() {
        let mut line = format!(
            "Cemu: No disc key for Mélody.wux {} and {}",
            "b".repeat(32),
            "9".repeat(32)
        );
        redact(&mut line);
        assert!(missing_key(&line));
        assert_eq!(
            line,
            "Cemu: No disc key for Mélody.wux [redacted] and [redacted]"
        );
        assert!(!missing_key("core failed to load game"));
    }
}
