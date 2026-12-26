//! `romm://play/<game id>` links, such as those from RomM's "Play on this device" button.
use super::{Controller, SCREEN_GAME, SCREEN_LIBRARY, SCREEN_SETTINGS};
use slint::winit_030::{winit::window::UserAttentionType, WinitWindowAccessor};
use slint::ComponentHandle;
use tr::tr;

#[derive(Clone, Copy)]
pub(super) struct LinkedGame {
    id: i64,
    // A sync already running when the link arrived may predate the game.
    generation: u64,
}

pub(super) enum Refresh {
    Pending,
    Finished(u64),
    Failed,
}

#[derive(Debug, PartialEq)]
enum Action {
    Wait,
    AlreadyOpen,
    Open,
    Sync,
    Missing,
    Failed,
}

impl LinkedGame {
    // None means we can't check the library until the player signs in.
    fn action(
        self,
        cached: Option<bool>,
        visible: Option<i64>,
        preparing: bool,
        refresh: Refresh,
    ) -> Action {
        match cached {
            None => Action::Wait,
            Some(_) if visible == Some(self.id) => Action::AlreadyOpen,
            Some(true) if preparing => Action::Wait,
            Some(true) => Action::Open,
            Some(false) => match refresh {
                Refresh::Failed => Action::Failed,
                Refresh::Finished(generation) if generation > self.generation => Action::Missing,
                _ => Action::Sync,
            },
        }
    }
}

#[cfg(any(windows, test))]
pub(super) fn configure_link_app(
    ui: &crate::AppWindow,
    store: std::sync::Arc<std::sync::Mutex<crate::store::Store>>,
    registration: std::io::Result<bool>,
    choose: impl Fn() -> std::io::Result<()> + 'static,
) {
    const ASKED: &str = "asked_link_app";
    ui.set_can_choose_link_app(true);
    match registration {
        Ok(true) => ui.set_offer_link_app(store.lock().unwrap().get(ASKED).is_none()),
        Ok(false) => {}
        Err(e) => tracing::warn!("registering romm:// links: {e}"),
    }
    let weak = ui.as_weak();
    ui.on_link_app_choice(move |switch| {
        let Some(ui) = weak.upgrade() else { return };
        ui.set_offer_link_app(false);
        if switch {
            if let Err(e) = choose() {
                tracing::warn!("opening Default Apps: {e}");
                ui.set_link_notice(
                    tr!("Couldn't open Windows Default Apps. Try again in General settings.")
                        .into(),
                );
                return;
            }
        }
        store.lock().unwrap().set(ASKED, "yes");
    });
}

impl Controller {
    pub(super) fn reopen(&self, game: Option<i64>) {
        let Some(ui) = self.ui() else { return };
        resume_window(&ui, &self.quitting, self.running.borrow().is_some());
        let Some(id) = game else { return };
        ui.set_link_notice("".into());
        self.linked_game.set(Some(LinkedGame {
            id,
            generation: self.sync_generation.get(),
        }));
        self.show_linked_game(Refresh::Pending);
    }

    /// Keep the latest request through pairing, library sync and save prompts.
    pub(super) fn show_linked_game(&self, refresh: Refresh) {
        let Some(link) = self.linked_game.get() else {
            return;
        };
        let Some(ui) = self.ui() else { return };
        // A device signed out by the server keeps its client while pairing again.
        let signed_in = self.client.borrow().is_some()
            && matches!(
                ui.get_screen(),
                SCREEN_LIBRARY | SCREEN_GAME | SCREEN_SETTINGS
            );
        let cached = signed_in.then(|| self.shared.store.lock().unwrap().game(link.id).is_some());
        let action = link.action(
            cached,
            self.visible_game_id(),
            self.preparing.get(),
            refresh,
        );
        match action {
            Action::Wait => return,
            // sync() joins a refresh already in progress.
            Action::Sync => return self.sync(),
            _ => self.linked_game.set(None),
        }

        ui.set_about_open(false);
        ui.set_whats_new_open(false);
        ui.set_notifications_open(false);
        match action {
            Action::Open => {
                self.close_dialog();
                self.close_settings();
                self.open_game(link.id);
            }
            Action::Missing => {
                tracing::warn!(
                    id = link.id,
                    "a link names a game that isn't in the library"
                );
                ui.set_link_notice(tr!("Couldn't find this game in your library. Check that RomP is connected to the right RomM server.").into());
            }
            Action::Failed => {
                ui.set_link_notice(tr!("Couldn't refresh your library to open this game. Check your connection to RomM and try again.").into());
            }
            _ => {}
        }
    }

    /// Answers a later launch of RomP: brings the window forward, and opens the link if it has one.
    pub(super) fn take_visit(&self, visit: crate::instance::Visit) {
        // A restart is committed. Leave the visit for the updated RomP.
        if self.restart_into.borrow().is_some() {
            return;
        }
        self.reopen(visit.game);
        if let Some(ui) = self.ui() {
            ui.window().with_winit_window(|w| {
                w.focus_window();
                // Wayland has no way for an app to come forward by itself, only to ask.
                w.request_user_attention(Some(UserAttentionType::Informational));
            });
        }
        visit.taken();
    }
}

// Reopening RomP while it waits for saves cancels only the quit, even
// when the sync takes longer than the other launch's handoff timeout.
fn resume_window(ui: &crate::AppWindow, quitting: &std::cell::Cell<bool>, running: bool) {
    if quitting.replace(false) {
        ui.set_quit_waiting(false);
    }
    // The library window can be closed while a game keeps RomP running.
    if running {
        let _ = ui.show();
    }
    if ui.window().is_minimized() {
        ui.window().set_minimized(false);
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, LinkedGame, Refresh};

    const LINK: LinkedGame = LinkedGame {
        id: 42,
        generation: 3,
    };

    #[test]
    fn a_link_waits_for_sign_in_and_uses_the_first_refresh() {
        assert_eq!(
            LINK.action(None, None, false, Refresh::Pending),
            Action::Wait
        );
        assert_eq!(
            LINK.action(Some(false), None, false, Refresh::Pending),
            Action::Sync
        );
        assert_eq!(
            LINK.action(Some(true), None, false, Refresh::Finished(4)),
            Action::Open
        );
        assert_eq!(
            LINK.action(Some(false), None, false, Refresh::Finished(4)),
            Action::Missing
        );
    }

    #[test]
    fn only_a_refresh_that_predates_the_link_needs_another_try() {
        assert_eq!(
            LINK.action(Some(false), None, false, Refresh::Finished(3)),
            Action::Sync
        );
        assert_eq!(
            LINK.action(Some(false), None, false, Refresh::Failed),
            Action::Failed
        );
        assert_eq!(
            LINK.action(Some(true), None, false, Refresh::Failed),
            Action::Open
        );
    }

    #[test]
    fn another_game_waits_for_preparation_even_if_the_sync_just_found_it() {
        assert_eq!(
            LINK.action(Some(true), Some(7), true, Refresh::Pending),
            Action::Wait
        );
        assert_eq!(
            LINK.action(Some(true), Some(7), true, Refresh::Finished(4)),
            Action::Wait
        );
        assert_eq!(
            LINK.action(Some(true), Some(7), false, Refresh::Pending),
            Action::Open
        );
    }

    #[test]
    fn the_visible_page_keeps_its_state_and_save_prompt() {
        assert_eq!(
            LINK.action(Some(true), Some(42), true, Refresh::Pending),
            Action::AlreadyOpen
        );
        assert_eq!(
            LINK.action(Some(true), Some(42), false, Refresh::Pending),
            Action::AlreadyOpen
        );
    }

    #[test]
    fn reopening_during_a_slow_save_sync_cancels_the_pending_quit() {
        crate::test_display();
        let ui = crate::AppWindow::new().unwrap();
        let quitting = std::cell::Cell::new(true);
        ui.set_quit_waiting(true);
        super::resume_window(&ui, &quitting, false);
        assert!(!quitting.get());
        assert!(!ui.get_quit_waiting());
    }

    #[test]
    fn windows_asks_once_and_only_opens_settings_on_request() {
        use std::{
            cell::Cell,
            rc::Rc,
            sync::{Arc, Mutex},
        };

        crate::test_display();
        let store = Arc::new(Mutex::new(crate::store::Store::open_in_memory().unwrap()));
        let opens = Rc::new(Cell::new(0));
        let launch = |other_app| {
            let ui = crate::AppWindow::new().unwrap();
            let opens = opens.clone();
            super::configure_link_app(&ui, store.clone(), Ok(other_app), move || {
                opens.set(opens.get() + 1);
                Ok(())
            });
            ui.set_screen(super::SCREEN_LIBRARY);
            ui
        };

        assert!(!launch(false).get_asking_link_app());
        let ui = launch(true);
        assert!(ui.get_asking_link_app());
        ui.invoke_link_app_choice(false);
        assert!(!ui.get_asking_link_app());
        assert_eq!(opens.get(), 0);

        let next = launch(true);
        assert!(!next.get_asking_link_app());
        next.invoke_link_app_choice(true);
        assert_eq!(opens.get(), 1);
    }
}
