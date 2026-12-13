use super::Controller;
use crate::romm::client::Client;
use crate::romm::types::RomDetail;
use crate::store::Store;
use serde::{Deserialize, Serialize};
use slint::{ModelRc, SharedString, VecModel};
use std::io::Write;
use std::path::{Path, PathBuf};
use tr::tr;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub(super) struct Patch {
    base: i64,
    id: i64,
    name: String,
    extension: String,
    revision: u64,
}

pub(super) fn choices(rom: &RomDetail, extensions: &[String]) -> Vec<Patch> {
    let extension = |name: &str| {
        Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
    };
    let mut bases = rom.files.iter().filter(|f| {
        !f.missing_from_fs
            && f.category.as_deref().is_none_or(|c| c == "game")
            && matches!(
                extension(&f.file_name).as_str(),
                "nes" | "sfc" | "smc" | "gb" | "gbc" | "gba" | "md" | "gen" | "sms" | "gg" | "pce"
            )
    });
    let Some(base) = bases.next() else {
        return Vec::new();
    };
    if bases.next().is_some() || crate::cores::core_for_platform(&rom.platform_slug).is_none() {
        return Vec::new();
    }
    rom.files
        .iter()
        .filter(|f| {
            let ext = extension(&f.file_name);
            !f.missing_from_fs
                && f.category.as_deref() == Some("patch")
                && extensions
                    .iter()
                    .any(|e| e.trim_start_matches('.').eq_ignore_ascii_case(&ext))
        })
        .map(|f| Patch {
            base: base.id,
            id: f.id,
            name: f.file_name.clone(),
            extension: extension(&base.file_name),
            revision: crate::paths::fnv1a(
                format!(
                    "{:?}:{}:{:?}:{}",
                    base.sha1_hash, base.file_size_bytes, f.sha1_hash, f.file_size_bytes
                )
                .as_bytes(),
            ),
        })
        .collect()
}

pub(super) fn selected(store: &Store, id: i64) -> Option<Patch> {
    let json = store.get(&format!("patch:{id}"))?;
    serde_json::from_str(&json).ok()
}

pub(super) fn cache_dir(server: &str, id: i64) -> PathBuf {
    crate::paths::data_dir()
        .join("patches")
        .join(crate::paths::server_key(server))
        .join(id.to_string())
}

impl Patch {
    pub(super) fn same_files(&self, other: &Self) -> bool {
        self.id == other.id && self.base == other.base
    }

    pub(super) fn save_label(&self) -> String {
        format!("RomP patch {}-{}", self.base, self.id)
    }

    pub(super) async fn prepare(
        &self,
        dir: &Path,
        client: Option<&Client>,
    ) -> Result<PathBuf, String> {
        let path = dir.join(format!(
            "{}-{}-{:016x}.{}",
            self.base, self.id, self.revision, self.extension
        ));
        if path.is_file() {
            return Ok(path);
        }
        let client = client.ok_or_else(|| tr!("Connect to RomM to download this patch."))?;
        let req = client
            .request(
                reqwest::Method::POST,
                &format!("/api/roms/{}/patch", self.base),
            )
            .multipart(reqwest::multipart::Form::new().text("patch_file_id", self.id.to_string()));
        let mut response = client
            .send(req)
            .await
            .map_err(|e| tr!("Couldn't apply the patch: {e}.", e))?;
        if response
            .headers()
            .get("x-patch-validated")
            .is_some_and(|v| v == "false")
        {
            return Err(tr!("This patch doesn't match the original game."));
        }
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
            tmp.write_all(&chunk).map_err(|e| e.to_string())?;
        }
        if tmp.as_file().metadata().map_err(|e| e.to_string())?.len() == 0 {
            return Err(tr!("RomM returned an empty patched game."));
        }
        tmp.persist(&path).map_err(|e| e.to_string())?;
        Ok(path)
    }
}

pub(super) async fn update_catalog(client: &Client, rom: &RomDetail) {
    let id = rom.id;
    let patch_files = rom
        .files
        .iter()
        .any(|f| f.category.as_deref() == Some("patch"));
    let patches = if patch_files {
        client.heartbeat().await.ok().map(|h| {
            h.rom_patcher
                .map_or_else(Vec::new, |p| choices(rom, &p.supported_extensions))
        })
    } else {
        Some(Vec::new())
    };
    if let Some(patches) = patches {
        let base = client.base().clone();
        super::on_ui(move |c| {
            if c.server() != base.as_str() {
                return;
            }
            let store = c.shared.store.lock().unwrap();
            let key = format!("patches:{id}");
            if patches.is_empty() {
                store.remove(&key);
            } else {
                store.set(
                    &key,
                    &serde_json::to_string(&patches).expect("patches serialize"),
                );
            }
            if let Some(selected) = selected(&store, id) {
                if let Some(updated) = patches.iter().find(|p| p.same_files(&selected)) {
                    store.set(
                        &format!("patch:{id}"),
                        &serde_json::to_string(updated).expect("patch serializes"),
                    );
                }
            }
            drop(store);
            if c.current_game_id() == Some(id) {
                c.refresh_patches(id);
            }
        });
    }
}

impl Controller {
    pub(super) fn refresh_patches(&self, id: i64) {
        let Some(ui) = self.ui() else { return };
        let store = self.shared.store.lock().unwrap();
        let patches: Vec<Patch> = store
            .get(&format!("patches:{id}"))
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let selected = selected(&store, id);
        let mut labels: Vec<SharedString> = Vec::new();
        let mut index = 0;
        if self.channels.get() != Some(false)
            && store.chosen_file(id).is_none()
            && (!patches.is_empty() || selected.is_some())
        {
            labels.push(tr!("Original game").into());
            for patch in &patches {
                if selected.as_ref().is_some_and(|s| s.id == patch.id) {
                    index = labels.len() as i32;
                }
                labels.push(patch.name.as_str().into());
            }
            if let Some(selected) = selected.filter(|_| index == 0) {
                index = labels.len() as i32;
                labels.push(selected.name.into());
            }
        }
        ui.set_game_patches(ModelRc::new(VecModel::from(labels)));
        ui.set_game_patch_index(index);
        drop(store);
        self.show_big_picture_game();
    }

    pub(super) fn choose_patch(&self, index: i32) {
        let Some(detail) = self.current_game() else {
            return;
        };
        let id = detail.id;
        if !self.can_switch_saves(id) {
            return self.refresh_patches(id);
        }
        {
            let store = self.shared.store.lock().unwrap();
            let key = format!("patch:{id}");
            if index <= 0 {
                store.remove(&key);
            } else {
                let patches: Vec<Patch> = store
                    .get(&format!("patches:{id}"))
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_default();
                if let Some(patch) = patches.get(index as usize - 1) {
                    store.set(
                        &key,
                        &serde_json::to_string(patch).expect("patch serializes"),
                    );
                }
            }
        }
        self.refresh_patches(id);
        self.forget_history();
        self.show_save_slots(&detail);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::romm::client::tests::base_of;
    use serde_json::json;
    use wiremock::matchers::{body_string_contains, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn rom() -> RomDetail {
        serde_json::from_value(json!({
            "id":1, "platform_slug":"nes", "fs_name":"game", "fs_path":"roms/nes", "has_multiple_files":true,
            "files":[{"id":10,"file_name":"Game.nes","file_path":"game","file_size_bytes":16,"category":"game"},
                     {"id":20,"file_name":"English.ips","file_path":"game/patch","file_size_bytes":8,"category":"patch"}]
        })).unwrap()
    }

    #[test]
    fn only_a_supported_patch_with_an_unambiguous_base_is_offered() {
        let mut rom = rom();
        assert!(choices(&rom, &[]).is_empty());
        let extensions = [".IPS".to_string()];
        assert_eq!(
            choices(&rom, &extensions)[0].save_label(),
            "RomP patch 10-20"
        );
        rom.files.push(rom.files[0].clone());
        assert!(choices(&rom, &extensions).is_empty());
    }

    #[tokio::test]
    async fn a_patch_is_cached_for_offline_play_only_after_validation() {
        for valid in [false, true] {
            let server = MockServer::start().await;
            let dir = tempfile::tempdir().unwrap();
            let patch = choices(&rom(), &["ips".to_string()]).remove(0);
            Mock::given(method("POST"))
                .and(path("/api/roms/10/patch"))
                .and(body_string_contains("patch_file_id"))
                .and(body_string_contains("20"))
                .respond_with(
                    ResponseTemplate::new(200)
                        .insert_header("x-patch-validated", if valid { "true" } else { "false" })
                        .set_body_bytes(b"patched".to_vec()),
                )
                .expect(1)
                .mount(&server)
                .await;
            let client = Client::new(base_of(&server, "/"));
            let result = patch.prepare(dir.path(), Some(&client)).await;
            assert_eq!(result.is_ok(), valid);
            let offline = patch.prepare(dir.path(), None).await;
            assert_eq!(offline.is_ok(), valid);
            if let Ok(path) = offline {
                assert_eq!(std::fs::read(path).unwrap(), b"patched");
            } else {
                assert_eq!(dir.path().read_dir().unwrap().count(), 0);
            }
        }
    }
}
