use crate::romm::types::{
    DeviceAuth, Firmware, Heartbeat, InstallRequest, Platform, PlayStatus, PollOutcome, Progress,
    RemoteCollection, RemoteNotification, RemoteSave, RemoteState, RomDetail, RomFile, RomPage,
    User,
};
use crate::store::PlaySession;
use serde::de::DeserializeOwned;
use std::time::Duration;
use url::Url;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("could not reach the server")]
    Unreachable,
    #[error("this device is not signed in to the server")]
    Unauthorized,
    #[error("the server answered with status {0}")]
    Status(u16),
    #[error("unexpected response from the server: {0}")]
    Decode(String),
    #[error("the server has a newer version")]
    Conflict,
    #[error("cancelled")]
    Cancelled,
}

/// Why sign-in's first request to a server failed.
#[derive(Debug)]
pub enum Hello {
    /// The server answered over HTTPS with a certificate this computer doesn't trust.
    Untrusted,
    Other(Error),
}

fn device_query(device_id: Option<&str>) -> Vec<(&'static str, String)> {
    device_id
        .map(|d| ("device_id", d.to_string()))
        .into_iter()
        .collect()
}

fn untrusted(error: &(dyn std::error::Error + 'static)) -> bool {
    if let Some(tls) = error.downcast_ref::<rustls::Error>() {
        return matches!(tls, rustls::Error::InvalidCertificate(_));
    }
    // An io::Error's source skips the error it wraps, which is where rustls's is.
    let wrapped = error
        .downcast_ref::<std::io::Error>()
        .and_then(|io| io.get_ref());
    wrapped.is_some_and(|inner| untrusted(inner)) || error.source().is_some_and(untrusted)
}

/// What a status the server answered with means for the request, if it failed.
pub(crate) fn refusal(status: u16) -> Option<Error> {
    match status {
        200..=299 => None,
        401 => Some(Error::Unauthorized),
        409 => Some(Error::Conflict),
        status => Some(Error::Status(status)),
    }
}

pub fn server_candidates(input: &str) -> Result<Vec<Url>, String> {
    let input = input.trim().trim_end_matches('/');
    if input.is_empty() {
        return Err(tr::tr!("Enter your RomM server address."));
    }
    let raw: Vec<String> = if input.contains("://") {
        vec![input.to_string()]
    } else {
        vec![format!("https://{input}"), format!("http://{input}")]
    };
    raw.iter()
        .map(|s| {
            let invalid = || format!("\"{input}\" is not a valid address.");
            let mut url = Url::parse(s).map_err(|_| invalid())?;
            if !matches!(url.scheme(), "http" | "https") || url.host().is_none() {
                return Err(invalid());
            }
            if !url.path().ends_with('/') {
                let path = format!("{}/", url.path());
                url.set_path(&path);
            }
            Ok(url)
        })
        .collect()
}

pub fn check_version(version: &str) -> Result<(), String> {
    if version == "development" {
        return Ok(());
    }
    match version
        .split('.')
        .next()
        .and_then(|m| m.parse::<u32>().ok())
    {
        Some(major) if major >= 5 => Ok(()),
        Some(_) => Err(tr::tr!(
            "This server runs RomM {version}. RomP needs RomM 5.0 or newer.",
            version
        )),
        None => Err(tr::tr!("Unrecognised RomM version \"{version}\".", version)),
    }
}

pub struct SaveUpload<'a> {
    pub rom_id: i64,
    pub slot: &'a str,
    pub emulator: &'a str,
    pub device_id: &'a str,
    pub session_id: Option<i64>,
    pub overwrite: bool,
    pub file_name: &'a str,
    pub bytes: Vec<u8>,
}

/// How an install sent from RomM ended, as RomM records it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallOutcome {
    Done,
    AlreadyInstalled,
    Failed,
}

impl InstallOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::AlreadyInstalled => "already_installed",
            Self::Failed => "failed",
        }
    }
}

/// RomM keeps at most 500 characters of why an install ended.
fn install_reason(reason: Option<&str>) -> Option<String> {
    reason.map(|r| r.chars().take(500).collect())
}

#[derive(Clone)]
pub struct Client {
    base: Url,
    http: reqwest::Client,
    transfer: reqwest::Client,
    token: Option<String>,
}

/// Looking up the name counts toward this, and macOS can take about five seconds to look up a
/// `.local` name, so a shorter limit gives up on a server that is reachable.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

impl Client {
    pub fn new(base: Url) -> Self {
        Self::with_request_timeout(base, Duration::from_secs(30))
    }

    pub(crate) fn with_request_timeout(base: Url, timeout: Duration) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(timeout)
            .build()
            .expect("http client");
        let transfer = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(Duration::from_secs(30))
            .build()
            .expect("http client");
        Self {
            base,
            http,
            transfer,
            token: None,
        }
    }

    /// A client for one quick question, which never downloads: a scan makes hundreds of these.
    pub(crate) fn for_probe(base: Url, timeout: Duration) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(timeout)
            .build()
            .expect("http client");
        Self {
            base,
            transfer: http.clone(),
            http,
            token: None,
        }
    }

    pub fn with_token(mut self, token: String) -> Self {
        self.token = Some(token);
        self
    }

    pub fn base(&self) -> &Url {
        &self.base
    }

    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }

    pub fn url(&self, path: &str) -> Url {
        self.base
            .join(path.trim_start_matches('/'))
            .expect("relative url")
    }

    /// Every play session RomM has for a game, from all of the player's devices, added up.
    pub async fn play_stats(&self, rom_id: i64) -> Result<crate::play_stats::PlayStats, Error> {
        #[derive(serde::Deserialize)]
        struct Session {
            start_time: String,
            end_time: String,
        }
        const PAGE: usize = 100;
        let mut stats = crate::play_stats::PlayStats::default();
        for page in 0..50 {
            let sessions: Vec<Session> = self
                .get_json(
                    "/api/play-sessions",
                    &[
                        ("rom_id", rom_id.to_string()),
                        ("limit", PAGE.to_string()),
                        ("offset", (page * PAGE).to_string()),
                    ],
                )
                .await?;
            for s in &sessions {
                if let (Some(start), Some(end)) = (
                    crate::sync::parse_iso(&s.start_time),
                    crate::sync::parse_iso(&s.end_time),
                ) {
                    stats.add(start, end);
                }
            }
            if sessions.len() < PAGE {
                break;
            }
        }
        Ok(stats)
    }

    pub async fn heartbeat(&self) -> Result<Heartbeat, Error> {
        self.get_json("/api/heartbeat", &[]).await
    }

    /// The heartbeat as sign-in asks for it, which tells a certificate this computer doesn't
    /// trust from a server that isn't there.
    pub async fn hello(&self) -> Result<Heartbeat, Hello> {
        let req = self.request(reqwest::Method::GET, "/api/heartbeat");
        let resp = req.send().await.map_err(|e| {
            tracing::debug!("request failed: {e:?}");
            match untrusted(&e) {
                true => Hello::Untrusted,
                false => Hello::Other(Error::Unreachable),
            }
        })?;
        if let Some(error) = refusal(resp.status().as_u16()) {
            return Err(Hello::Other(error));
        }
        resp.json()
            .await
            .map_err(|e| Hello::Other(Error::Decode(e.to_string())))
    }

    pub async fn server_time(&self) -> Option<std::time::SystemTime> {
        let resp = self
            .send(self.request(reqwest::Method::GET, "/api/heartbeat"))
            .await
            .ok()?;
        let date = resp.headers().get(reqwest::header::DATE)?.to_str().ok()?;
        httpdate::parse_http_date(date).ok()
    }

    pub async fn device_init(&self, device_id: &str, name: &str) -> Result<DeviceAuth, Error> {
        let body = serde_json::json!({
            "client_device_identifier": device_id,
            "name": name,
            "client": "Romp",
            "platform": std::env::consts::OS,
            "client_version": env!("CARGO_PKG_VERSION"),
            "requested_scopes": crate::romm::pairing::SCOPES,
        });
        let resp = self
            .send(
                self.request(reqwest::Method::POST, "/api/auth/device/init")
                    .json(&body),
            )
            .await?;
        resp.json().await.map_err(|e| Error::Decode(e.to_string()))
    }

    pub async fn device_token(&self, device_code: &str) -> Result<PollOutcome, Error> {
        #[derive(serde::Deserialize)]
        struct Token {
            access_token: String,
            #[serde(default)]
            scopes: Vec<String>,
        }
        #[derive(serde::Deserialize)]
        struct Detail {
            detail: String,
        }
        let resp = self
            .request(reqwest::Method::POST, "/api/auth/device/token")
            .json(&serde_json::json!({ "device_code": device_code }))
            .send()
            .await
            .map_err(|_| Error::Unreachable)?;
        let decode = |e: reqwest::Error| Error::Decode(e.to_string());
        match resp.status().as_u16() {
            200 => {
                let token = resp.json::<Token>().await.map_err(decode)?;
                Ok(PollOutcome::Approved {
                    token: token.access_token,
                    scopes: token.scopes,
                })
            }
            429 => Ok(PollOutcome::SlowDown),
            400 => Ok(
                match resp.json::<Detail>().await.map_err(decode)?.detail.as_str() {
                    "authorization_pending" => PollOutcome::Pending,
                    "slow_down" => PollOutcome::SlowDown,
                    "access_denied" => PollOutcome::Denied,
                    _ => PollOutcome::Expired,
                },
            ),
            status => Err(Error::Status(status)),
        }
    }

    pub async fn me(&self) -> Result<User, Error> {
        self.get_json("/api/users/me", &[]).await
    }

    pub async fn platforms(&self) -> Result<Vec<Platform>, Error> {
        self.get_json("/api/platforms", &[]).await
    }

    pub async fn roms_page(
        &self,
        offset: i64,
        limit: i64,
        updated_after: Option<&str>,
    ) -> Result<RomPage, Error> {
        let mut query = vec![
            ("offset", offset.to_string()),
            ("limit", limit.to_string()),
            ("order_by", "id".to_string()),
            ("order_dir", "asc".to_string()),
            ("with_char_index", "false".to_string()),
            ("with_filter_values", "false".to_string()),
            // RomM 5.5 leaves each provider's raw metadata out of the list; RomP reads only the merged fields.
            ("with_provider_metadata", "false".to_string()),
            ("with_rom_id_index", "false".to_string()),
        ];
        if let Some(since) = updated_after {
            query.push(("updated_after", since.to_string()));
        }
        self.get_json("/api/roms", &query).await
    }

    pub async fn played_roms(&self, offset: i64, limit: i64) -> Result<RomPage, Error> {
        let query = [
            ("last_played", "true".to_string()),
            ("offset", offset.to_string()),
            ("limit", limit.to_string()),
            ("order_by", "id".to_string()),
            ("with_char_index", "false".to_string()),
            ("with_filter_values", "false".to_string()),
            ("with_provider_metadata", "false".to_string()),
            ("with_rom_id_index", "false".to_string()),
        ];
        self.get_json("/api/roms", &query).await
    }

    pub async fn status_roms(&self, offset: i64, limit: i64) -> Result<RomPage, Error> {
        let mut query = vec![
            ("offset", offset.to_string()),
            ("limit", limit.to_string()),
            ("order_by", "id".to_string()),
            ("with_char_index", "false".to_string()),
            ("with_filter_values", "false".to_string()),
            ("with_provider_metadata", "false".to_string()),
            ("with_rom_id_index", "false".to_string()),
        ];
        for status in ["now_playing", "backlogged"]
            .into_iter()
            .chain(Progress::ALL.map(Progress::as_str))
        {
            query.push(("statuses", status.to_string()));
        }
        self.get_json("/api/roms", &query).await
    }

    pub async fn set_play_status(&self, id: i64, status: PlayStatus) -> Result<(), Error> {
        self.send(
            self.request(reqwest::Method::PUT, &format!("/api/roms/{id}/props"))
                .json(&serde_json::json!({
                    "now_playing": status.now_playing,
                    "backlogged": status.backlogged,
                    "status": status.progress.map(Progress::as_str),
                })),
        )
        .await
        .map(|_| ())
    }

    /// The ROM id RomM shows for each game when versions are grouped, in its list order.
    pub async fn picked_rom_ids(&self) -> Result<Vec<i64>, Error> {
        #[derive(serde::Deserialize)]
        struct Index {
            #[serde(default)]
            rom_id_index: Vec<i64>,
        }
        let query = [
            ("group_by_meta_id", "true".to_string()),
            ("with_rom_id_index", "true".to_string()),
            ("limit", "1".to_string()),
            ("with_char_index", "false".to_string()),
            ("with_filter_values", "false".to_string()),
            ("with_provider_metadata", "false".to_string()),
        ];
        let index: Index = self.get_json("/api/roms", &query).await?;
        Ok(index.rom_id_index)
    }

    pub async fn set_main_version(&self, id: i64) -> Result<(), Error> {
        self.send(
            self.request(reqwest::Method::PUT, &format!("/api/roms/{id}/props"))
                .json(&serde_json::json!({ "is_main_sibling": true })),
        )
        .await
        .map(|_| ())
    }

    pub async fn mark_played(&self, id: i64) -> Result<(), Error> {
        self.send(
            self.request(reqwest::Method::PUT, &format!("/api/roms/{id}/props"))
                .query(&[("update_last_played", "true")])
                .json(&serde_json::json!({})),
        )
        .await
        .map(|_| ())
    }

    pub async fn upload_screenshot(
        &self,
        rom_id: i64,
        file_name: &str,
        bytes: Vec<u8>,
    ) -> Result<(), Error> {
        let part = reqwest::multipart::Part::bytes(bytes)
            .file_name(file_name.to_string())
            .mime_str("image/png")
            .map_err(|e| Error::Decode(e.to_string()))?;
        let form = reqwest::multipart::Form::new().part("screenshotFile", part);
        self.send(
            self.request(reqwest::Method::POST, "/api/screenshots")
                .query(&[("rom_id", rom_id.to_string())])
                .multipart(form),
        )
        .await
        .map(|_| ())
    }

    pub async fn upload_play_sessions(
        &self,
        device: Option<&str>,
        sessions: &[PlaySession],
    ) -> Result<(), Error> {
        let time = |ms: i64| {
            crate::sync::iso_utc(
                std::time::UNIX_EPOCH + Duration::from_millis(u64::try_from(ms).unwrap_or(0)),
            )
        };
        let sessions: Vec<_> = sessions
            .iter()
            .map(|s| {
                serde_json::json!({
                    "rom_id": s.rom_id,
                    "start_time": time(s.start_ms),
                    "end_time": time(s.end_ms),
                    "duration_ms": (s.end_ms - s.start_ms).max(0),
                })
            })
            .collect();
        self.send(
            self.request(reqwest::Method::POST, "/api/play-sessions")
                .json(&serde_json::json!({"device_id": device, "sessions": sessions})),
        )
        .await
        .map(|_| ())
    }

    pub async fn now_playing(&self, rom_id: i64, device: &str) -> Result<(), Error> {
        self.send(
            self.request(reqwest::Method::POST, "/api/activity/heartbeat")
                .json(&serde_json::json!({"rom_id": rom_id, "device_id": device})),
        )
        .await
        .map(|_| ())
    }

    pub async fn clear_activity(&self, device: &str) -> Result<(), Error> {
        self.send(
            self.request(reqwest::Method::DELETE, "/api/activity/heartbeat")
                .query(&[("device_id", device)]),
        )
        .await
        .map(|_| ())
    }

    /// Games RomM suggests from what was played, best first, each with why it was picked.
    pub async fn recommendations(&self, limit: u32) -> Result<Vec<(i64, String)>, Error> {
        #[derive(serde::Deserialize)]
        struct Pick {
            rom: RomRef,
            #[serde(default)]
            reasons: Vec<Reason>,
            seed_rom_name: Option<String>,
        }
        #[derive(serde::Deserialize)]
        struct RomRef {
            id: i64,
        }
        #[derive(serde::Deserialize)]
        struct Reason {
            value: String,
        }
        let picks: Vec<Pick> = self
            .get_json("/api/recommendations", &[("limit", limit.to_string())])
            .await?;
        Ok(picks
            .into_iter()
            .map(|pick| {
                let mut values: Vec<String> = Vec::new();
                for reason in pick.reasons {
                    if !reason.value.is_empty() && !values.contains(&reason.value) {
                        values.push(reason.value);
                    }
                }
                let lead = match pick.seed_rom_name.filter(|n| !n.is_empty()) {
                    Some(seed) => tr::tr!("Because you played {seed}", seed),
                    None => tr::tr!("Picked for you"),
                };
                let text = if values.is_empty() {
                    lead
                } else {
                    format!("{lead} · {}", values.join(", "))
                };
                (pick.rom.id, text)
            })
            .collect())
    }

    /// Asks RomM to fetch the player's latest RetroAchievements progress.
    pub async fn refresh_retro_achievements(&self, user_id: i64) -> Result<(), Error> {
        self.send(
            self.request(
                reqwest::Method::POST,
                &format!("/api/users/{user_id}/ra/refresh"),
            )
            .json(&serde_json::json!({"incremental": true})),
        )
        .await
        .map(|_| ())
    }

    pub async fn similar(&self, id: i64, limit: u32) -> Result<Vec<i64>, Error> {
        #[derive(serde::Deserialize)]
        struct Similar {
            rom: RomRef,
        }
        #[derive(serde::Deserialize)]
        struct RomRef {
            id: i64,
        }
        let found: Vec<Similar> = self
            .get_json(
                &format!("/api/roms/{id}/similar"),
                &[("limit", limit.to_string())],
            )
            .await?;
        Ok(found.into_iter().map(|s| s.rom.id).collect())
    }

    pub async fn collections(&self) -> Result<Vec<RemoteCollection>, Error> {
        self.get_json("/api/collections", &[]).await
    }

    pub async fn smart_collections(&self) -> Result<Vec<RemoteCollection>, Error> {
        self.get_json("/api/collections/smart", &[]).await
    }

    pub async fn virtual_collections(&self, kind: &str) -> Result<Vec<RemoteCollection>, Error> {
        self.get_json("/api/collections/virtual", &[("type", kind.to_string())])
            .await
    }

    pub async fn create_collection(
        &self,
        name: &str,
        favorite: bool,
    ) -> Result<RemoteCollection, Error> {
        let form = reqwest::multipart::Form::new().text("name", name.to_string());
        let resp = self
            .send(
                self.request(reqwest::Method::POST, "/api/collections")
                    .query(&[
                        ("is_public", "false"),
                        ("is_favorite", if favorite { "true" } else { "false" }),
                    ])
                    .multipart(form),
            )
            .await?;
        resp.json().await.map_err(|e| Error::Decode(e.to_string()))
    }

    pub async fn set_collection_member(
        &self,
        id: i64,
        rom_id: i64,
        member: bool,
    ) -> Result<(), Error> {
        let method = if member {
            reqwest::Method::POST
        } else {
            reqwest::Method::DELETE
        };
        self.send(
            self.request(method, &format!("/api/collections/{id}/roms"))
                .json(&serde_json::json!({ "rom_ids": [rom_id] })),
        )
        .await
        .map(|_| ())
    }

    pub async fn rename_collection(&self, id: i64, name: &str) -> Result<(), Error> {
        let current: RemoteCollection = self
            .get_json(&format!("/api/collections/{id}"), &[])
            .await?;
        let rom_ids = serde_json::to_string(&current.rom_ids).expect("ids serialize");
        let form = reqwest::multipart::Form::new()
            .text("rom_ids", rom_ids)
            .text("name", name.to_string());
        self.send(
            self.request(reqwest::Method::PUT, &format!("/api/collections/{id}"))
                .multipart(form),
        )
        .await
        .map(|_| ())
    }

    pub async fn delete_collection(&self, id: i64) -> Result<(), Error> {
        self.send(self.request(reqwest::Method::DELETE, &format!("/api/collections/{id}")))
            .await
            .map(|_| ())
    }

    pub async fn avatar(&self, user_id: i64) -> Result<Vec<u8>, Error> {
        self.fetch_bytes(&format!("/api/users/{user_id}/avatar"))
            .await
    }

    pub async fn rom_ids(&self) -> Result<Vec<i64>, Error> {
        self.get_json("/api/roms/identifiers", &[]).await
    }

    pub async fn fetch_bytes(&self, path: &str) -> Result<Vec<u8>, Error> {
        let resp = self.send(self.request(reqwest::Method::GET, path)).await?;
        Ok(resp.bytes().await.map_err(|_| Error::Unreachable)?.to_vec())
    }

    pub async fn rom_detail(&self, id: i64) -> Result<RomDetail, Error> {
        self.get_json(&format!("/api/roms/{id}"), &[]).await
    }

    pub async fn firmware(&self, platform_id: Option<i64>) -> Result<Vec<Firmware>, Error> {
        let query: Vec<_> = platform_id
            .map(|id| ("platform_id", id.to_string()))
            .into_iter()
            .collect();
        self.get_json("/api/firmware", &query).await
    }

    fn content_url(&self, prefix: &str, file_name: &str) -> Url {
        let mut url = self.url(prefix);
        url.path_segments_mut()
            .expect("http url")
            .pop_if_empty()
            .push(file_name);
        url
    }

    pub fn rom_file_url(&self, rom_id: i64, file: &RomFile) -> Url {
        let mut url = self.content_url(&format!("/api/roms/{rom_id}/content/"), &file.file_name);
        // RomM 5.4's audit log records why a file was fetched; RomP keeps a copy to play.
        url.query_pairs_mut()
            .append_pair("file_ids", &file.id.to_string())
            .append_pair("purpose", "download");
        url
    }

    pub fn firmware_url(&self, firmware: &Firmware) -> Url {
        self.content_url(
            &format!("/api/firmware/{}/content/", firmware.id),
            &firmware.file_name,
        )
    }

    pub async fn list_saves(
        &self,
        rom_id: i64,
        slot: &str,
        device_id: &str,
    ) -> Result<Vec<RemoteSave>, Error> {
        self.get_json(
            "/api/saves",
            &[
                ("rom_id", rom_id.to_string()),
                ("slot", slot.to_string()),
                ("device_id", device_id.to_string()),
            ],
        )
        .await
    }

    pub async fn upload_save(&self, upload: SaveUpload<'_>) -> Result<RemoteSave, Error> {
        let mut query = vec![
            ("rom_id", upload.rom_id.to_string()),
            ("slot", upload.slot.to_string()),
            ("emulator", upload.emulator.to_string()),
            ("device_id", upload.device_id.to_string()),
            ("overwrite", upload.overwrite.to_string()),
            // RomM 5.4 records it as the version this device holds; older RomM ignores it.
            ("content_hash", crate::saves::content_hash(&upload.bytes)),
        ];
        if let Some(session) = upload.session_id {
            query.push(("session_id", session.to_string()));
        }
        let part =
            reqwest::multipart::Part::bytes(upload.bytes).file_name(upload.file_name.to_string());
        let form = reqwest::multipart::Form::new().part("saveFile", part);
        let resp = self
            .send(
                self.request(reqwest::Method::POST, "/api/saves")
                    .query(&query)
                    .multipart(form),
            )
            .await?;
        resp.json().await.map_err(|e| Error::Decode(e.to_string()))
    }

    /// Offers this device in RomM 5.4's "Install on device", or takes it out.
    pub async fn set_remote_install(&self, device_id: &str, on: bool) -> Result<(), Error> {
        self.send(
            self.request(reqwest::Method::PUT, &format!("/api/devices/{device_id}"))
                .json(&serde_json::json!({"capabilities": {"remote_install": on}})),
        )
        .await
        .map(|_| ())
    }

    /// Takes every game waiting to be sent here, and returns all this device holds, oldest first.
    pub async fn claim_installs(&self, device_id: &str) -> Result<Vec<InstallRequest>, Error> {
        let resp = self
            .send(self.request(
                reqwest::Method::POST,
                &format!("/api/devices/{device_id}/installs/claim"),
            ))
            .await?;
        resp.json().await.map_err(|e| Error::Decode(e.to_string()))
    }

    pub async fn report_install(
        &self,
        device_id: &str,
        request_id: &str,
        outcome: InstallOutcome,
        reason: Option<&str>,
    ) -> Result<(), Error> {
        self.send(
            self.request(
                reqwest::Method::PUT,
                &format!("/api/devices/{device_id}/installs/{request_id}"),
            )
            .json(&serde_json::json!({
                "status": outcome.as_str(),
                "reason": install_reason(reason),
            })),
        )
        .await
        .map(|_| ())
    }

    /// The player's notifications, newest first, or `None` from RomM before 5.4, which has none.
    pub async fn notifications(&self) -> Result<Option<Vec<RemoteNotification>>, Error> {
        match self.get_json("/api/notifications", &[]).await {
            Ok(list) => Ok(Some(list)),
            Err(Error::Status(404)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub async fn mark_notifications_read(&self, ids: &[i64]) -> Result<(), Error> {
        // RomM takes at most 200 at a time.
        for chunk in ids.chunks(200) {
            self.send(
                self.request(reqwest::Method::POST, "/api/notifications/read")
                    .json(&serde_json::json!({ "ids": chunk })),
            )
            .await?;
        }
        Ok(())
    }

    pub async fn dismiss_notification(&self, id: i64) -> Result<(), Error> {
        self.send(self.request(reqwest::Method::DELETE, &format!("/api/notifications/{id}")))
            .await
            .map(|_| ())
    }

    pub async fn dismiss_all_notifications(&self) -> Result<(), Error> {
        self.send(self.request(reqwest::Method::DELETE, "/api/notifications"))
            .await
            .map(|_| ())
    }

    /// Tells RomM 5.4 this device now holds the save, so other devices can tell it didn't change.
    pub async fn confirm_save_download(
        &self,
        save_id: i64,
        device_id: &str,
        content_hash: &str,
    ) -> Result<(), Error> {
        self.send(
            self.request(
                reqwest::Method::POST,
                &format!("/api/saves/{save_id}/downloaded"),
            )
            .json(&serde_json::json!({"device_id": device_id, "content_hash": content_hash})),
        )
        .await
        .map(|_| ())
    }

    pub async fn download_save(
        &self,
        save_id: i64,
        device_id: &str,
        session_id: Option<i64>,
    ) -> Result<Vec<u8>, Error> {
        let mut query = vec![
            ("device_id", device_id.to_string()),
            ("optimistic", "true".to_string()),
        ];
        if let Some(session) = session_id {
            query.push(("session_id", session.to_string()));
        }
        let resp = self
            .send(
                self.request(
                    reqwest::Method::GET,
                    &format!("/api/saves/{save_id}/content"),
                )
                .query(&query),
            )
            .await?;
        Ok(resp.bytes().await.map_err(|_| Error::Unreachable)?.to_vec())
    }

    /// A save as the files `core` reads, which RomM 5.5 converts it to, with the path RomM
    /// names a single converted file by.
    pub async fn download_save_for_core(
        &self,
        save_id: i64,
        device_id: &str,
        core: &str,
    ) -> Result<(Vec<u8>, Option<String>), Error> {
        let resp = self
            .send(
                self.request(
                    reqwest::Method::GET,
                    &format!("/api/saves/{save_id}/content"),
                )
                .query(&[
                    ("device_id", device_id),
                    ("optimistic", "true"),
                    ("core", core),
                ]),
            )
            .await?;
        let save_path = resp
            .headers()
            .get("X-Save-Path")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let bytes = resp.bytes().await.map_err(|_| Error::Unreachable)?.to_vec();
        Ok((bytes, save_path))
    }

    pub async fn states(&self, rom_id: i64) -> Result<Vec<RemoteState>, Error> {
        self.get_json("/api/states", &[("rom_id", rom_id.to_string())])
            .await
    }

    pub async fn upload_state(
        &self,
        rom_id: i64,
        emulator: &str,
        file_name: &str,
        bytes: Vec<u8>,
        picture: Option<(String, Vec<u8>)>,
        device_id: Option<&str>,
    ) -> Result<RemoteState, Error> {
        let part = reqwest::multipart::Part::bytes(bytes).file_name(file_name.to_string());
        let mut form = reqwest::multipart::Form::new().part("stateFile", part);
        if let Some((name, png)) = picture {
            form = form.part(
                "screenshotFile",
                reqwest::multipart::Part::bytes(png).file_name(name),
            );
        }
        let resp = self
            .send(
                self.request(reqwest::Method::POST, "/api/states")
                    .query(&[
                        ("rom_id", rom_id.to_string()),
                        ("emulator", emulator.to_string()),
                        // RomM 5.5 keeps the core apart; older versions ignore it.
                        ("core", emulator.to_string()),
                    ])
                    .query(&device_query(device_id))
                    .multipart(form),
            )
            .await?;
        resp.json().await.map_err(|e| Error::Decode(e.to_string()))
    }

    /// Replaces a state's contents, keeping its id and name.
    pub async fn update_state(
        &self,
        id: i64,
        file_name: &str,
        bytes: Vec<u8>,
        picture: Option<(String, Vec<u8>)>,
        device_id: Option<&str>,
    ) -> Result<RemoteState, Error> {
        let part = reqwest::multipart::Part::bytes(bytes).file_name(file_name.to_string());
        let mut form = reqwest::multipart::Form::new().part("stateFile", part);
        if let Some((name, png)) = picture {
            form = form.part(
                "screenshotFile",
                reqwest::multipart::Part::bytes(png).file_name(name),
            );
        }
        let resp = self
            .send(
                self.request(reqwest::Method::PUT, &format!("/api/states/{id}"))
                    .query(&device_query(device_id))
                    .multipart(form),
            )
            .await?;
        resp.json().await.map_err(|e| Error::Decode(e.to_string()))
    }

    /// Renames a state. Only RomM 5.4 and newer can.
    pub async fn rename_state(&self, id: i64, file_name: &str) -> Result<RemoteState, Error> {
        let resp = self
            .send(
                self.request(reqwest::Method::PUT, &format!("/api/states/{id}/file-name"))
                    .json(&serde_json::json!({ "file_name": file_name })),
            )
            .await?;
        resp.json().await.map_err(|e| Error::Decode(e.to_string()))
    }

    pub async fn download_screenshot(&self, id: i64) -> Result<Vec<u8>, Error> {
        self.fetch_bytes(&format!("/api/screenshots/{id}/content"))
            .await
    }

    pub async fn delete_states(&self, ids: &[i64]) -> Result<(), Error> {
        self.send(
            self.request(reqwest::Method::POST, "/api/states/delete")
                .json(&serde_json::json!({ "states": ids })),
        )
        .await
        .map(|_| ())
    }

    pub async fn download_state(&self, id: i64) -> Result<Vec<u8>, Error> {
        self.fetch_bytes(&format!("/api/states/{id}/content")).await
    }

    /// The server's answer whatever its status, for the caller to read how long a busy server
    /// asks to be left alone. `version` is the ETag or date of the file the bytes before
    /// `offset` came from: a server whose file has changed since sends all of it again.
    pub async fn download(
        &self,
        url: Url,
        offset: u64,
        version: Option<&str>,
    ) -> Result<reqwest::Response, Error> {
        let mut req = self.transfer.get(url);
        if let Some(token) = &self.token {
            req = req.bearer_auth(token);
        }
        if offset > 0 {
            req = req.header(reqwest::header::RANGE, format!("bytes={offset}-"));
            if let Some(version) = version {
                req = req.header(reqwest::header::IF_RANGE, version);
            }
        }
        req.send().await.map_err(|e| {
            tracing::debug!("request failed: {e:?}");
            Error::Unreachable
        })
    }

    pub(crate) fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let req = self.http.request(method, self.url(path));
        match &self.token {
            Some(token) => req.bearer_auth(token),
            None => req,
        }
    }

    pub(crate) async fn send(
        &self,
        req: reqwest::RequestBuilder,
    ) -> Result<reqwest::Response, Error> {
        let resp = req.send().await.map_err(|e| {
            tracing::debug!("request failed: {e:?}");
            Error::Unreachable
        })?;
        match refusal(resp.status().as_u16()) {
            None => Ok(resp),
            Some(error) => Err(error),
        }
    }

    pub(crate) async fn get_json<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<T, Error> {
        let resp = self
            .send(self.request(reqwest::Method::GET, path).query(query))
            .await?;
        resp.json().await.map_err(|e| Error::Decode(e.to_string()))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use wiremock::matchers::{
        body_json, body_string_contains, header, header_regex, method, path, query_param,
        query_param_is_missing,
    };
    use wiremock::{Mock, MockServer, ResponseTemplate};

    pub(crate) fn base_of(server: &MockServer, sub: &str) -> Url {
        Url::parse(&format!("{}{sub}", server.uri())).unwrap()
    }

    #[test]
    fn server_candidates_add_schemes_and_trailing_slash() {
        let c = server_candidates(" romm.tvpc.home ").unwrap();
        let c: Vec<_> = c.iter().map(Url::as_str).collect();
        assert_eq!(c, ["https://romm.tvpc.home/", "http://romm.tvpc.home/"]);
        let c = server_candidates("http://host:8080/romm").unwrap();
        assert_eq!(c[0].as_str(), "http://host:8080/romm/");
        assert_eq!(c.len(), 1);
    }

    #[test]
    fn server_candidates_reject_garbage() {
        assert!(server_candidates("").is_err());
        assert!(server_candidates("ftp://host").is_err());
    }

    #[test]
    fn version_check() {
        assert!(check_version("5.3.1").is_ok());
        assert!(check_version("5.0.0-beta.1").is_ok());
        assert!(check_version("development").is_ok());
        assert!(check_version("4.9.2").is_err());
        assert!(check_version("nonsense").is_err());
    }

    #[test]
    fn urls_resolve_under_a_sub_path() {
        let client = Client::new(Url::parse("https://host/romm/").unwrap());
        assert_eq!(
            client.url("/api/heartbeat").as_str(),
            "https://host/romm/api/heartbeat"
        );
        assert_eq!(
            client
                .url("/assets/romm/resources/roms/1/2/cover/small.png?ts=2026-09-25 09:38:20")
                .as_str(),
            "https://host/romm/assets/romm/resources/roms/1/2/cover/small.png?ts=2026-09-25%2009:38:20"
        );
    }

    #[tokio::test]
    async fn heartbeat_reads_version() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/heartbeat"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "SYSTEM": {"VERSION": "5.3.1", "GIT_BRANCH": null, "SHOW_SETUP_WIZARD": false},
                "FRONTEND": {"DISABLE_USERPASS_LOGIN": false}
            })))
            .mount(&server)
            .await;
        let hb = Client::new(base_of(&server, "/"))
            .heartbeat()
            .await
            .unwrap();
        assert_eq!(hb.system.version, "5.3.1");
    }

    #[tokio::test]
    async fn unreachable_server_is_reported() {
        let client = Client::new(Url::parse("http://127.0.0.1:9/").unwrap());
        assert!(matches!(client.heartbeat().await, Err(Error::Unreachable)));
    }

    #[tokio::test]
    async fn device_init_sends_identity_and_scopes() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/auth/device/init"))
            .and(body_json(serde_json::json!({
                "client_device_identifier": "dev-1",
                "name": "RomP on test",
                "client": "Romp",
                "platform": std::env::consts::OS,
                "client_version": env!("CARGO_PKG_VERSION"),
                "requested_scopes": crate::romm::pairing::SCOPES,
            })))
            .respond_with(ResponseTemplate::new(201).set_body_json(serde_json::json!({
                "device_code": "d".repeat(64), "user_code": "FDF64KC5",
                "verification_path": "/pair/device",
                "verification_path_complete": "/pair/device?user_code=FDF64KC5",
                "expires_in": 600, "interval": 5
            })))
            .mount(&server)
            .await;
        let auth = Client::new(base_of(&server, "/"))
            .device_init("dev-1", "RomP on test")
            .await
            .unwrap();
        assert_eq!(auth.user_code, "FDF64KC5");
        assert_eq!((auth.expires_in, auth.interval), (600, 5));
    }

    async fn poll_with(status: u16, body: serde_json::Value) -> PollOutcome {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/auth/device/token"))
            .and(body_json(serde_json::json!({"device_code": "abc"})))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .mount(&server)
            .await;
        Client::new(base_of(&server, "/"))
            .device_token("abc")
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn device_token_outcomes() {
        use serde_json::json;
        assert_eq!(
            poll_with(400, json!({"detail": "authorization_pending"})).await,
            PollOutcome::Pending
        );
        assert_eq!(
            poll_with(400, json!({"detail": "slow_down"})).await,
            PollOutcome::SlowDown
        );
        assert_eq!(
            poll_with(429, json!({"detail": "Too many polling attempts."})).await,
            PollOutcome::SlowDown
        );
        assert_eq!(
            poll_with(400, json!({"detail": "access_denied"})).await,
            PollOutcome::Denied
        );
        assert_eq!(
            poll_with(400, json!({"detail": "expired_token"})).await,
            PollOutcome::Expired
        );
        assert_eq!(
            poll_with(
                200,
                json!({"access_token": "rmm_abc", "device_id": "u", "scopes": ["assets.read"], "expires_at": null})
            )
            .await,
            PollOutcome::Approved {
                token: "rmm_abc".into(),
                scopes: vec!["assets.read".into()]
            }
        );
    }

    fn authed(server: &MockServer) -> Client {
        Client::new(base_of(server, "/")).with_token("rmm_test".into())
    }

    #[tokio::test]
    async fn me_sends_bearer_token() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/users/me"))
            .and(header("authorization", "Bearer rmm_test"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(
                    serde_json::json!({"id": 1, "username": "beshr", "role": "admin"}),
                ),
            )
            .mount(&server)
            .await;
        assert_eq!(authed(&server).me().await.unwrap().username, "beshr");
    }

    #[tokio::test]
    async fn unauthorized_maps_to_error() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/users/me"))
            .respond_with(
                ResponseTemplate::new(401)
                    .set_body_json(serde_json::json!({"detail": "Not authenticated"})),
            )
            .mount(&server)
            .await;
        assert!(matches!(
            authed(&server).me().await,
            Err(Error::Unauthorized)
        ));
    }

    #[tokio::test]
    async fn roms_page_requests_light_pages_in_id_order() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/roms"))
            .and(query_param("offset", "500"))
            .and(query_param("limit", "500"))
            .and(query_param("order_by", "id"))
            .and(query_param("order_dir", "asc"))
            .and(query_param("with_char_index", "false"))
            .and(query_param("with_filter_values", "false"))
            .and(query_param("with_provider_metadata", "false"))
            .and(query_param("with_rom_id_index", "false"))
            .and(query_param("updated_after", "2026-09-25T09:38:20+00:00"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "items": [{
                    "id": 4596, "platform_id": 47, "name": "Tir Na Nog", "fs_name": "Tir Na Nog.tzx",
                    "summary": "s", "updated_at": "2026-09-25T09:38:20+00:00",
                    "path_cover_small": "/assets/romm/resources/roms/47/4596/cover/small.png?ts=2026-09-25 09:38:20",
                    "path_cover_large": "", "fs_size_bytes": 46857, "files": []
                }],
                "total": 4596, "limit": 500, "offset": 500, "char_index": {}, "rom_id_index": [], "filter_values": {}
            })))
            .mount(&server)
            .await;
        let page = authed(&server)
            .roms_page(500, 500, Some("2026-09-25T09:38:20+00:00"))
            .await
            .unwrap();
        assert_eq!(page.items[0].id, 4596);
    }

    #[tokio::test]
    async fn played_roms_asks_for_games_with_a_last_played_time() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/roms"))
            .and(query_param("last_played", "true"))
            .and(query_param("offset", "0"))
            .and(query_param("limit", "100"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "items": [{
                    "id": 7, "platform_id": 1, "name": "A", "fs_name": "a.md", "summary": null,
                    "updated_at": "t", "path_cover_small": null, "path_cover_large": null,
                    "fs_size_bytes": 1, "rom_user": {"last_played": "2026-09-01T10:00:00+00:00"}
                }]
            })))
            .mount(&server)
            .await;
        let page = authed(&server).played_roms(0, 100).await.unwrap();
        assert_eq!(
            page.items[0].last_played(),
            crate::sync::parse_iso("2026-09-01T10:00:00Z")
        );
    }

    #[tokio::test]
    async fn status_roms_asks_for_games_with_any_play_status() {
        let server = MockServer::start().await;
        let mut mock = Mock::given(method("GET"))
            .and(path("/api/roms"))
            .and(query_param("offset", "0"))
            .and(query_param("limit", "100"));
        for status in [
            "now_playing",
            "backlogged",
            "incomplete",
            "finished",
            "completed_100",
            "retired",
            "never_playing",
        ] {
            mock = mock.and(query_param("statuses", status));
        }
        mock.respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "items": [{
                "id": 7, "platform_id": 1, "name": "A", "fs_name": "a.md", "summary": null,
                "updated_at": "t", "path_cover_small": null, "path_cover_large": null,
                "fs_size_bytes": 1, "rom_user": {"backlogged": true}
            }]
        })))
        .mount(&server)
        .await;
        let page = authed(&server).status_roms(0, 100).await.unwrap();
        assert!(page.items[0].play_status().backlogged);
    }

    #[tokio::test]
    async fn set_play_status_sends_every_field_so_cleared_ones_clear() {
        let server = MockServer::start().await;
        Mock::given(method("PUT"))
            .and(path("/api/roms/7/props"))
            .and(query_param_is_missing("update_last_played"))
            .and(body_json(serde_json::json!({
                "now_playing": true, "backlogged": false, "status": null
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/api/roms/8/props"))
            .and(body_json(serde_json::json!({
                "now_playing": false, "backlogged": false, "status": "finished"
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .expect(1)
            .mount(&server)
            .await;
        let client = authed(&server);
        client
            .set_play_status(
                7,
                PlayStatus {
                    now_playing: true,
                    ..PlayStatus::default()
                },
            )
            .await
            .unwrap();
        client
            .set_play_status(
                8,
                PlayStatus {
                    progress: Some(Progress::Finished),
                    ..PlayStatus::default()
                },
            )
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn avatar_downloads_the_users_picture() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/users/3/avatar"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(b"png".to_vec()))
            .mount(&server)
            .await;
        assert_eq!(authed(&server).avatar(3).await.unwrap(), b"png");
    }

    #[tokio::test]
    async fn mark_played_updates_last_played_on_the_server() {
        let server = MockServer::start().await;
        Mock::given(method("PUT"))
            .and(path("/api/roms/7/props"))
            .and(query_param("update_last_played", "true"))
            .and(body_json(serde_json::json!({})))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .expect(1)
            .mount(&server)
            .await;
        authed(&server).mark_played(7).await.unwrap();
    }

    #[tokio::test]
    async fn roms_page_without_since_omits_the_filter() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/roms"))
            .and(query_param_is_missing("updated_after"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"items": [], "total": 0})),
            )
            .mount(&server)
            .await;
        assert!(authed(&server)
            .roms_page(0, 500, None)
            .await
            .unwrap()
            .items
            .is_empty());
    }

    #[tokio::test]
    async fn play_sessions_upload_with_utc_times() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/play-sessions"))
            .and(body_json(serde_json::json!({
                "device_id": "dev",
                "sessions": [{
                    "rom_id": 7,
                    "start_time": "2026-09-30T10:00:00+00:00",
                    "end_time": "2026-09-30T10:30:00+00:00",
                    "duration_ms": 1_800_000
                }]
            })))
            .respond_with(ResponseTemplate::new(201).set_body_json(serde_json::json!({
                "results": [{"index": 0, "status": "created", "id": 1}],
                "created_count": 1, "skipped_count": 0
            })))
            .expect(1)
            .mount(&server)
            .await;
        let start = 1_790_762_400_000;
        authed(&server)
            .upload_play_sessions(
                Some("dev"),
                &[PlaySession {
                    id: 1,
                    rom_id: 7,
                    start_ms: start,
                    end_ms: start + 1_800_000,
                }],
            )
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn now_playing_names_the_game_and_device_and_clears_by_device() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/activity/heartbeat"))
            .and(body_json(
                serde_json::json!({"rom_id": 7, "device_id": "dev"}),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/api/activity/heartbeat"))
            .and(query_param("device_id", "dev"))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;
        let client = authed(&server);
        client.now_playing(7, "dev").await.unwrap();
        client.clear_activity("dev").await.unwrap();
    }

    #[tokio::test]
    async fn recommendations_explain_themselves() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/recommendations"))
            .and(query_param("limit", "24"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                {"rom": {"id": 5, "name": "1942"}, "score": 0.2,
                 "reasons": [{"facet": "franchise", "value": "194X"},
                             {"facet": "company", "value": "Capcom"},
                             {"facet": "company", "value": "Capcom"}],
                 "seed_rom_id": 67, "seed_rom_name": "1943 Kai"},
                {"rom": {"id": 6}, "score": 0.1, "reasons": [], "seed_rom_id": null,
                 "seed_rom_name": null}
            ])))
            .mount(&server)
            .await;
        let picks = authed(&server).recommendations(24).await.unwrap();
        assert_eq!(
            picks,
            [
                (5, "Because you played 1943 Kai · 194X, Capcom".to_string()),
                (6, "Picked for you".to_string())
            ]
        );
    }

    #[tokio::test]
    async fn screenshots_upload_as_a_file_for_the_game() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/screenshots"))
            .and(query_param("rom_id", "7"))
            .and(body_string_contains(
                "name=\"screenshotFile\"; filename=\"Game.png\"",
            ))
            .and(body_string_contains("pngdata"))
            .respond_with(ResponseTemplate::new(201).set_body_json(serde_json::json!({})))
            .expect(1)
            .mount(&server)
            .await;
        authed(&server)
            .upload_screenshot(7, "Game.png", b"pngdata".to_vec())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn retro_achievements_refresh_is_incremental() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/users/3/ra/refresh"))
            .and(body_json(serde_json::json!({"incremental": true})))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&server)
            .await;
        authed(&server).refresh_retro_achievements(3).await.unwrap();
    }

    #[tokio::test]
    async fn play_stats_add_up_every_page() {
        let server = MockServer::start().await;
        let session = |h: u32| {
            serde_json::json!({
                "start_time": format!("2026-09-30T{h:02}:00:00+00:00"),
                "end_time": format!("2026-09-30T{h:02}:30:00+00:00")
            })
        };
        let full: Vec<_> = (0..100).map(|i| session(i % 20)).collect();
        Mock::given(method("GET"))
            .and(path("/api/play-sessions"))
            .and(query_param("rom_id", "7"))
            .and(query_param("offset", "0"))
            .respond_with(ResponseTemplate::new(200).set_body_json(full))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/play-sessions"))
            .and(query_param("offset", "100"))
            .respond_with(ResponseTemplate::new(200).set_body_json(vec![session(21)]))
            .mount(&server)
            .await;
        let stats = authed(&server).play_stats(7).await.unwrap();
        assert_eq!(stats.sessions, 101);
        assert_eq!(stats.total_ms, 101 * 30 * 60_000);
        assert_eq!(
            stats.last_played_ms,
            crate::sync::parse_iso("2026-09-30T21:30:00+00:00")
        );
    }

    #[tokio::test]
    async fn platforms_and_ids() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/platforms"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                {"id": 47, "slug": "zxs", "display_name": "ZX Spectrum", "rom_count": 3, "name": "ZX Spectrum"},
                {"id": 3, "slug": "genesis", "display_name": "Sega Genesis", "rom_count": 9,
                 "abbreviation": "MD", "alternative_names": ["Mega Drive"],
                 "first_release_year": 1988}
            ])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/roms/identifiers"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([1, 2, 3])))
            .mount(&server)
            .await;
        let client = authed(&server);
        let platforms = client.platforms().await.unwrap();
        assert_eq!(platforms[0].display_name, "ZX Spectrum");
        // RomM before 5.4 sends neither, and 5.4 sends both.
        assert_eq!(platforms[0].abbreviation, "");
        assert!(platforms[0].alternative_names.is_empty());
        assert_eq!(platforms[1].abbreviation, "MD");
        assert_eq!(platforms[1].alternative_names, ["Mega Drive"]);
        // Only RomM 5.5 and newer send a console's release year.
        assert_eq!(platforms[0].first_release_year, None);
        assert_eq!(platforms[1].first_release_year, Some(1988));
        assert_eq!(client.rom_ids().await.unwrap(), vec![1, 2, 3]);
    }

    #[tokio::test]
    async fn similar_returns_library_rom_ids_in_order() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/roms/7/similar"))
            .and(query_param("limit", "12"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                {"rom": {"id": 9, "name": "A"}, "score": 3.5, "reasons": [{"facet": "genre", "value": "Shooter"}]},
                {"rom": {"id": 4, "name": "B"}, "score": 1.0, "reasons": []}
            ])))
            .mount(&server)
            .await;
        assert_eq!(authed(&server).similar(7, 12).await.unwrap(), [9, 4]);
    }

    #[tokio::test]
    async fn collection_lists() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/collections/virtual"))
            .and(query_param("type", "genre"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                {"id": "Zz==", "name": "Shooter", "type": "genre", "rom_ids": [1]}
            ])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/collections/smart"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                {"id": 2, "name": "Unplayed", "rom_ids": [1, 2], "is_smart": true, "user_id": 1}
            ])))
            .mount(&server)
            .await;
        let client = authed(&server);
        assert_eq!(
            client.virtual_collections("genre").await.unwrap()[0].name,
            "Shooter"
        );
        assert!(client.smart_collections().await.unwrap()[0].is_smart);
    }

    #[tokio::test]
    async fn creating_and_editing_collections() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/collections"))
            .and(query_param("is_favorite", "true"))
            .and(query_param("is_public", "false"))
            .and(body_string_contains("name=\"name\"\r\n\r\nFavourites"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!(
                {"id": 7, "name": "Favourites", "rom_ids": [], "is_favorite": true, "user_id": 1}
            )))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/collections/7/roms"))
            .and(body_json(serde_json::json!({"rom_ids": [42]})))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/api/collections/7/roms"))
            .and(body_json(serde_json::json!({"rom_ids": [42]})))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/collections/7"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!(
                {"id": 7, "name": "Old", "rom_ids": [3, 4]}
            )))
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/api/collections/7"))
            .and(body_string_contains("[3,4]"))
            .and(body_string_contains("RPGs"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/api/collections/7"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .expect(1)
            .mount(&server)
            .await;
        let client = authed(&server);
        let created = client.create_collection("Favourites", true).await.unwrap();
        assert_eq!(created.id.to_string(), "7");
        client.set_collection_member(7, 42, true).await.unwrap();
        client.set_collection_member(7, 42, false).await.unwrap();
        client.rename_collection(7, "RPGs").await.unwrap();
        client.delete_collection(7).await.unwrap();
    }

    #[test]
    fn content_urls_encode_names_as_one_segment() {
        let client = Client::new(Url::parse("https://host/romm/").unwrap());
        let f = RomFile {
            id: 3705,
            file_name: "Arc (Disc 1) #1?.chd".into(),
            file_path: String::new(),
            file_size_bytes: 0,
            missing_from_fs: false,
            sha1_hash: None,
            category: None,
        };
        assert_eq!(
            client.rom_file_url(3672, &f).as_str(),
            "https://host/romm/api/roms/3672/content/Arc%20(Disc%201)%20%231%3F.chd?file_ids=3705&purpose=download"
        );
        let fw = Firmware {
            id: 81,
            file_name: "scph5501.bin".into(),
            sha1_hash: None,
        };
        assert_eq!(
            client.firmware_url(&fw).as_str(),
            "https://host/romm/api/firmware/81/content/scph5501.bin"
        );
    }

    #[tokio::test]
    async fn rom_detail_and_firmware() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/roms/3672"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "id": 3672, "platform_id": 32, "platform_slug": "psx", "fs_name": "Arc III", "fs_path": "roms/psx",
                "has_multiple_files": true, "files": [{"id": 3705, "file_name": "Disc 1.chd", "file_path": "roms/psx/Arc III",
                "file_size_bytes": 10, "sha1_hash": "ab", "category": "game"}]})))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/firmware"))
            .and(query_param("platform_id", "32"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                {"id": 81, "file_name": "scph5501.bin", "file_path": "bios/psx", "file_size_bytes": 524288, "sha1_hash": null}])))
            .mount(&server)
            .await;
        let client = authed(&server);
        assert_eq!(client.rom_detail(3672).await.unwrap().files[0].id, 3705);
        assert_eq!(
            client.firmware(Some(32)).await.unwrap()[0].file_name,
            "scph5501.bin"
        );
    }

    #[tokio::test]
    async fn downloads_are_not_limited_by_the_request_timeout() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/big"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string("data")
                    .set_delay(Duration::from_millis(1500)),
            )
            .mount(&server)
            .await;
        let client =
            Client::with_request_timeout(base_of(&server, "/"), Duration::from_millis(500));
        assert!(client
            .get_json::<serde_json::Value>("/big", &[])
            .await
            .is_err());
        let resp = client.download(client.url("/big"), 0, None).await.unwrap();
        assert_eq!(resp.text().await.unwrap(), "data");
    }

    /// An HTTPS server whose certificate nobody signed but itself.
    fn self_signed_server() -> Url {
        use std::sync::Arc;
        let key = rcgen::KeyPair::generate().unwrap();
        let cert = rcgen::CertificateParams::new(vec!["localhost".to_string()])
            .unwrap()
            .self_signed(&key)
            .unwrap();
        let key = rustls::pki_types::PrivateKeyDer::try_from(key.serialize_der()).unwrap();
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert.der().clone()], key)
            .unwrap();
        let config = Arc::new(config);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut tls = rustls::ServerConnection::new(config.clone()).unwrap();
                while tls.is_handshaking() && tls.complete_io(&mut stream).is_ok() {}
            }
        });
        Url::parse(&format!("https://localhost:{port}/")).unwrap()
    }

    #[tokio::test]
    async fn hello_tells_an_untrusted_certificate_from_a_server_that_is_not_there() {
        let client = Client::new(self_signed_server());
        assert!(matches!(client.hello().await, Err(Hello::Untrusted)));

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let gone = Client::new(Url::parse(&format!("https://localhost:{port}/")).unwrap());
        assert!(matches!(
            gone.hello().await,
            Err(Hello::Other(Error::Unreachable))
        ));
    }

    #[tokio::test]
    async fn hello_reads_the_heartbeat_and_reports_a_status() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/heartbeat"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "SYSTEM": {"VERSION": "5.3.1"}
            })))
            .mount(&server)
            .await;
        let hb = Client::new(base_of(&server, "/")).hello().await.unwrap();
        assert_eq!(hb.system.version, "5.3.1");
        let elsewhere = Client::new(base_of(&server, "/nothing/"));
        assert!(matches!(
            elsewhere.hello().await,
            Err(Hello::Other(Error::Status(404)))
        ));
    }

    fn save_json(id: i64) -> serde_json::Value {
        serde_json::json!({"id": id, "rom_id": 5, "file_name": "Zelda [2026-09-26_10-00-00].srm",
            "slot": "autosave", "updated_at": "2026-09-26T10:00:00+00:00", "content_hash": "abc",
            "emulator": "snes9x", "device_syncs": []})
    }

    #[tokio::test]
    async fn me_reads_current_device() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/users/me"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                serde_json::json!({"id": 1, "username": "b", "current_device_id": "dev-uuid"}),
            ))
            .mount(&server)
            .await;
        assert_eq!(
            authed(&server)
                .me()
                .await
                .unwrap()
                .current_device_id
                .as_deref(),
            Some("dev-uuid")
        );
    }

    #[tokio::test]
    async fn upload_save_puts_metadata_in_query_and_file_in_multipart() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/saves"))
            .and(query_param("rom_id", "5"))
            .and(query_param("slot", "autosave"))
            .and(query_param("emulator", "snes9x"))
            .and(query_param("device_id", "dev"))
            .and(query_param("session_id", "9"))
            .and(query_param("overwrite", "false"))
            .and(query_param(
                "content_hash",
                crate::saves::md5_hex(b"SRAMDATA"),
            ))
            .and(header_regex("content-type", "^multipart/form-data"))
            .and(body_string_contains(
                "name=\"saveFile\"; filename=\"Zelda.srm\"",
            ))
            .and(body_string_contains("SRAMDATA"))
            .respond_with(ResponseTemplate::new(200).set_body_json(save_json(1)))
            .mount(&server)
            .await;
        let saved = authed(&server)
            .upload_save(SaveUpload {
                rom_id: 5,
                slot: "autosave",
                emulator: "snes9x",
                device_id: "dev",
                session_id: Some(9),
                overwrite: false,
                file_name: "Zelda.srm",
                bytes: b"SRAMDATA".to_vec(),
            })
            .await
            .unwrap();
        assert_eq!(saved.id, 1);
    }

    #[tokio::test]
    async fn notifications_come_newest_first_and_older_romm_has_none() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/notifications"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                {"id": 2, "kind": "scan_completed", "level": "success", "title": null, "body": null,
                 "link": null, "icon": null, "data": {}, "actor": null, "read_at": null,
                 "created_at": "2026-10-17T09:00:00Z"},
                {"id": 1, "kind": "custom", "level": "info", "title": "Hello", "body": "From the admin",
                 "link": null, "icon": null, "data": {}, "actor": null,
                 "read_at": "2026-10-16T09:00:00Z", "created_at": "2026-10-16T08:00:00Z"}
            ])))
            .mount(&server)
            .await;
        let list = authed(&server).notifications().await.unwrap().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(
            (list[0].id, list[0].kind.as_str(), list[0].title.as_deref()),
            (2, "scan_completed", None)
        );
        assert!(list[0].read_at.is_none() && list[1].read_at.is_some());

        let old = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/notifications"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&old)
            .await;
        assert_eq!(authed(&old).notifications().await.unwrap(), None);
    }

    #[tokio::test]
    async fn notifications_are_marked_read_and_dismissed() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/notifications/read"))
            .and(wiremock::matchers::body_json(
                serde_json::json!({"ids": [3, 4]}),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/api/notifications/3"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/api/notifications"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .expect(1)
            .mount(&server)
            .await;
        let client = authed(&server);
        client.mark_notifications_read(&[3, 4]).await.unwrap();
        client.dismiss_notification(3).await.unwrap();
        client.dismiss_all_notifications().await.unwrap();
    }

    #[tokio::test]
    async fn installs_are_offered_claimed_and_reported() {
        let server = MockServer::start().await;
        Mock::given(method("PUT"))
            .and(path("/api/devices/dev"))
            .and(wiremock::matchers::body_json(
                serde_json::json!({"capabilities": {"remote_install": true}}),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/devices/dev/installs/claim"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                {"id": "r1", "user_id": 1, "device_id": "dev", "rom_id": 7, "file_ids": [3, 4],
                 "status": "taken", "reason": null, "created_at": "t", "updated_at": "t"}
            ])))
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/api/devices/dev/installs/r1"))
            .and(wiremock::matchers::body_json(
                serde_json::json!({"status": "failed", "reason": "No space"}),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .expect(1)
            .mount(&server)
            .await;
        let client = authed(&server);
        client.set_remote_install("dev", true).await.unwrap();
        let claimed = client.claim_installs("dev").await.unwrap();
        assert_eq!(
            (
                claimed[0].id.as_str(),
                claimed[0].rom_id,
                claimed[0].file_ids.clone()
            ),
            ("r1", 7, vec![3, 4])
        );
        client
            .report_install("dev", "r1", InstallOutcome::Failed, Some("No space"))
            .await
            .unwrap();
    }

    #[test]
    fn an_install_reason_is_cut_to_what_romm_takes() {
        let long = "x".repeat(600);
        assert_eq!(install_reason(Some(&long)).unwrap().chars().count(), 500);
        assert_eq!(install_reason(None), None);
    }

    #[test]
    fn the_heartbeat_says_whether_installs_are_on() {
        let on: Heartbeat = serde_json::from_value(serde_json::json!({
            "SYSTEM": {"VERSION": "5.4.0"}, "DEVICE_INSTALL": {"ENABLED": true}
        }))
        .unwrap();
        assert!(on.device_install.is_some_and(|d| d.enabled));
        let old: Heartbeat =
            serde_json::from_value(serde_json::json!({"SYSTEM": {"VERSION": "5.3.1"}})).unwrap();
        assert!(old.device_install.is_none());
    }

    #[tokio::test]
    async fn a_downloaded_save_is_confirmed_with_its_hash() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/saves/7/downloaded"))
            .and(wiremock::matchers::body_json(serde_json::json!({
                "device_id": "dev", "content_hash": "abc"
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(save_json(7)))
            .expect(1)
            .mount(&server)
            .await;
        authed(&server)
            .confirm_save_download(7, "dev", "abc")
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn upload_409_is_conflict() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/saves"))
            .respond_with(ResponseTemplate::new(409).set_body_json(
                serde_json::json!({"detail": "Slot has a newer save since your last sync"}),
            ))
            .mount(&server)
            .await;
        let err = authed(&server)
            .upload_save(SaveUpload {
                rom_id: 5,
                slot: "autosave",
                emulator: "snes9x",
                device_id: "dev",
                session_id: None,
                overwrite: false,
                file_name: "Zelda.srm",
                bytes: vec![1],
            })
            .await
            .unwrap_err();
        assert!(matches!(err, Error::Conflict));
    }

    #[tokio::test]
    async fn download_and_list_saves_pass_device() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/saves/1/content"))
            .and(query_param("device_id", "dev"))
            .and(query_param("optimistic", "true"))
            .and(query_param("session_id", "9"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(b"SRAM".to_vec()))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/saves"))
            .and(query_param("rom_id", "5"))
            .and(query_param("slot", "autosave"))
            .and(query_param("device_id", "dev"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!([save_json(1)])),
            )
            .mount(&server)
            .await;
        let client = authed(&server);
        assert_eq!(
            client.download_save(1, "dev", Some(9)).await.unwrap(),
            b"SRAM"
        );
        assert_eq!(
            client.list_saves(5, "autosave", "dev").await.unwrap()[0].id,
            1
        );
    }

    #[tokio::test]
    async fn states_list_upload_download() {
        let server = MockServer::start().await;
        let state = serde_json::json!({"id": 3, "rom_id": 5, "file_name": "slot-1.snes9x.1.63.state",
            "updated_at": "2026-09-26T10:00:00+00:00", "emulator": "snes9x"});
        Mock::given(method("GET"))
            .and(path("/api/states"))
            .and(query_param("rom_id", "5"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!([state.clone()])),
            )
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/states"))
            .and(query_param("rom_id", "5"))
            .and(query_param("emulator", "snes9x"))
            .and(body_string_contains(
                "name=\"stateFile\"; filename=\"slot-1.snes9x.1.63.state\"",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(state))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/states/3/content"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(b"STATE".to_vec()))
            .mount(&server)
            .await;
        let client = authed(&server);
        assert_eq!(client.states(5).await.unwrap()[0].id, 3);
        assert_eq!(
            client
                .upload_state(
                    5,
                    "snes9x",
                    "slot-1.snes9x.1.63.state",
                    b"S".to_vec(),
                    None,
                    None
                )
                .await
                .unwrap()
                .id,
            3
        );
        assert_eq!(client.download_state(3).await.unwrap(), b"STATE");
    }

    fn zelda_state(name: &str) -> serde_json::Value {
        serde_json::json!({"id": 3, "rom_id": 5, "file_name": name,
            "updated_at": "2026-11-06T01:02:03+00:00", "emulator": "snes9x"})
    }

    #[tokio::test]
    async fn a_state_is_uploaded_with_its_core() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/states"))
            .and(query_param("rom_id", "5"))
            .and(query_param("emulator", "snes9x"))
            .and(query_param("core", "snes9x"))
            .respond_with(ResponseTemplate::new(200).set_body_json(zelda_state("Z.state0")))
            .expect(1)
            .mount(&server)
            .await;
        let state = authed(&server)
            .upload_state(5, "snes9x", "Z.state0", b"S".to_vec(), None, None)
            .await
            .unwrap();
        assert_eq!(state.emulator.as_deref(), Some("snes9x"));
    }

    #[tokio::test]
    async fn an_uploaded_state_names_its_device_only_when_there_is_one() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/states"))
            .and(query_param("device_id", "dev"))
            .respond_with(ResponseTemplate::new(200).set_body_json(zelda_state("Z.state0")))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/states"))
            .and(wiremock::matchers::query_param_is_missing("device_id"))
            .respond_with(ResponseTemplate::new(200).set_body_json(zelda_state("Z.state0")))
            .expect(1)
            .mount(&server)
            .await;
        let client = authed(&server);
        client
            .upload_state(5, "snes9x", "Z.state0", b"S".to_vec(), None, Some("dev"))
            .await
            .unwrap();
        client
            .upload_state(5, "snes9x", "Z.state0", b"S".to_vec(), None, None)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn an_updated_state_names_its_device_only_when_there_is_one() {
        let server = MockServer::start().await;
        Mock::given(method("PUT"))
            .and(path("/api/states/3"))
            .and(query_param("device_id", "dev"))
            .respond_with(ResponseTemplate::new(200).set_body_json(zelda_state("Z.state0")))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/api/states/3"))
            .and(wiremock::matchers::query_param_is_missing("device_id"))
            .respond_with(ResponseTemplate::new(200).set_body_json(zelda_state("Z.state0")))
            .expect(1)
            .mount(&server)
            .await;
        let client = authed(&server);
        client
            .update_state(3, "Z.state0", b"S".to_vec(), None, Some("dev"))
            .await
            .unwrap();
        client
            .update_state(3, "Z.state0", b"S".to_vec(), None, None)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn a_state_is_updated_in_place_and_renamed() {
        let server = MockServer::start().await;
        let name = "Zelda [2026-11-06_01-02-03-456].state0";
        Mock::given(method("PUT"))
            .and(path("/api/states/3"))
            .and(body_string_contains("name=\"stateFile\""))
            .respond_with(ResponseTemplate::new(200).set_body_json(zelda_state("old.state0")))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/api/states/3/file-name"))
            .and(wiremock::matchers::body_json(
                serde_json::json!({"file_name": name}),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(zelda_state(name)))
            .expect(1)
            .mount(&server)
            .await;
        let client = authed(&server);
        let updated = client
            .update_state(
                3,
                name,
                b"S".to_vec(),
                Some(("s.png".into(), b"P".to_vec())),
                None,
            )
            .await
            .unwrap();
        assert_eq!(updated.id, 3);
        assert_eq!(client.rename_state(3, name).await.unwrap().file_name, name);
    }

    #[tokio::test]
    async fn an_older_romm_refusing_a_rename_is_an_error_not_a_panic() {
        let server = MockServer::start().await;
        Mock::given(method("PUT"))
            .and(path("/api/states/3/file-name"))
            .respond_with(ResponseTemplate::new(405))
            .mount(&server)
            .await;
        assert!(matches!(
            authed(&server).rename_state(3, "x.state0").await,
            Err(Error::Status(405))
        ));
    }

    #[test]
    fn a_state_without_an_emulator_still_reads() {
        let state: RemoteState = serde_json::from_value(serde_json::json!({
            "id": 3, "rom_id": 5, "file_name": "x.state", "updated_at": "t"}))
        .unwrap();
        assert_eq!(state.emulator, None);
    }

    #[test]
    fn rom_parses_sibling_ids() {
        let mut json = serde_json::json!({
            "id": 1, "platform_id": 2, "name": "X", "fs_name": "X.bin",
            "summary": null, "updated_at": "t", "path_cover_small": null,
            "path_cover_large": null, "fs_size_bytes": 1,
            "sibling_roms": [{"id": 7, "name": "X", "fs_name_no_tags": "X",
                "fs_name_no_ext": "X (Japan)", "is_main_sibling": false}]
        });
        let rom: crate::romm::types::Rom = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(rom.sibling_roms, [crate::romm::types::SiblingRom { id: 7 }]);
        json.as_object_mut().unwrap().remove("sibling_roms");
        let rom: crate::romm::types::Rom = serde_json::from_value(json).unwrap();
        assert!(rom.sibling_roms.is_empty());
    }

    #[test]
    fn rom_parses_match_ids() {
        let rom: crate::romm::types::Rom = serde_json::from_value(serde_json::json!({
            "id": 1, "platform_id": 2, "name": "X", "fs_name": "X.bin",
            "summary": null, "updated_at": "t", "path_cover_small": null,
            "path_cover_large": null, "fs_size_bytes": 1,
            "igdb_id": null, "ra_id": 5, "flashpoint_id": "abc-1"
        }))
        .unwrap();
        assert_eq!(rom.match_ids.igdb_id, None);
        assert_eq!(rom.match_ids.ra_id, Some(5));
        assert_eq!(rom.match_ids.flashpoint_id.as_deref(), Some("abc-1"));
        assert_eq!(rom.match_ids.steam_id, None);
    }

    #[tokio::test]
    async fn picked_rom_ids_asks_for_the_grouped_index() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/roms"))
            .and(query_param("group_by_meta_id", "true"))
            .and(query_param("with_rom_id_index", "true"))
            .and(query_param("limit", "1"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"items": [], "rom_id_index": [3, 1, 2]})),
            )
            .mount(&server)
            .await;
        let client = Client::new(base_of(&server, "/"));
        assert_eq!(client.picked_rom_ids().await.unwrap(), vec![3, 1, 2]);
    }

    #[tokio::test]
    async fn picked_rom_ids_is_empty_without_an_index() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/roms"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"items": []})),
            )
            .mount(&server)
            .await;
        let client = Client::new(base_of(&server, "/"));
        assert_eq!(client.picked_rom_ids().await.unwrap(), Vec::<i64>::new());
    }

    #[tokio::test]
    async fn set_main_version_puts_the_flag() {
        let server = MockServer::start().await;
        Mock::given(method("PUT"))
            .and(path("/api/roms/5/props"))
            .and(body_json(serde_json::json!({"is_main_sibling": true})))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .expect(1)
            .mount(&server)
            .await;
        let client = Client::new(base_of(&server, "/"));
        client.set_main_version(5).await.unwrap();
    }
}
