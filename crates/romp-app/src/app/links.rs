//! `romm://play/<game id>` links, such as those from RomM's "Play on this device" button.
use super::{Controller, SCREEN_GAME, SCREEN_LIBRARY, SCREEN_SETTINGS};
use slint::winit_030::{winit::window::UserAttentionType, WinitWindowAccessor};
use slint::ComponentHandle;

/// The game a link asked for, kept until RomP can show it.
#[derive(Clone, Copy)]
pub(super) struct LinkedGame {
    id: i64,
    /// Whether to sync once more, as the sync under way may have started before the game was added.
    sync_again: bool,
}

impl Controller {
    /// Shows the page of the game a link names, leaving Play to the player.
    pub(super) fn open_linked_game(&self, id: i64) {
        self.resume_window();
        self.linked_game.set(Some(LinkedGame {
            id,
            sync_again: false,
        }));
        self.show_linked_game();
    }

    /// Shows the linked game once RomP is signed in and has it in the library.
    pub(super) fn show_linked_game(&self) {
        if !self.shows_library() {
            return;
        }
        let Some(LinkedGame { id, .. }) = self.linked_game.get() else {
            return;
        };
        if self.shared.store.lock().unwrap().game(id).is_some() {
            self.linked_game.set(None);
            self.open_linked_page(id);
        } else {
            // The game may be newer than the last sync. `settle_linked_game` runs after this one.
            let sync_again = self.ui().is_some_and(|ui| ui.get_syncing());
            self.linked_game.set(Some(LinkedGame { id, sync_again }));
            self.sync();
        }
    }

    /// After a sync, shows the linked game, or gives up on it if the library still doesn't have it.
    pub(super) fn settle_linked_game(&self) {
        if !self.shows_library() {
            return;
        }
        let Some(LinkedGame { id, sync_again }) = self.linked_game.take() else {
            return;
        };
        if self.shared.store.lock().unwrap().game(id).is_some() {
            self.open_linked_page(id);
        } else if sync_again {
            self.linked_game.set(Some(LinkedGame {
                id,
                sync_again: false,
            }));
            self.sync();
        } else {
            tracing::warn!(id, "a link names a game that isn't in the library");
        }
    }

    /// Whether RomP is past signing in. A device the server signed out keeps its client while
    /// it asks to pair again, so having one isn't enough.
    fn shows_library(&self) -> bool {
        self.client.borrow().is_some()
            && self.ui().is_some_and(|ui| {
                matches!(
                    ui.get_screen(),
                    SCREEN_LIBRARY | SCREEN_GAME | SCREEN_SETTINGS
                )
            })
    }

    /// Opens the page from wherever the player is. An open dialog can act on the current game,
    /// so it can't stay open over another one.
    fn open_linked_page(&self, id: i64) {
        self.close_dialog();
        self.close_settings();
        self.open_game(id);
        self.show_window();
    }

    /// Answers a later launch of RomP: brings the window forward, and opens the link if it has one.
    pub(super) fn take_visit(&self, visit: crate::instance::Visit) {
        // A restart is committed. Leave the visit for the updated RomP.
        if self.restart_into.borrow().is_some() {
            return;
        }
        if let Some(id) = visit.game {
            self.open_linked_game(id);
        } else {
            self.resume_window();
        }
        if let Some(ui) = self.ui() {
            ui.window().with_winit_window(|w| {
                w.focus_window();
                // Wayland has no way for an app to come forward by itself, only to ask.
                w.request_user_attention(Some(UserAttentionType::Informational));
            });
        }
        visit.taken();
    }

    // Reopening RomP while it waits for saves cancels only the quit, even
    // when the sync takes longer than the other launch's handoff timeout.
    fn resume_window(&self) {
        if self.quitting.replace(false) {
            if let Some(ui) = self.ui() {
                ui.set_quit_waiting(false);
            }
        }
        self.show_window();
    }

    fn show_window(&self) {
        let Some(ui) = self.ui() else { return };
        // The library window can be closed while a game keeps RomP running.
        if self.running.borrow().is_some() {
            let _ = ui.show();
        }
        if ui.window().is_minimized() {
            ui.window().set_minimized(false);
        }
    }
}
