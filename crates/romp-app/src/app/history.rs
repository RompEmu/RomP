use super::save_sync::{known_or_ask, retry_later, unreadable_text, version_key};
use super::{on_ui, Controller};
use crate::channels::{self, HistoryRow, Outcome, Session};
use crate::romm::client::{Client, Error};
use crate::saves::GameSaves;
use crate::store::{GameDetail, Store};
use crate::HistoryEntry;
use slint::{ModelRc, VecModel};
use std::sync::Mutex;
use tr::tr;

/// How far back the section lists; RomM keeps more, which its own pages show.
const HISTORY_LIMIT: u32 = 20;

/// What the History section shows for a game.
#[derive(Debug, PartialEq)]
pub(super) enum History {
    /// Nothing: the game does not sync, or this device is not paired.
    Hidden,
    Rows(Vec<HistoryRow>),
    NeedsNewer,
    Offline,
    Failed,
}

impl History {
    pub(super) fn note(&self) -> String {
        match self {
            History::Hidden | History::Rows(_) => String::new(),
            History::NeedsNewer => tr!("Save history needs RomM 5.5 or newer."),
            History::Offline => tr!("Connect to your server to see this game's save history."),
            History::Failed => tr!("Couldn't load this game's save history."),
        }
    }

    pub(super) fn rows(&self) -> &[HistoryRow] {
        match self {
            History::Rows(rows) => rows,
            _ => &[],
        }
    }
}

/// The game's history on RomM, with what RomM said of channels if it was asked. A server
/// before 5.5 is asked nothing past its heartbeat.
pub(super) async fn load_history(
    client: &Client,
    store: &Mutex<Store>,
    device_id: &str,
    game: &GameSaves,
    known: Option<bool>,
) -> (Option<bool>, History) {
    let channels = known_or_ask(client, known).await;
    let history = match channels {
        None => History::Failed,
        Some(false) => History::NeedsNewer,
        Some(true) => match listed_rows(client, store, device_id, game).await {
            Ok(rows) => History::Rows(rows),
            Err(e) => {
                tracing::warn!("listing {}'s save history on RomM: {e}", game.title);
                History::Failed
            }
        },
    };
    (channels, history)
}

/// The recorded channel's snapshots; none before this device has synced the game there.
async fn listed_rows(
    client: &Client,
    store: &Mutex<Store>,
    device_id: &str,
    game: &GameSaves,
) -> Result<Vec<HistoryRow>, Error> {
    let record = store.lock().unwrap().channel_record(
        game.rom_id,
        game.record_variant(),
        &game.save_emulator,
    );
    let Some(record) = record.filter(|r| r.held_snapshot_id.is_some()) else {
        return Ok(Vec::new());
    };
    let snapshots = client.snapshots(&record.channel_id, HISTORY_LIMIT).await?;
    // The listing does not say which is current; the channel does, and another device may have
    // moved it past what this one holds.
    let current = match game.channel_file_id {
        Some(file) => client
            .channels(file, device_id)
            .await?
            .into_iter()
            .find(|c| c.id == record.channel_id)
            .and_then(|c| c.current.map(|s| s.id)),
        None => record.held_snapshot_id,
    };
    Ok(channels::history_rows(&snapshots, current, device_id))
}

/// Pins or unpins a snapshot, then marks its row as RomM now has it.
pub(super) async fn pin(
    client: &Client,
    mut rows: Vec<HistoryRow>,
    id: i64,
    pinned: bool,
) -> Result<Vec<HistoryRow>, Error> {
    let snapshot = client.pin_snapshot(id, pinned).await?;
    for row in rows.iter_mut().filter(|r| r.id == id) {
        row.pinned = snapshot.is_pinned;
    }
    Ok(rows)
}

/// What a game's page says once going back to an earlier save is done.
pub(super) fn restore_status(result: &Result<Outcome, Error>) -> String {
    match result {
        Ok(Outcome::InSync | Outcome::Uploaded | Outcome::Downloaded) => {
            tr!("Went back to the earlier save. What was here before is kept as a backup.")
        }
        Ok(Outcome::Conflict(_) | Outcome::OldConflict(_)) => tr!(
            "The save here and the one on RomM differ. You'll be asked which to keep next time you play."
        ),
        Ok(Outcome::Unreadable) => unreadable_text(),
        Err(Error::Conflict) => tr!("The save on RomM changed. Try again."),
        Err(e) if retry_later(e) => tr!("Connect to your server to go back to an earlier save."),
        Err(e) => tr!("Couldn't go back to that save: {e}.", e),
    }
}

fn entry(row: &HistoryRow, now: std::time::SystemTime) -> Option<HistoryEntry> {
    let when = crate::sync::parse_iso(&row.when).map_or_else(
        || row.when.clone(),
        |ms| {
            let at = std::time::UNIX_EPOCH
                + std::time::Duration::from_millis(u64::try_from(ms).unwrap_or(0));
            crate::slots::when(at, now)
        },
    );
    Some(HistoryEntry {
        id: i32::try_from(row.id).ok()?,
        when: when.into(),
        device: row.device.clone().into(),
        current: row.current,
        pinned: row.pinned,
        unused: row.unused,
    })
}

impl Controller {
    /// Loads the game's history on RomM into its page, keeping what is shown until it comes.
    pub(super) fn show_history(&self, detail: &GameDetail) {
        let id = detail.id;
        if self.history.borrow().as_ref().map(|(shown, _)| *shown) != Some(id) {
            self.render_history(id, History::Hidden);
        }
        let game = self.game_saves(detail);
        let (Some(client), Some(device), Some(game)) =
            (self.client.borrow().clone(), self.sync_device(), game)
        else {
            return self.render_history(id, History::Hidden);
        };
        let known = self.channels.get();
        if known == Some(false) {
            return self.render_history(id, History::NeedsNewer);
        }
        if self.offline.get() {
            return self.render_history(id, History::Offline);
        }
        let store = self.shared.store.clone();
        self.shared.rt.spawn(async move {
            let (channels, history) = load_history(&client, &store, &device, &game, known).await;
            let base = client.base().clone();
            on_ui(move |c| {
                c.heard_channels(&base, channels);
                if c.current_game_id() == Some(id) {
                    c.render_history(id, history);
                }
            });
        });
    }

    fn render_history(&self, id: i64, history: History) {
        self.show_history_rows(id, history.rows().to_vec(), history.note());
    }

    fn show_history_rows(&self, id: i64, rows: Vec<HistoryRow>, note: String) {
        if let Some(ui) = self.ui() {
            let now = std::time::SystemTime::now();
            let entries: Vec<HistoryEntry> = rows.iter().filter_map(|r| entry(r, now)).collect();
            ui.set_game_history(ModelRc::new(VecModel::from(entries)));
            ui.set_game_history_note(note.into());
        }
        *self.history.borrow_mut() = Some((id, rows));
    }

    /// Asks first, as going back replaces the save files here.
    pub(super) fn ask_restore_snapshot(&self, snapshot_id: i32) {
        let Some(detail) = self.current_game() else {
            return;
        };
        self.open_dialog(super::collections::DialogAction::RestoreSnapshot {
            rom_id: detail.id,
            snapshot_id: i64::from(snapshot_id),
        });
    }

    pub(super) fn restore_snapshot(&self, rom_id: i64, snapshot_id: i64) {
        let Some(detail) = self.current_game().filter(|d| d.id == rom_id) else {
            return;
        };
        // The emulator writes the save again when the game closes, over the one brought back.
        if self.running.borrow().is_some() || self.preparing.get() {
            return self.game_status(rom_id, tr!("Close the running game first."));
        }
        if self.syncing_game.get() == Some(rom_id) || self.syncs.borrow().syncing(rom_id) {
            return self.game_status(
                rom_id,
                tr!("Still syncing your saves. Try again in a moment."),
            );
        }
        let (Some(client), Some(device), Some(game)) = (
            self.client.borrow().clone(),
            self.sync_device(),
            self.game_saves(&detail),
        ) else {
            return;
        };
        if self.offline.get() || self.channels.get() != Some(true) {
            return self.game_status(
                rom_id,
                tr!("Connect to your server to go back to an earlier save."),
            );
        }
        self.game_status(rom_id, tr!("Going back to the earlier save…"));
        let store = self.shared.store.clone();
        let version = store.lock().unwrap().get(&version_key(&game));
        let token = self.syncs.borrow_mut().begin(rom_id, detail.title.clone());
        self.shared.rt.spawn(async move {
            let result = async {
                let game = super::save_sync::with_channel_file(&client, &store, &game).await?;
                let session = Session {
                    hardcore: false,
                    core_version: version.as_deref(),
                };
                channels::restore(&client, &store, &device, &game, session, snapshot_id).await
            }
            .await;
            if let Err(e) = &result {
                tracing::warn!("going back to snapshot {snapshot_id} of {rom_id}: {e}");
            }
            on_ui(move |c| {
                c.game_status(rom_id, restore_status(&result));
                c.sync_ended(token);
                if let Some(detail) = c.current_game().filter(|d| d.id == rom_id) {
                    c.show_save_slots(&detail);
                }
            });
        });
    }

    pub(super) fn pin_snapshot(&self, snapshot_id: i32, pinned: bool) {
        let Some(id) = self.current_game_id() else {
            return;
        };
        let Some((shown, rows)) = self.history.borrow().clone() else {
            return;
        };
        let Some(client) = self.client.borrow().clone().filter(|_| shown == id) else {
            return;
        };
        let snapshot_id = i64::from(snapshot_id);
        self.shared.rt.spawn(async move {
            let result = pin(&client, rows, snapshot_id, pinned).await;
            on_ui(move |c| match result {
                Ok(answered) => {
                    // Applied to the rows shown now, which a reload may have replaced meanwhile.
                    let shown = c.history.borrow().clone();
                    let pinned = answered
                        .iter()
                        .find(|r| r.id == snapshot_id)
                        .map(|r| r.pinned);
                    if let (Some(pinned), Some((shown, mut rows))) = (pinned, shown) {
                        if shown == id && c.current_game_id() == Some(id) {
                            rows.iter_mut()
                                .filter(|r| r.id == snapshot_id)
                                .for_each(|r| r.pinned = pinned);
                            c.show_history_rows(id, rows, String::new());
                        }
                    }
                }
                Err(e) => {
                    tracing::warn!("pinning snapshot {snapshot_id}: {e}");
                    c.game_status(id, tr!("Couldn't change the pin: {e}.", e));
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channels::HistoryRow;
    use crate::romm::client::tests::base_of;
    use crate::saves::{GameSaves, SRAM_FILE};
    use crate::store::{ChannelRecord, Store};
    use serde_json::json;
    use std::path::Path;
    use std::sync::Mutex;
    use wiremock::matchers::{body_json, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn game(dir: &Path) -> GameSaves {
        GameSaves {
            rom_id: 5,
            dir: dir.to_path_buf(),
            title: "Zelda".into(),
            emulator: "nestopia".into(),
            save_file: SRAM_FILE.into(),
            save_emulator: "nestopia".into(),
            variant: None,
            states_core: None,
            state_base: "Zelda".into(),
            channel_file_id: Some(7),
            channel_file_name: None,
            platform_slug: "nes".into(),
        }
    }

    fn client(server: &MockServer) -> Client {
        Client::new(base_of(server, "/")).with_token("t".into())
    }

    fn store_holding_c1() -> Mutex<Store> {
        let mut store = Store::open_in_memory().unwrap();
        store.set_channel_record(
            5,
            "",
            "nestopia",
            &ChannelRecord {
                channel_id: "c1".into(),
                held_snapshot_id: Some(3),
                adopted: true,
                ..ChannelRecord::default()
            },
        );
        Mutex::new(store)
    }

    fn snapshot(id: i64, pinned: bool) -> serde_json::Value {
        json!({"id": id, "kind": "channel", "parent_snapshot_id": null, "channel_id": "c1",
               "device": {"id": "dev", "name": "Mac", "client": "romp", "is_own": true},
               "is_hardcore": false, "is_pinned": pinned,
               "created_at": "2026-12-07T10:00:00+00:00", "save": null, "states": {}})
    }

    async fn heartbeat(server: &MockServer, save_sync: bool) {
        let mut body = json!({"SYSTEM": {"VERSION": "5.4.0"}});
        if save_sync {
            body["SAVE_SYNC"] = json!({"SNAPSHOT_RETENTION": 10});
        }
        Mock::given(method("GET"))
            .and(path("/api/heartbeat"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(server)
            .await;
    }

    async fn paths(server: &MockServer) -> Vec<String> {
        server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .map(|r| r.url.path().to_string())
            .collect()
    }

    #[tokio::test]
    async fn history_is_not_asked_of_an_older_server() {
        let server = MockServer::start().await;
        heartbeat(&server, false).await;
        let dir = tempfile::tempdir().unwrap();
        let store = store_holding_c1();
        let game = game(dir.path());
        for known in [None, Some(false)] {
            let (asked, history) =
                load_history(&client(&server), &store, "dev", &game, known).await;
            assert_eq!(asked, Some(false));
            assert_eq!(history, History::NeedsNewer);
            assert_eq!(history.note(), "Save history needs RomM 5.5 or newer.");
            assert!(history.rows().is_empty());
        }
        assert_eq!(paths(&server).await, ["/api/heartbeat"]);
    }

    #[tokio::test]
    async fn a_5_5_server_lists_the_recorded_channel() {
        let server = MockServer::start().await;
        heartbeat(&server, true).await;
        Mock::given(method("GET"))
            .and(path("/api/channels"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"id": "c1", "label": "default", "is_own": true, "is_hardcore": false,
                 "rom_file_id": 7, "created_at": "2026-12-07T10:00:00+00:00",
                 "current": snapshot(4, false)}
            ])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/snapshots"))
            .and(wiremock::matchers::query_param("channel_id", "c1"))
            .and(wiremock::matchers::query_param("limit", "20"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!([snapshot(4, false), snapshot(3, true)])),
            )
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (asked, history) = load_history(
            &client(&server),
            &store_holding_c1(),
            "dev",
            &game(dir.path()),
            None,
        )
        .await;
        assert_eq!(asked, Some(true));
        assert_eq!(history.note(), "");
        let rows = history.rows();
        assert_eq!(rows.len(), 2);
        assert!(rows[0].current && !rows[1].current);
        assert!(rows[1].pinned);
    }

    #[tokio::test]
    async fn a_game_never_synced_has_no_history_and_asks_nothing() {
        let server = MockServer::start().await;
        let dir = tempfile::tempdir().unwrap();
        let store = Mutex::new(Store::open_in_memory().unwrap());
        let (_, history) = load_history(
            &client(&server),
            &store,
            "dev",
            &game(dir.path()),
            Some(true),
        )
        .await;
        assert_eq!(history, History::Rows(Vec::new()));
        assert!(paths(&server).await.is_empty());
    }

    #[tokio::test]
    async fn a_failed_listing_says_so_in_one_line() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let (_, history) = load_history(
            &client(&server),
            &store_holding_c1(),
            "dev",
            &game(dir.path()),
            Some(true),
        )
        .await;
        assert_eq!(history, History::Failed);
        assert!(!history.note().is_empty());
        assert!(history.rows().is_empty());
        assert!(!History::Offline.note().is_empty());
    }

    #[tokio::test]
    async fn pinning_updates_the_row() {
        let server = MockServer::start().await;
        Mock::given(method("PATCH"))
            .and(path("/api/snapshots/3"))
            .and(body_json(json!({"is_pinned": true})))
            .respond_with(ResponseTemplate::new(200).set_body_json(snapshot(3, true)))
            .expect(1)
            .mount(&server)
            .await;
        let row = |id, pinned| HistoryRow {
            id,
            when: String::new(),
            device: String::new(),
            current: false,
            pinned,
            unused: false,
        };
        let rows = vec![row(4, false), row(3, false)];
        let rows = pin(&client(&server), rows, 3, true).await.unwrap();
        assert_eq!(rows, [row(4, false), row(3, true)]);
    }
}
