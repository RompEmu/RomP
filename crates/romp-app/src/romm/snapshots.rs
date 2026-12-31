use crate::romm::client::{refusal, Client, Error};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct DeviceRef {
    pub id: Option<String>,
    pub name: Option<String>,
    pub client: Option<String>,
    pub is_own: bool,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct ScreenshotRef {
    pub id: i64,
    pub download_path: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct SnapshotSave {
    pub id: i64,
    #[serde(default)]
    pub content_hash: Option<String>,
    #[serde(default)]
    pub shape: Option<String>,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub emulator: Option<String>,
    #[serde(default)]
    pub core: Option<String>,
    pub download_path: String,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct SnapshotState {
    pub id: i64,
    #[serde(default)]
    pub file_name: String,
    #[serde(default)]
    pub content_hash: Option<String>,
    pub download_path: String,
    #[serde(default)]
    pub screenshot: Option<ScreenshotRef>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Snapshot {
    pub id: i64,
    pub kind: String,
    #[serde(default)]
    pub parent_snapshot_id: Option<i64>,
    #[serde(default)]
    pub channel_id: Option<String>,
    #[serde(default)]
    pub device: Option<DeviceRef>,
    pub is_hardcore: bool,
    pub is_pinned: bool,
    pub created_at: String,
    #[serde(default)]
    pub save: Option<SnapshotSave>,
    /// Core name, then slot name.
    #[serde(default)]
    pub states: BTreeMap<String, BTreeMap<String, SnapshotState>>,
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Channel {
    pub id: String,
    pub label: String,
    pub is_own: bool,
    pub is_hardcore: bool,
    #[serde(default)]
    pub rom_file_id: Option<i64>,
    pub created_at: String,
    #[serde(default)]
    pub current: Option<Snapshot>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Manifest {
    pub rom_file_id: i64,
    pub channel_id: String,
    pub label: String,
    /// `Some(None)` sends null, which says the channel is expected to be empty; `None` leaves
    /// the field out so the server infers it from what this device has seen.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_current_id: Option<Option<i64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_snapshot_id: Option<Option<i64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub save: Option<ManifestSave>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub states: BTreeMap<String, BTreeMap<String, String>>,
    pub is_hardcore: bool,
    pub approve_hardcore_downgrade: bool,
    pub emulator: Option<String>,
    pub core: Option<String>,
    pub core_version: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ManifestSave {
    pub hash: String,
    pub shape: &'static str,
    pub format: &'static str,
}

/// One file of a push, sent under the part name the server expects.
#[derive(Debug, Clone)]
pub struct Part {
    pub name: String,
    pub file_name: String,
    pub bytes: Vec<u8>,
}

// Pushes are rare and short-lived, so boxing the snapshots would only add noise for callers.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, PartialEq)]
pub enum Pushed {
    Created(Snapshot),
    Unchanged(Snapshot),
    /// The channel moved on, so the server kept the push as a branch beside `current`.
    Branched {
        branch: Snapshot,
        current: Option<Snapshot>,
    },
    HardcoreRefused,
    /// Content the server lacks and the push did not send, by part name.
    Missing(Vec<String>),
}

fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, Error> {
    serde_json::from_slice(bytes).map_err(|e| Error::Decode(e.to_string()))
}

impl Client {
    pub async fn channels(&self, rom_file_id: i64, device_id: &str) -> Result<Vec<Channel>, Error> {
        self.get_json(
            "/api/channels",
            &[
                ("rom_file_id", rom_file_id.to_string()),
                ("device_id", device_id.to_string()),
            ],
        )
        .await
    }

    pub async fn create_channel(&self, file: i64, label: &str) -> Result<Channel, Error> {
        let response = self
            .send(
                self.request(reqwest::Method::POST, "/api/channels")
                    .json(&serde_json::json!({"rom_file_id": file, "label": label})),
            )
            .await?;
        response
            .json()
            .await
            .map_err(|e| Error::Decode(e.to_string()))
    }

    /// The newest `limit` snapshots of a channel; RomM serves at most 100 a page.
    pub async fn snapshots(&self, channel_id: &str, limit: u32) -> Result<Vec<Snapshot>, Error> {
        self.get_json(
            "/api/snapshots",
            &[
                ("channel_id", channel_id.to_string()),
                ("limit", limit.to_string()),
            ],
        )
        .await
    }

    /// Inspect a save before restoring it, leaving the device's held snapshot alone.
    pub async fn snapshot(&self, id: i64) -> Result<Snapshot, Error> {
        self.get_json(&format!("/api/snapshots/{id}"), &[]).await
    }

    /// Fetches a snapshot and records it as the one this device holds.
    pub async fn hold_snapshot(&self, id: i64, device_id: &str) -> Result<Snapshot, Error> {
        self.get_json(
            &format!("/api/snapshots/{id}"),
            &[
                ("hold", "true".to_string()),
                ("device_id", device_id.to_string()),
            ],
        )
        .await
    }

    /// Pushes through its own status handling: a 409 here is a branch or a refused hardcore
    /// downgrade, not the plain `Error::Conflict` the other calls make of it.
    pub async fn push_snapshot(
        &self,
        device_id: &str,
        manifest: &Manifest,
        parts: Vec<Part>,
    ) -> Result<Pushed, Error> {
        let json = serde_json::to_string(manifest).map_err(|e| Error::Decode(e.to_string()))?;
        let mut form = reqwest::multipart::Form::new().text("manifest", json);
        for part in parts {
            form = form.part(
                part.name,
                reqwest::multipart::Part::bytes(part.bytes).file_name(part.file_name),
            );
        }
        let resp = self
            .request(reqwest::Method::POST, "/api/snapshots")
            .query(&[("device_id", device_id)])
            .multipart(form)
            .send()
            .await
            .map_err(|e| {
                tracing::debug!("request failed: {e:?}");
                Error::Unreachable
            })?;
        let status = resp.status().as_u16();
        let body = resp.bytes().await.map_err(|_| Error::Unreachable)?;
        let value = || serde_json::from_slice::<serde_json::Value>(&body).unwrap_or_default();
        match status {
            201 => Ok(Pushed::Created(decode(&body)?)),
            200 => Ok(Pushed::Unchanged(decode(&body)?)),
            400 if value()
                .get("missing")
                .is_some_and(serde_json::Value::is_array) =>
            {
                #[derive(Deserialize)]
                struct Missing {
                    missing: Vec<String>,
                }
                Ok(Pushed::Missing(decode::<Missing>(&body)?.missing))
            }
            409 => {
                let value = value();
                if value
                    .get("hardcore_downgrade")
                    .and_then(serde_json::Value::as_bool)
                    == Some(true)
                {
                    return Ok(Pushed::HardcoreRefused);
                }
                if value.get("branch").is_none() {
                    return Err(Error::Conflict);
                }
                #[derive(Deserialize)]
                struct Conflict {
                    branch: Snapshot,
                    #[serde(default)]
                    current: Option<Snapshot>,
                }
                let conflict: Conflict = decode(&body)?;
                Ok(Pushed::Branched {
                    branch: conflict.branch,
                    current: conflict.current,
                })
            }
            status => Err(refusal(status).unwrap_or(Error::Status(status))),
        }
    }

    pub async fn pin_snapshot(&self, id: i64, pinned: bool) -> Result<Snapshot, Error> {
        let resp = self
            .send(
                self.request(reqwest::Method::PATCH, &format!("/api/snapshots/{id}"))
                    .json(&serde_json::json!({ "is_pinned": pinned })),
            )
            .await?;
        resp.json().await.map_err(|e| Error::Decode(e.to_string()))
    }

    /// Fetches a `download_path` the server handed out, which already carries its `/api` prefix
    /// and cache-busting query.
    pub async fn download_path(&self, path: &str) -> Result<Vec<u8>, Error> {
        self.fetch_bytes(path).await
    }

    /// A save as the files `core` reads with `options` set, which pick among its layouts, with
    /// the path RomM names a single converted file by.
    pub async fn download_save_converted(
        &self,
        save_id: i64,
        device_id: &str,
        core: &str,
        options: &[(&str, &str)],
    ) -> Result<(Vec<u8>, Option<String>), Error> {
        let mut query = vec![
            ("device_id", device_id.to_string()),
            ("optimistic", "true".to_string()),
            ("core", core.to_string()),
        ];
        // `conversion_params` in RomM's `endpoints/saves.py` takes each as `option=key:value`.
        query.extend(options.iter().map(|(k, v)| ("option", format!("{k}:{v}"))));
        let resp = self
            .send(
                self.request(
                    reqwest::Method::GET,
                    &format!("/api/saves/{save_id}/content"),
                )
                .query(&query),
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

    /// Merges one game's save into the card the device has, so the other games on it are kept.
    pub async fn merge_save_into_card(
        &self,
        save_id: i64,
        core: &str,
        container_path: &str,
        card: Vec<u8>,
        device_id: &str,
    ) -> Result<Vec<u8>, Error> {
        let form = reqwest::multipart::Form::new().part(
            "container",
            reqwest::multipart::Part::bytes(card).file_name("container"),
        );
        let resp = self
            .send(
                self.request(
                    reqwest::Method::POST,
                    &format!("/api/saves/{save_id}/content"),
                )
                .query(&[
                    ("core", core),
                    ("container_path", container_path),
                    ("device_id", device_id),
                ])
                .multipart(form),
            )
            .await?;
        Ok(resp.bytes().await.map_err(|_| Error::Unreachable)?.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::romm::client::tests::base_of;
    use wiremock::matchers::{
        body_json, body_string_contains, method, path, query_param, query_param_is_missing,
    };
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn authed(server: &MockServer) -> Client {
        Client::new(base_of(server, "/")).with_token("rmm_test".into())
    }

    fn snapshot_json(id: i64) -> serde_json::Value {
        serde_json::json!({
            "id": id, "digest": "sha256:x", "kind": "auto", "parent_snapshot_id": null,
            "channel_id": "0193a1c2-0000-7000-8000-000000000001",
            "device": {"id": "dev", "name": "Mac", "client": "romp", "is_own": true},
            "is_hardcore": false, "is_pinned": false, "pin_count": 0,
            "created_at": "2026-12-07T10:00:00+00:00", "held_by": [],
            "save": {"id": 4, "file_name": "a.srm", "content_hash": "sha256:a", "shape": "file",
                "format": "native", "emulator": "snes9x", "core": "snes9x",
                "download_path": "/api/saves/4/content?timestamp=1&name=a.srm", "screenshot": null},
            "states": {"snes9x": {"slot-1": {"id": 8, "file_name": "s.state", "content_hash": "sha256:b",
                "download_path": "/api/states/8/content", "screenshot": {"id": 2, "download_path": "/api/screenshots/2/content"}}}},
            "thumbnail": null
        })
    }

    #[tokio::test]
    async fn channels_asks_for_the_file_and_device() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/channels"))
            .and(query_param("rom_file_id", "7"))
            .and(query_param("device_id", "dev"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                {"id": "c1", "label": "Main", "is_own": true, "is_hardcore": false,
                 "rom_file_id": 7, "created_at": "2026-12-07T10:00:00+00:00", "current": null,
                 "owner_username": "me", "snapshot_count": 0},
                {"id": "c2", "label": "Run", "is_own": true, "is_hardcore": true,
                 "rom_file_id": null, "created_at": "2026-12-07T10:00:00+00:00",
                 "current": snapshot_json(5)}
            ])))
            .mount(&server)
            .await;
        let channels = authed(&server).channels(7, "dev").await.unwrap();
        assert_eq!(channels.len(), 2);
        assert_eq!(channels[0].current, None);
        let current = channels[1].current.as_ref().unwrap();
        assert_eq!(current.id, 5);
        assert_eq!(
            current.save.as_ref().unwrap().core.as_deref(),
            Some("snes9x")
        );
        assert_eq!(
            current.states["snes9x"]["slot-1"]
                .screenshot
                .as_ref()
                .unwrap()
                .id,
            2
        );
        assert!(current.device.as_ref().unwrap().is_own);
    }

    fn manifest(expected: Option<Option<i64>>) -> Manifest {
        Manifest {
            rom_file_id: 7,
            channel_id: "c1".into(),
            label: "Main".into(),
            expected_current_id: expected,
            save: Some(ManifestSave {
                hash: "sha256:a".into(),
                shape: "file",
                format: "native",
            }),
            states: [(
                "nestopia".to_string(),
                [("slot-1".to_string(), "sha256:b".to_string())].into(),
            )]
            .into(),
            ..Default::default()
        }
    }

    fn parts() -> Vec<Part> {
        [
            "save",
            "state:nestopia:slot-1",
            "state:nestopia:slot-1:screenshot",
        ]
        .iter()
        .map(|n| Part {
            name: n.to_string(),
            file_name: "f.bin".into(),
            bytes: vec![1, 2, 3],
        })
        .collect()
    }

    #[tokio::test]
    async fn a_push_sends_the_manifest_and_parts() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/snapshots"))
            .and(query_param("device_id", "dev"))
            .and(body_string_contains("name=\"manifest\""))
            .and(body_string_contains("name=\"save\""))
            .and(body_string_contains("name=\"state:nestopia:slot-1\""))
            .and(body_string_contains(
                "name=\"state:nestopia:slot-1:screenshot\"",
            ))
            .and(body_string_contains("\"expected_current_id\":null"))
            .respond_with(ResponseTemplate::new(201).set_body_json(snapshot_json(1)))
            .mount(&server)
            .await;
        let pushed = authed(&server)
            .push_snapshot("dev", &manifest(Some(None)), parts())
            .await
            .unwrap();
        assert!(matches!(pushed, Pushed::Created(s) if s.id == 1));
    }

    #[test]
    fn an_unset_expectation_leaves_the_key_out_and_a_set_one_sends_it() {
        let none = serde_json::to_string(&manifest(None)).unwrap();
        assert!(!none.contains("expected_current_id"));
        assert!(!none.contains("parent_snapshot_id"));
        let some = serde_json::to_string(&manifest(Some(Some(4)))).unwrap();
        assert!(some.contains("\"expected_current_id\":4"));
        let empty = serde_json::to_string(&Manifest::default()).unwrap();
        assert!(!empty.contains("\"states\""));
        assert!(!empty.contains("\"save\""));
    }

    async fn push_answering(status: u16, body: serde_json::Value) -> Result<Pushed, Error> {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/snapshots"))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .mount(&server)
            .await;
        authed(&server)
            .push_snapshot("dev", &manifest(None), parts())
            .await
    }

    #[tokio::test]
    async fn a_push_reads_each_answer() {
        assert!(matches!(
            push_answering(201, snapshot_json(1)).await.unwrap(),
            Pushed::Created(s) if s.id == 1
        ));
        assert!(matches!(
            push_answering(200, snapshot_json(2)).await.unwrap(),
            Pushed::Unchanged(s) if s.id == 2
        ));
        assert_eq!(
            push_answering(400, serde_json::json!({"missing": ["save"]}))
                .await
                .unwrap(),
            Pushed::Missing(vec!["save".into()])
        );
        let branched = push_answering(
            409,
            serde_json::json!({"branch": snapshot_json(3), "current": snapshot_json(2), "reason": "moved"}),
        )
        .await
        .unwrap();
        assert!(matches!(
            branched,
            Pushed::Branched { branch, current: Some(c) } if branch.id == 3 && c.id == 2
        ));
        let branched = push_answering(
            409,
            serde_json::json!({"branch": snapshot_json(3), "current": null, "reason": "moved"}),
        )
        .await
        .unwrap();
        assert!(matches!(branched, Pushed::Branched { current: None, .. }));
        assert_eq!(
            push_answering(409, serde_json::json!({"hardcore_downgrade": true}))
                .await
                .unwrap(),
            Pushed::HardcoreRefused
        );
        assert!(matches!(
            push_answering(
                400,
                serde_json::json!({"detail": "A manifest part is required"})
            )
            .await,
            Err(Error::Status(400))
        ));
        assert!(matches!(
            push_answering(401, serde_json::json!({})).await,
            Err(Error::Unauthorized)
        ));
        assert!(matches!(
            push_answering(409, serde_json::json!({"detail": "odd"})).await,
            Err(Error::Conflict)
        ));
    }

    #[tokio::test]
    async fn snapshots_ask_for_a_channels_history() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/snapshots"))
            .and(query_param("channel_id", "c1"))
            .and(query_param("limit", "20"))
            .and(query_param_is_missing("hold"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!([snapshot_json(6)])),
            )
            .mount(&server)
            .await;
        assert_eq!(authed(&server).snapshots("c1", 20).await.unwrap()[0].id, 6);
    }

    #[tokio::test]
    async fn hold_names_the_device() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/snapshots/9"))
            .and(query_param("hold", "true"))
            .and(query_param("device_id", "dev"))
            .respond_with(ResponseTemplate::new(200).set_body_json(snapshot_json(9)))
            .mount(&server)
            .await;
        assert_eq!(authed(&server).hold_snapshot(9, "dev").await.unwrap().id, 9);
    }

    #[tokio::test]
    async fn pin_patches_is_pinned() {
        let server = MockServer::start().await;
        Mock::given(method("PATCH"))
            .and(path("/api/snapshots/9"))
            .and(body_json(serde_json::json!({"is_pinned": true})))
            .respond_with(ResponseTemplate::new(200).set_body_json(snapshot_json(9)))
            .mount(&server)
            .await;
        assert_eq!(authed(&server).pin_snapshot(9, true).await.unwrap().id, 9);
    }

    #[tokio::test]
    async fn a_download_path_keeps_its_query_and_sends_the_token() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/saves/4/content"))
            .and(query_param("name", "a.srm"))
            .and(wiremock::matchers::header(
                "authorization",
                "Bearer rmm_test",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![7u8, 8]))
            .mount(&server)
            .await;
        let bytes = authed(&server)
            .download_path("/api/saves/4/content?timestamp=1&name=a.srm")
            .await
            .unwrap();
        assert_eq!(bytes, vec![7, 8]);
    }

    #[tokio::test]
    async fn a_card_merge_names_core_and_path() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/saves/3/content"))
            .and(query_param("core", "pcsx2"))
            .and(query_param("container_path", "Mcd001.ps2"))
            .and(query_param("device_id", "dev"))
            .and(body_string_contains("name=\"container\""))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![9u8, 9, 9]))
            .mount(&server)
            .await;
        let merged = authed(&server)
            .merge_save_into_card(3, "pcsx2", "Mcd001.ps2", vec![1, 2], "dev")
            .await
            .unwrap();
        assert_eq!(merged, vec![9, 9, 9]);
    }
}
