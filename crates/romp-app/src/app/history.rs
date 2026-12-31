use super::save_sync::{known_or_ask, retry_later, unreadable_text, version_key};
use super::{on_ui, Controller};
use crate::channels::{self, HistoryRow, Outcome, Refusal, RestoreError, Session};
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
    /// With whether the channel's current is hardcore, which nothing may be brought back over.
    Rows(Vec<HistoryRow>, bool, Option<super::playthroughs::Choices>),
    NeedsNewer,
    Offline,
    Failed,
}

impl History {
    pub(super) fn note(&self) -> String {
        match self {
            History::Hidden => String::new(),
            History::Rows(_, true, _) => hardcore_text(),
            History::Rows(rows, false, _) if rows.is_empty() => tr!("No earlier saves yet."),
            History::Rows(..) => String::new(),
            History::NeedsNewer => tr!("Save history needs RomM 5.5 or newer."),
            History::Offline => tr!("Connect to your server to see this game's save history."),
            History::Failed => tr!("Couldn't load this game's save history."),
        }
    }

    pub(super) fn rows(&self) -> &[HistoryRow] {
        match self {
            History::Rows(rows, ..) => rows,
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
            Ok(history) => history,
            Err(e) => {
                tracing::warn!("listing {}'s save history on RomM: {e}", game.title);
                History::Failed
            }
        },
    };
    (channels, history)
}

fn hardcore_text() -> String {
    tr!("The save on RomM was made in hardcore mode, so earlier saves can't be brought back here.")
}

/// Browse the channel sync would use without adopting its current snapshot on this device.
async fn listed_rows(
    client: &Client,
    store: &Mutex<Store>,
    device_id: &str,
    game: &GameSaves,
) -> Result<History, Error> {
    let game = super::save_sync::with_channel_file(client, store, game).await?;
    let Some(file) = game.channel_file_id else {
        return Ok(History::Rows(Vec::new(), false, None));
    };
    let listed = client.channels(file, device_id).await?;
    let choices = super::playthroughs::Choices::for_game(file, &listed, &game);
    let Some(channel) = channels::selected_channel(&listed, &game) else {
        return Ok(History::Rows(Vec::new(), false, choices));
    };
    let mut snapshots = client.snapshots(&channel.id, HISTORY_LIMIT).await?;
    let current = channel.current.as_ref();
    // Recent branches can push the current snapshot off the first page.
    if let Some(current) = current.filter(|c| !snapshots.iter().any(|s| s.id == c.id)) {
        snapshots.push(current.clone());
    }
    snapshots.sort_by_key(|s| (current.is_none_or(|c| c.id != s.id), !s.is_pinned));
    let rows = channels::history_rows(&game, &snapshots, current, &channel.id, device_id);
    Ok(History::Rows(
        rows,
        current.is_some_and(|c| c.is_hardcore),
        choices,
    ))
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
pub(super) fn restore_status(result: &Result<Outcome, RestoreError>) -> String {
    match result {
        Ok(Outcome::InSync | Outcome::Uploaded | Outcome::Downloaded) => {
            tr!("Went back to the earlier save. What was here before is kept as a backup.")
        }
        Ok(Outcome::Conflict(c)) if c.renames.is_some() => super::save_sync::slot_choice_status(),
        Ok(Outcome::Conflict(_) | Outcome::OldConflict(_)) => tr!(
            "The save here and the one on RomM differ. You'll be asked which to keep next time you play."
        ),
        Ok(Outcome::Unreadable) => unreadable_text(),
        Ok(Outcome::UnknownFile) => {
            tr!("Couldn't go back to that save: {e}.", e = Error::Status(404))
        }
        Err(RestoreError::Refused(refusal)) => match refusal {
            // Only a running game has a session, and it would write the save over the one brought back.
            Refusal::HardcoreSession => tr!("Close the running game first."),
            Refusal::Moved => tr!("The save on RomM changed. Try again."),
            Refusal::OtherChannel => {
                tr!("This game's history on RomM has changed. Choose the save again.")
            }
            Refusal::HardcoreCurrent => hardcore_text(),
            Refusal::Incomplete => tr!("RomM no longer has all of that save."),
        },
        Err(RestoreError::Failed(Error::Conflict)) => tr!("The save on RomM changed. Try again."),
        Err(RestoreError::Failed(e)) if retry_later(e) => {
            tr!("Connect to your server to go back to an earlier save.")
        }
        Err(RestoreError::Failed(e)) => tr!("Couldn't go back to that save: {e}.", e),
        Err(RestoreError::NotTaken(e)) => tr!(
            "RomM went back to that save, but it couldn't be brought here: {e}. The next sync tries again.",
            e
        ),
    }
}

/// The earlier save is RomM's current already, so the game's next sync brings it here.
fn left_for_the_queue(result: &Result<Outcome, RestoreError>) -> bool {
    matches!(result, Err(RestoreError::NotTaken(_)))
}

fn entry(row: &HistoryRow, now_ms: i64) -> Option<HistoryEntry> {
    let Ok(id) = i32::try_from(row.id) else {
        tracing::warn!(
            snapshot = row.id,
            "a snapshot id too large for the page is left out of the history"
        );
        return None;
    };
    let when = crate::sync::parse_iso(&row.when).map_or_else(
        || row.when.clone(),
        |ms| crate::details::day_and_time(ms, now_ms, crate::sync::local_offset(ms / 1000)),
    );
    Some(HistoryEntry {
        id,
        when: when.into(),
        device: row.device.clone().into(),
        current: row.current,
        pinned: row.pinned,
        unused: row.unused,
        restorable: row.restorable,
    })
}

impl Controller {
    /// Loads the game's history on RomM into its page, keeping what is shown until it comes.
    pub(super) fn show_history(&self, detail: &GameDetail) {
        let id = detail.id;
        if self.history.borrow().as_ref().map(|(shown, ..)| *shown) != Some(id) {
            self.render_history(id, History::Hidden);
        }
        // Each load supersedes the ones before it, whose answers may come back later.
        let generation = self.history_generation.get() + 1;
        self.history_generation.set(generation);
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
                if c.current_game_id() == Some(id) && c.history_generation.get() == generation {
                    c.render_history(id, history);
                }
            });
        });
    }

    /// Another server's rows name its snapshots, so neither they nor a load still on its way may
    /// be shown or pinned against the next one.
    pub(super) fn forget_history(&self) {
        self.history.borrow_mut().take();
        self.history_generation
            .set(self.history_generation.get() + 1);
    }

    fn render_history(&self, id: i64, history: History) {
        self.show_playthroughs(match &history {
            History::Rows(_, _, choices) => choices.clone(),
            _ => None,
        });
        self.show_history_rows(id, history.rows().to_vec(), history.note());
    }

    fn show_history_rows(&self, id: i64, rows: Vec<HistoryRow>, note: String) {
        if let Some(ui) = self.ui() {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
            let entries: Vec<HistoryEntry> = rows.iter().filter_map(|r| entry(r, now)).collect();
            ui.set_game_history(ModelRc::new(VecModel::from(entries)));
            ui.set_game_history_note(note.clone().into());
        }
        *self.history.borrow_mut() = Some((id, rows, note));
    }

    /// Asks first, as going back replaces the save files here.
    pub(super) fn ask_restore_snapshot(&self, snapshot_id: i32) {
        let snapshot_id = i64::from(snapshot_id);
        let shown = self.history.borrow().clone();
        let Some((rom_id, rows, _)) = shown.filter(|(id, ..)| Some(*id) == self.current_game_id())
        else {
            return;
        };
        let Some(row) = rows
            .into_iter()
            .find(|r| r.id == snapshot_id && r.restorable)
        else {
            return;
        };
        self.open_dialog(super::collections::DialogAction::RestoreSnapshot {
            rom_id,
            channel_id: row.channel_id,
            snapshot_id,
        });
    }

    pub(super) fn restore_snapshot(&self, rom_id: i64, channel_id: String, snapshot_id: i64) {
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
            let session = Session {
                hardcore: false,
                core_version: version.as_deref(),
            };
            let result = super::save_sync::on_channel_file(&client, &store, &game, |game| {
                let (client, store, device, channel_id) = (&client, &store, &device, &channel_id);
                async move {
                    channels::restore(
                        client,
                        store,
                        device,
                        &game,
                        session,
                        channel_id,
                        snapshot_id,
                    )
                    .await
                }
            })
            .await;
            if let Err(e) = &result {
                tracing::warn!("going back to snapshot {snapshot_id} of {rom_id}: {e:?}");
            }
            on_ui(move |c| {
                if left_for_the_queue(&result) {
                    c.shared.store.lock().unwrap().add_pending(rom_id);
                }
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
        let Some((shown, rows, _)) = self.history.borrow().clone() else {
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
                    if let (Some(pinned), Some((shown, mut rows, note))) = (pinned, shown) {
                        if shown == id && c.current_game_id() == Some(id) {
                            rows.iter_mut()
                                .filter(|r| r.id == snapshot_id)
                                .for_each(|r| r.pinned = pinned);
                            c.show_history_rows(id, rows, note);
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
            patched: false,
            playthrough: None,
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
    async fn a_new_device_can_browse_without_adopting_a_snapshot() {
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
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([snapshot(3, true)])))
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let store = Mutex::new(Store::open_in_memory().unwrap());
        let (asked, history) =
            load_history(&client(&server), &store, "dev", &game(dir.path()), None).await;
        assert!(store
            .lock()
            .unwrap()
            .channel_record(5, "", "nestopia")
            .is_none());
        assert_eq!(asked, Some(true));
        assert_eq!(history.note(), "");
        let rows = history.rows();
        assert_eq!(rows.len(), 2);
        assert!(rows[0].current && !rows[1].current);
        assert!(rows[1].pinned);
        assert!(rows.iter().all(|r| r.channel_id == "c1"));
    }

    #[tokio::test]
    async fn a_hardcore_current_offers_no_restore_and_says_why() {
        let server = MockServer::start().await;
        let mut current = snapshot(4, false);
        current["is_hardcore"] = json!(true);
        Mock::given(method("GET"))
            .and(path("/api/channels"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"id": "c1", "label": "default", "is_own": true, "is_hardcore": true,
                 "rom_file_id": 7, "created_at": "2026-12-07T10:00:00+00:00",
                 "current": current.clone()}
            ])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/snapshots"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!([current, snapshot(3, false)])),
            )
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
        assert_eq!(history.rows().len(), 2);
        assert!(history.rows().iter().all(|r| !r.restorable));
        assert_eq!(
            history.note(),
            "The save on RomM was made in hardcore mode, so earlier saves can't be brought back here."
        );
    }

    #[tokio::test]
    async fn a_game_without_a_server_channel_has_no_history() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/channels"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .mount(&server)
            .await;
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
        assert_eq!(history.rows(), []);
        assert_eq!(history.note(), "No earlier saves yet.");
        assert_eq!(paths(&server).await, ["/api/channels"]);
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
            channel_id: "c1".into(),
            when: String::new(),
            device: String::new(),
            current: false,
            pinned,
            unused: false,
            restorable: true,
        };
        let rows = vec![row(4, false), row(3, false)];
        let rows = pin(&client(&server), rows, 3, true).await.unwrap();
        assert_eq!(rows, [row(4, false), row(3, true)]);
    }

    #[test]
    fn only_a_restore_romm_took_is_left_for_the_queue() {
        assert!(left_for_the_queue(&Err(RestoreError::NotTaken(
            Error::Unreachable
        ))));
        assert!(!left_for_the_queue(&Err(RestoreError::Failed(
            Error::Unreachable
        ))));
        assert!(!left_for_the_queue(&Err(RestoreError::Refused(
            Refusal::Moved
        ))));
        assert!(!left_for_the_queue(&Ok(Outcome::Downloaded)));
    }

    #[test]
    fn every_refusal_is_said_in_a_sentence() {
        use crate::channels::{Refusal, RestoreError};
        let said = |refusal| restore_status(&Err(RestoreError::Refused(refusal)));
        for (refusal, sentence) in [
            (Refusal::HardcoreSession, "Close the running game first."),
            (Refusal::Moved, "The save on RomM changed. Try again."),
            (
                Refusal::OtherChannel,
                "This game's history on RomM has changed. Choose the save again.",
            ),
            (
                Refusal::HardcoreCurrent,
                "The save on RomM was made in hardcore mode, so earlier saves can't be brought back here.",
            ),
            (Refusal::Incomplete, "RomM no longer has all of that save."),
        ] {
            assert_eq!(said(refusal), sentence, "{refusal:?}");
        }
    }
}
