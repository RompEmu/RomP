use super::save_sync::{delete_sync, DeleteSync};
use super::{on_ui, Controller};
use crate::romm::client::Error;
use crate::saves::{self, InGameSaveStatus, ServerSaves};
use crate::slots;
use crate::store::GameDetail;
use crate::SlotCard;
use slint::{ModelRc, VecModel};
use tr::tr;

const SAVES_RETRY: std::time::Duration = std::time::Duration::from_secs(3);

impl Controller {
    /// The game page's saves: the in-game save, where you left off, then every filled slot.
    pub(super) fn show_save_slots(&self, detail: &GameDetail) {
        self.render_save_slots(detail, &ServerSaves::default());
        self.show_history(detail);
        // The server is asked only when there's no save here, or no record of syncing it.
        let game = self.game_saves(detail);
        if game
            .as_ref()
            .is_some_and(|g| g.playthrough.is_some() || g.patched)
        {
            return;
        }
        let local = game.as_ref().and_then(saves::local_md5);
        let recorded = game.as_ref().is_some_and(|game| {
            self.shared
                .store
                .lock()
                .unwrap()
                .in_game_save_record(game.rom_id, game.record_variant())
                .is_some()
        });
        if (local.is_some() && recorded) || self.offline.get() {
            return;
        }
        let (Some(client), Some(device), Some(game)) =
            (self.client.borrow().clone(), self.sync_device(), game)
        else {
            return;
        };
        let store = self.shared.store.clone();
        let detail = detail.clone();
        self.shared.rt.spawn(async move {
            // RomM sometimes fails a request while RomP starts up and asks for much at once.
            let list = || client.list_saves(game.rom_id, game.sram_slot(), &device);
            let listed = match list().await {
                Err(_) => {
                    tokio::time::sleep(SAVES_RETRY).await;
                    list().await
                }
                ok => ok,
            };
            let server = match listed {
                Ok(server) => server,
                Err(e) => {
                    tracing::warn!("listing {}'s saves on RomM: {e}", detail.title);
                    return;
                }
            };
            let summary = saves::server_saves(&server, &detail.platform_slug, &game.save_emulator);
            tracing::info!(
                rom_id = game.rom_id,
                listed = server.len(),
                ?summary,
                "in-game saves on RomM"
            );
            let ours = saves::for_emulator(server, &game.save_emulator);
            if let Some(record) = local.and_then(|md5| saves::matching_server_save(&md5, &ours)) {
                store.lock().unwrap().set_in_game_save_record(
                    game.rom_id,
                    game.record_variant(),
                    &record.md5,
                    record.synced_at,
                );
            }
            on_ui(move |c| {
                if c.current_game_id() == Some(detail.id)
                    && c.game_saves(&detail)
                        .is_some_and(|shown| shown.variant == game.variant)
                {
                    c.render_save_slots(&detail, &summary);
                }
            });
        });
    }

    fn render_save_slots(&self, detail: &GameDetail, server: &ServerSaves) {
        let Some(ui) = self.ui() else { return };
        let game = self.game_saves(detail);
        let chosen = self.console_choices();
        let core = crate::console_settings::chosen_core(&chosen, &detail.platform_slug);
        let states_dir = game.as_ref().map_or_else(
            || crate::paths::game_save_dir(&crate::paths::data_dir(), &self.server(), detail.id),
            saves::GameSaves::states_dir,
        );
        let now = std::time::SystemTime::now();
        let paired = self.sync_device().is_some();
        let (record, pending) = {
            let store = self.shared.store.lock().unwrap();
            (
                game.as_ref()
                    .and_then(|game| store.in_game_save_record(game.rom_id, game.record_variant())),
                store.pending().contains(&detail.id),
            )
        };
        let in_game = game.and_then(|game| {
            saves::in_game_save_status(
                saves::local_md5(&game).as_deref(),
                record.as_ref(),
                paired,
                pending,
                server,
            )
        });
        *self.other_save.borrow_mut() = match &in_game {
            Some(InGameSaveStatus::FromOtherEmulator(other)) => Some((detail.id, other.clone())),
            _ => None,
        };
        // An emulator whose states don't bring a game back gets no state slots, only its save.
        let states = core.is_none_or(|core| crate::cores::saves_states(core.id));
        let state_slots = if states {
            slots::read(&states_dir, slots::AUTO..=crate::input::SLOTS)
        } else {
            Vec::new()
        };
        let cards: Vec<SlotCard> = in_game
            .map(|status| slots::in_game_card(&status, now))
            .into_iter()
            .chain(
                state_slots
                    .iter()
                    .filter(|info| !info.is_empty())
                    .map(|info| slots::card(info, now, None)),
            )
            .collect();
        ui.set_game_save_slots(ModelRc::new(VecModel::from(cards)));
        ui.set_game_slots_hardcore(self.ra_account().is_some() && self.ra_hardcore());
        ui.set_game_resumable(self.resumable(detail));
        self.show_big_picture_game();
    }

    /// Copies another emulator's save from RomM as this game's, which then syncs as RomP's.
    pub(super) fn use_other_save(&self) {
        let Some(detail) = self.current_game() else {
            return;
        };
        let offered = self.other_save.borrow().clone();
        let Some((_, other)) = offered.filter(|(id, _)| *id == detail.id) else {
            return;
        };
        let (Some(client), Some(device), Some(game)) = (
            self.client.borrow().clone(),
            self.sync_device(),
            self.game_saves(&detail),
        ) else {
            return;
        };
        let emulator = other.emulator.clone();
        self.game_status(detail.id, tr!("Copying the save from {}…", emulator));
        let store = self.shared.store.clone();
        self.shared.rt.spawn(async move {
            let result = async {
                let Some(bytes) = saves::other_save_bytes(
                    &client,
                    &device,
                    &detail.platform_slug,
                    &game.save_emulator,
                    other.id,
                )
                .await?
                else {
                    return Ok(false);
                };
                saves::install_download(&game, &bytes)?;
                let outcome = saves::sync_sram(&client, &device, &game, None).await?;
                saves::remember_outcome(&store, &game, &outcome);
                Ok::<_, Error>(true)
            }
            .await;
            on_ui(move |c| {
                let status = match result {
                    Ok(true) => tr!("Using the save from {}. It becomes RomP's own the first time the game saves.", emulator),
                    Ok(false) => tr!(
                        "The save from {} isn't one this emulator can read.",
                        emulator
                    ),
                    Err(e) => {
                        tracing::warn!("using {emulator}'s save for {}: {e}", detail.title);
                        tr!("Couldn't use the save: {e}.", e)
                    }
                };
                c.game_status(detail.id, status);
                if c.current_game_id() == Some(detail.id) {
                    c.show_save_slots(&detail);
                }
            });
        });
    }

    pub(super) fn delete_slot(&self, slot: i32) {
        if let Ok(slot) = u8::try_from(slot) {
            self.open_dialog(super::collections::DialogAction::DeleteState(slot));
        }
    }

    pub(super) fn delete_state(&self, slot: u8) {
        let Some(detail) = self.current_game() else {
            return;
        };
        // Where you left off is saved again when the game closes, which would bring it back.
        if self.running.borrow().is_some() || self.preparing.get() {
            return self.game_status(detail.id, tr!("Close the running game first."));
        }
        let Some(game) = self.game_saves(&detail) else {
            return;
        };
        let store = self.shared.store.clone();
        if let Err(e) = saves::delete_state(&store, &game, &slots::stem(slot)) {
            return self.game_status(detail.id, tr!("Couldn't delete the save state: {}.", e));
        }
        self.refresh_game_page(false);
        self.show_save_slots(&detail);
        let version = store
            .lock()
            .unwrap()
            .get(&super::save_sync::version_key(&game));
        let known = self.channels.get();
        let Some(client) = self.client.borrow().clone() else {
            return;
        };
        if self.offline.get() {
            // On RomM 5.5 the game's next sync sends the deletion with everything else.
            if known == Some(true) {
                store.lock().unwrap().add_pending(detail.id);
            }
            return;
        }
        let device = self.sync_device();
        let syncing = self.syncs.borrow().syncing(detail.id);
        let token = match delete_sync(known, device.is_some(), syncing) {
            DeleteSync::Free => None,
            DeleteSync::Guarded => Some(
                self.syncs
                    .borrow_mut()
                    .begin(detail.id, detail.title.clone()),
            ),
            DeleteSync::Queued => {
                store.lock().unwrap().add_pending(detail.id);
                return;
            }
        };
        self.shared.rt.spawn(async move {
            let (channels, result) = super::save_sync::sync_after_delete(
                &client,
                &store,
                device.as_deref(),
                &game,
                known,
                version.as_deref(),
            )
            .await;
            if let Err(e) = result {
                tracing::warn!("deleting {}'s save state on RomM: {e}", game.title);
            }
            let base = client.base().clone();
            let rom_id = game.rom_id;
            on_ui(move |c| {
                c.heard_channels(&base, channels);
                if let Some(detail) = c.current_game().filter(|d| d.id == rom_id) {
                    c.show_history(&detail);
                }
                if let Some(token) = token {
                    c.sync_ended(token);
                }
            });
        });
    }

    pub(super) fn play_slot(&self, slot: i32) {
        let Ok(slot) = u8::try_from(slot) else {
            return;
        };
        self.play_game_from(Some(slot));
    }
}
