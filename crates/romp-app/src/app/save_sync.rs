use super::{on_ui, Controller};
use crate::cores::{is_default_core, CoreInfo};
use crate::paths;
use crate::play::CoreIdentity;
use crate::romm::client::{Client, Error};
use crate::saves::{self, GameSaves, Keep, SramConflict, SramOutcome};
use crate::store::{GameDetail, Store};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tr::tr;

/// A game ready to start, held while the player is asked something first.
pub(super) struct Launch {
    pub detail: GameDetail,
    pub rom: PathBuf,
    pub core: &'static CoreInfo,
    pub core_path: PathBuf,
}

/// Whether a failed sync before playing is worth asking about: offline play needs no answer.
pub(super) fn asks_before_playing(e: &Error) -> bool {
    !matches!(e, Error::Unreachable)
}

pub(super) struct PendingLaunch {
    pub detail: GameDetail,
    pub rom: PathBuf,
    pub core: &'static CoreInfo,
    pub core_path: PathBuf,
    pub conflict: SramConflict,
}

/// Whether a failed sync may work when tried again: RomM away, busy or briefly failing, or
/// this device not signed in yet.
pub(super) fn retry_later(e: &Error) -> bool {
    match e {
        Error::Unreachable | Error::Cancelled | Error::Unauthorized => true,
        Error::Status(status) => *status >= 500 || matches!(status, 408 | 429),
        Error::Decode(_) | Error::Conflict => false,
    }
}

/// Whether the queue goes on to the next game: not once RomM can't be reached, so quitting
/// doesn't wait for one timeout per game.
pub(super) fn keeps_retrying(result: &Result<SramOutcome, Error>) -> bool {
    !matches!(result, Err(Error::Unreachable))
}

/// Whether a game stays queued after a sync: a conflict is asked about at the next play.
pub(super) fn stays_queued(result: &Result<SramOutcome, Error>) -> bool {
    result.as_ref().err().is_some_and(retry_later)
}

/// The saves being synced right now, by the title of the game they belong to.
#[derive(Default)]
pub(super) struct Syncs {
    next: u64,
    running: std::collections::BTreeMap<u64, (i64, String)>,
}

impl Syncs {
    pub(super) fn begin(&mut self, rom_id: i64, title: String) -> u64 {
        self.next += 1;
        self.running.insert(self.next, (rom_id, title));
        self.next
    }

    pub(super) fn syncing(&self, rom_id: i64) -> bool {
        self.running.values().any(|(id, _)| *id == rom_id)
    }

    pub(super) fn end(&mut self, token: u64) {
        self.running.remove(&token);
    }

    pub(super) fn titles(&self) -> Vec<String> {
        self.running
            .values()
            .map(|(_, title)| title.clone())
            .collect()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.running.is_empty()
    }
}

/// What the quit dialog says is syncing: the game, or how many.
pub(super) fn syncing_label(titles: &[String]) -> String {
    match titles {
        [one] => one.clone(),
        many => tr!("{} games", many.len()),
    }
}

pub(super) fn conflict_text(conflict: &SramConflict) -> String {
    let when = |t: &Option<String>| {
        t.as_deref()
            .and_then(crate::sync::parse_iso)
            .map(|ms| {
                let time =
                    std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms.max(0) as u64);
                crate::sync::iso_utc(time)
                    .replace('T', " ")
                    .replace("+00:00", " UTC")
            })
            .unwrap_or_else(|| tr!("unknown"))
    };
    tr!(
        "This computer: {0}. Server: {1}. The one you don't choose is kept as a backup.",
        when(&conflict.local_updated_at),
        when(&conflict.server_updated_at)
    )
}

/// The default emulator's key is the one RomP used before a platform had a second emulator.
pub(super) fn version_key(game: &GameSaves) -> String {
    match &game.states_core {
        Some(core) => format!("core_version:{}:{core}", game.rom_id),
        None => format!("core_version:{}", game.rom_id),
    }
}

async fn sync_game(
    client: &Client,
    store: &Mutex<Store>,
    device_id: &str,
    game: &GameSaves,
    core_version: Option<&str>,
) -> Result<SramOutcome, Error> {
    let last = store
        .lock()
        .unwrap()
        .in_game_save_record(game.rom_id, game.record_variant());
    let sram = saves::sync_sram(client, device_id, game, last.as_ref()).await?;
    saves::remember_outcome(store, game, &sram);
    if core_version.is_some() {
        saves::sync_states(client, store, game, Some(device_id)).await?;
    }
    Ok(sram)
}

fn saves_for(
    detail: &GameDetail,
    core: &'static CoreInfo,
    base: PathBuf,
    variant: Option<String>,
) -> GameSaves {
    let dir = match &variant {
        Some(variant) => base.join(crate::saves::VARIANTS).join(variant),
        None => base,
    };
    if core.id == "melondsds" {
        if let Err(e) = crate::saves::adopt_desmume_saves(&dir) {
            tracing::warn!("moving {}'s DeSmuME save to melonDS: {e}", detail.title);
        }
    }
    let rom = detail.local_path.as_deref().map(std::path::Path::new);
    let (save_file, save_emulator) = crate::saves::in_game_save(core.id, &dir, rom);
    GameSaves {
        rom_id: detail.id,
        dir,
        title: detail.title.clone(),
        emulator: core.id.to_string(),
        save_file,
        save_emulator,
        variant,
        states_core: (!is_default_core(&detail.platform_slug, core.id))
            .then(|| core.id.to_string()),
        state_base: crate::saves::state_base(detail.local_path.as_deref(), &detail.title),
        channel_file_id: detail.channel_file_id,
        channel_file_name: None,
        platform_slug: detail.platform_slug.clone(),
    }
}

impl Controller {
    pub(super) fn sync_device(&self) -> Option<String> {
        let store = self.shared.store.lock().unwrap();
        let scopes = store.get("scopes")?;
        scopes
            .split(' ')
            .any(|s| s == "devices.write")
            .then(|| store.get("device_uuid"))
            .flatten()
    }

    pub(super) fn update_pairing_prompt(&self) {
        let signed_in = self.client.borrow().is_some();
        let prompt = if self.sync_device().is_none() {
            Some(tr!("Pair again to turn on save sync"))
        } else if !self.has_scope("collections.write") {
            Some(tr!("Pair again to use favorites and collections"))
        } else if !self.has_scope("roms.user.write") {
            Some(tr!("Pair again to share when you last played"))
        } else if !self.has_scope("roms.user.read") {
            Some(tr!("Pair again to see how long you've played"))
        } else if self.ra_account().is_some() && !self.has_scope("me.write") {
            Some(tr!(
                "Pair again to keep RetroAchievements progress current in RomM"
            ))
        } else {
            None
        };
        if let Some(ui) = self.ui() {
            ui.set_needs_pairing(signed_in && prompt.is_some());
            ui.set_pair_prompt(prompt.unwrap_or_default().into());
        }
    }

    pub(super) fn pair_again(&self) {
        let Some(server) = self.client.borrow().as_ref().map(|c| c.base().to_string()) else {
            return;
        };
        if let Some(ui) = self.ui() {
            ui.set_server_url(server.trim_end_matches('/').into());
        }
        self.connect();
    }

    pub(super) fn game_saves(&self, detail: &GameDetail) -> Option<GameSaves> {
        let core =
            crate::console_settings::chosen_core(&self.console_choices(), &detail.platform_slug)?;
        Some(self.game_saves_for(detail, core))
    }

    /// A game's saves as `core` keeps them, whichever emulator is chosen now.
    pub(super) fn game_saves_for(&self, detail: &GameDetail, core: &'static CoreInfo) -> GameSaves {
        let variant = self
            .shared
            .store
            .lock()
            .unwrap()
            .chosen_file(detail.id)
            .map(|file| crate::saves::variant_of(&file));
        let base = paths::game_save_dir(&paths::data_dir(), &self.server(), detail.id);
        saves_for(detail, core, base, variant)
    }

    pub(super) fn clear_conflict(&self) {
        if self.pending_launch.borrow_mut().take().is_some() {
            self.preparing.set(false);
            self.show_update();
        }
        if let Some(ui) = self.ui() {
            ui.set_save_conflict(false);
        }
    }

    pub(super) fn show_conflict(&self, pending: PendingLaunch) {
        if let Some(ui) = self.ui() {
            ui.set_conflict_text(conflict_text(&pending.conflict).into());
            ui.set_save_conflict(true);
            ui.set_game_status("".into());
        }
        *self.pending_launch.borrow_mut() = Some(pending);
    }

    pub(super) fn keep_save(&self, keep: Keep) {
        let Some(pending) = self.pending_launch.borrow_mut().take() else {
            return;
        };
        let game = self.game_saves_for(&pending.detail, pending.core);
        let (Some(client), Some(device)) = (self.client.borrow().clone(), self.sync_device())
        else {
            self.preparing.set(false);
            self.show_update();
            if let Some(ui) = self.ui() {
                ui.set_save_conflict(false);
            }
            return;
        };
        if let Some(ui) = self.ui() {
            ui.set_save_conflict(false);
            ui.set_game_status(tr!("Syncing your save…").into());
        }
        let conflict = pending.conflict.clone();
        let store = self.shared.store.clone();
        self.shared.rt.spawn(async move {
            let result = saves::resolve_sram(&client, &device, &game, &conflict, keep).await;
            if let Ok(outcome) = &result {
                saves::remember_outcome(&store, &game, outcome);
            }
            on_ui(move |c| {
                if let Err(e) = result {
                    tracing::warn!("resolving save conflict: {e}");
                }
                c.start_game(pending.detail, pending.rom, pending.core, pending.core_path);
            });
        });
    }

    pub(super) fn after_play(
        &self,
        detail: GameDetail,
        core: Option<&'static CoreInfo>,
        identity: Option<CoreIdentity>,
    ) {
        let Some(game) = core.map(|core| self.game_saves_for(&detail, core)) else {
            return;
        };
        if let Some((_, version)) = &identity {
            self.shared
                .store
                .lock()
                .unwrap()
                .set(&version_key(&game), version);
        }
        let Some(device) = self.sync_device() else {
            self.shared.store.lock().unwrap().add_pending(detail.id);
            return self.game_status(
                detail.id,
                tr!(
                    "Save sync is off. Choose \"{}\" in the library.",
                    tr!("Pair again to turn on save sync")
                ),
            );
        };
        let client = self.client.borrow().clone();
        let Some(client) = client.filter(|_| !self.offline.get()) else {
            self.shared.store.lock().unwrap().add_pending(detail.id);
            return self.game_status(
                detail.id,
                tr!("Saves will sync when the server is reachable."),
            );
        };
        let store = self.shared.store.clone();
        let version = identity.map(|(_, v)| v);
        let id = detail.id;
        store.lock().unwrap().add_pending(id);
        self.syncing_game.set(Some(id));
        let token = self.syncs.borrow_mut().begin(id, detail.title.clone());
        self.shared.rt.spawn(async move {
            let result = sync_game(&client, &store, &device, &game, version.as_deref()).await;
            on_ui(move |c| {
                c.after_play_synced(id, result);
                c.sync_ended(token);
            });
        });
    }

    pub(super) fn sync_ended(&self, token: u64) {
        self.syncs.borrow_mut().end(token);
        if !self.quitting.get() {
            return;
        }
        if self.syncs.borrow().is_empty() {
            let _ = slint::quit_event_loop();
        } else if let Some(ui) = self.ui() {
            ui.set_quit_waiting_games(syncing_label(&self.syncs.borrow().titles()).into());
        }
    }

    /// Whether RomP may quit now; otherwise it waits for the saves syncing, saying so.
    pub(super) fn may_quit(&self) -> bool {
        let titles = self.syncs.borrow().titles();
        if titles.is_empty() {
            return true;
        }
        self.quitting.set(true);
        if let Some(ui) = self.ui() {
            ui.set_quit_waiting_games(syncing_label(&titles).into());
            ui.set_quit_waiting(true);
        }
        false
    }

    fn after_play_synced(&self, id: i64, result: Result<SramOutcome, Error>) {
        self.syncing_game.set(None);
        if !stays_queued(&result) {
            self.shared.store.lock().unwrap().remove_pending(id);
        }
        let status = match result {
            Ok(SramOutcome::Conflict(_)) => {
                tr!("The save here and the one on RomM differ. You'll be asked which to keep next time you play.")
            }
            Ok(_) => tr!("In-game save and save states synced."),
            Err(e) if retry_later(&e) => {
                tracing::info!("syncing saves for {id} again later: {e}");
                tr!("Saves will sync when the server is reachable.")
            }
            Err(e) => {
                tracing::warn!("syncing saves for {id}: {e}");
                tr!("Couldn't sync saves: {e}.", e)
            }
        };
        self.game_status(id, status);
        if let Some(detail) = self.current_game().filter(|d| d.id == id) {
            self.show_save_slots(&detail);
        }
        self.retry_without_vulkan();
    }

    pub(super) fn sync_pending(&self) {
        let busy = self.running.borrow().is_some()
            || self.preparing.get()
            || self.syncing_game.get().is_some()
            || !self.syncs.borrow().is_empty();
        let (Some(client), Some(device)) = (self.client.borrow().clone(), self.sync_device())
        else {
            return;
        };
        if busy {
            return;
        }
        let details: Vec<GameDetail> = {
            let store = self.shared.store.lock().unwrap();
            store
                .pending()
                .into_iter()
                .filter_map(|id| store.game(id))
                .collect()
        };
        let jobs: Vec<(GameSaves, Option<String>, u64)> = details
            .iter()
            .filter_map(|detail| self.game_saves(detail))
            .map(|game| {
                let version = self.shared.store.lock().unwrap().get(&version_key(&game));
                let token = self
                    .syncs
                    .borrow_mut()
                    .begin(game.rom_id, game.title.clone());
                (game, version, token)
            })
            .collect();
        if jobs.is_empty() {
            return;
        }
        let store: Arc<Mutex<Store>> = self.shared.store.clone();
        self.shared.rt.spawn(async move {
            let mut jobs = jobs.into_iter();
            for (game, version, token) in jobs.by_ref() {
                let result = sync_game(&client, &store, &device, &game, version.as_deref()).await;
                let id = game.rom_id;
                if let Err(e) = &result {
                    tracing::warn!("pending save sync for {id}: {e}");
                }
                if !stays_queued(&result) {
                    store.lock().unwrap().remove_pending(id);
                }
                let go_on = keeps_retrying(&result);
                let failed = result
                    .as_ref()
                    .err()
                    .filter(|e| !retry_later(e))
                    .map(ToString::to_string);
                on_ui(move |c| {
                    if let Some(e) = failed {
                        c.game_status(id, tr!("Couldn't sync saves: {e}.", e));
                    }
                    c.sync_ended(token);
                });
                if !go_on {
                    break;
                }
            }
            let left: Vec<u64> = jobs.map(|(_, _, token)| token).collect();
            on_ui(move |c| left.into_iter().for_each(|token| c.sync_ended(token)));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_quit_dialog_names_the_game_or_counts_them() {
        assert_eq!(syncing_label(&["Super Metroid".into()]), "Super Metroid");
        assert_eq!(
            syncing_label(&["A".into(), "B".into(), "C".into()]),
            "3 games"
        );
    }

    #[test]
    fn offline_plays_without_asking() {
        assert!(!asks_before_playing(&Error::Unreachable));
        for e in [
            Error::Status(500),
            Error::Status(403),
            Error::Decode("x".into()),
            Error::Unauthorized,
        ] {
            assert!(asks_before_playing(&e), "{e:?}");
        }
    }

    #[test]
    fn queued_retries_stop_once_romm_is_out_of_reach() {
        assert!(keeps_retrying(&Ok(SramOutcome::Uploaded)));
        assert!(keeps_retrying(&Err(Error::Status(500))));
        assert!(keeps_retrying(&Err(Error::Decode("x".into()))));
        assert!(!keeps_retrying(&Err(Error::Unreachable)));
    }

    #[test]
    fn a_retry_waits_while_anything_syncs() {
        let mut syncs = Syncs::default();
        assert!(syncs.is_empty());
        let a = syncs.begin(1, "Super Metroid".into());
        let b = syncs.begin(2, "Doom".into());
        assert_eq!(syncs.titles(), ["Super Metroid", "Doom"]);
        assert!(syncs.syncing(1) && syncs.syncing(2) && !syncs.syncing(3));
        syncs.end(a);
        assert!(!syncs.is_empty());
        assert!(!syncs.syncing(1));
        syncs.end(b);
        syncs.end(b);
        assert!(syncs.is_empty());
    }

    #[test]
    fn only_failures_a_retry_can_fix_stay_queued() {
        for e in [
            Error::Unreachable,
            Error::Status(500),
            Error::Status(503),
            Error::Status(408),
            Error::Status(429),
            Error::Cancelled,
            Error::Unauthorized,
        ] {
            assert!(retry_later(&e), "{e:?}");
        }
        for e in [
            Error::Status(400),
            Error::Status(404),
            Error::Status(413),
            Error::Decode("bad zip".into()),
            Error::Conflict,
        ] {
            assert!(!retry_later(&e), "{e:?}");
        }
        let conflict = SramConflict {
            save_id: None,
            server_updated_at: None,
            local_updated_at: None,
        };
        assert!(!stays_queued(&Ok(SramOutcome::Uploaded)));
        assert!(!stays_queued(&Ok(SramOutcome::Conflict(conflict))));
        assert!(stays_queued(&Err(Error::Status(502))));
        assert!(!stays_queued(&Err(Error::Status(403))));
    }

    #[test]
    fn conflict_text_names_both_times() {
        let text = conflict_text(&SramConflict {
            save_id: Some(1),
            server_updated_at: Some("2026-09-26T10:00:00+00:00".into()),
            local_updated_at: None,
        });
        assert!(text.contains("Server: 2026-09-26 10:00:00 UTC"));
        assert!(text.contains("This computer: unknown"));
        let text = conflict_text(&SramConflict {
            save_id: Some(1),
            server_updated_at: Some("2026-09-26T12:00:00.5+02:00".into()),
            local_updated_at: None,
        });
        assert!(text.contains("Server: 2026-09-26 10:00:00 UTC"));
    }

    fn psx_game(states_core: Option<&str>) -> GameSaves {
        GameSaves {
            rom_id: 7,
            dir: "games/7".into(),
            title: "Crash".into(),
            emulator: states_core.unwrap_or("mednafen_psx_hw").into(),
            save_file: saves::SRAM_FILE.into(),
            save_emulator: states_core.unwrap_or("mednafen_psx_hw").into(),
            variant: None,
            states_core: states_core.map(Into::into),
            state_base: "Zelda".into(),
            channel_file_id: None,
            channel_file_name: None,
            platform_slug: "psx".into(),
        }
    }

    #[test]
    fn each_emulator_remembers_its_own_version() {
        assert_eq!(version_key(&psx_game(None)), "core_version:7");
        assert_eq!(
            version_key(&psx_game(Some("swanstation"))),
            "core_version:7:swanstation"
        );
    }

    fn psx_detail() -> GameDetail {
        GameDetail {
            id: 7,
            title: "Crash".into(),
            platform_id: 1,
            platform_slug: "psx".into(),
            platform: "PlayStation".into(),
            platform_category: None,
            summary: None,
            size_bytes: 0,
            cover_small: None,
            cover_large: None,
            local_path: None,
            meta: Default::default(),
            screenshots: Vec::new(),
            version_file: None,
            channel_file_id: None,
        }
    }

    #[test]
    fn saves_follow_the_emulator_given() {
        let base = std::path::Path::new("games/7");
        let core = |id| {
            crate::cores::choices_for_platform("psx")
                .find(|c| c.id == id)
                .unwrap()
        };
        let beetle = saves_for(&psx_detail(), core("mednafen_psx_hw"), base.into(), None);
        assert_eq!(beetle.emulator, "mednafen_psx_hw");
        assert_eq!(beetle.states_dir(), base);
        assert_eq!(version_key(&beetle), "core_version:7");
        let swan = saves_for(&psx_detail(), core("swanstation"), base.into(), None);
        assert_eq!(swan.emulator, "swanstation");
        assert_eq!(swan.states_dir(), base.join("swanstation"));
        assert_eq!(version_key(&swan), "core_version:7:swanstation");
        let disc = saves_for(
            &psx_detail(),
            core("swanstation"),
            base.into(),
            Some("Disc 2".into()),
        );
        assert_eq!(
            disc.states_dir(),
            base.join(saves::VARIANTS)
                .join("Disc 2")
                .join("swanstation")
        );
    }
}
