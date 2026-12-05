use super::{on_ui, Controller};
use crate::self_update;
use crate::updates::{self, Platform, State, STATE_KEY};

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

impl Controller {
    fn update_state(&self) -> State {
        State::from_json(self.shared.store.lock().unwrap().get(STATE_KEY).as_deref())
    }

    fn save_update_state(&self, state: &State) {
        self.shared
            .store
            .lock()
            .unwrap()
            .set(STATE_KEY, &state.to_json());
    }

    /// Asks GitHub for the newest release, at most once a day, and tells about it.
    pub(super) fn check_for_updates(&self) {
        self.show_update();
        let state = self.update_state();
        if !self.prefs.get().check_updates || !state.due(now()) {
            return;
        }
        let http = self.shared.http.clone();
        let store = self.shared.store.clone();
        self.shared.rt.spawn(async move {
            match updates::latest(&http, updates::RELEASES, Platform::current()).await {
                Ok(latest) => {
                    tracing::info!(version = latest.version, "newest RomP release");
                    let state = State {
                        checked_at: now(),
                        latest: Some(latest),
                        ..state
                    };
                    store.lock().unwrap().set(STATE_KEY, &state.to_json());
                    on_ui(|c| c.show_update());
                }
                Err(e) => tracing::warn!("checking for a newer RomP: {e}"),
            }
        });
    }

    pub(super) fn show_update(&self) {
        let Some(ui) = self.ui() else { return };
        let state = self.update_state();
        let current = updates::current_version();
        let on = self.prefs.get().check_updates;
        let available = state.available(&current).filter(|_| on);
        ui.set_update_version(
            available
                .map(|r| r.version.clone())
                .unwrap_or_default()
                .into(),
        );
        ui.set_update_homebrew(updates::homebrew());
        ui.set_update_in_place(
            self.update_install.is_some() && available.is_some_and(updates::Release::installable),
        );
        ui.set_update_playing(self.playing.borrow().is_some() || self.preparing.get());
        ui.set_update_working(self.update_working.get());
        let failed = self.update_failed.borrow().clone();
        ui.set_update_failed(failed.is_some());
        ui.set_update_status(failed.unwrap_or_default().into());
        let offered = state.offer(&current).is_some() && on;
        let busy = self.update_working.get() || self.update_failed.borrow().is_some();
        ui.set_update_shown(busy || (offered && !self.update_dismissed.get()));
    }

    /// Downloads the newer RomP, puts it in place and restarts into it, after the person
    /// chose Update.
    pub(super) fn install_update(&self) {
        let (Some(install), Some(release)) = (
            self.update_install.clone(),
            self.update_state()
                .available(&updates::current_version())
                .filter(|r| r.installable())
                .cloned(),
        ) else {
            return;
        };
        if self.update_working.get() || self.playing.borrow().is_some() || self.preparing.get() {
            return;
        }
        self.update_working.set(true);
        self.update_failed.replace(None);
        if let Some(ui) = self.ui() {
            ui.set_update_progress(0.0);
        }
        self.show_update();
        let http = self.shared.http.clone();
        self.shared.rt.spawn(async move {
            let shown = std::sync::atomic::AtomicU32::new(0);
            let progress = move |done: f32| {
                let percent = (done * 100.0).floor() as u32;
                if shown.swap(percent, std::sync::atomic::Ordering::Relaxed) != percent {
                    on_ui(move |c| {
                        if let Some(ui) = c.ui() {
                            ui.set_update_progress(percent as f32 / 100.0);
                        }
                    });
                }
            };
            let result = async {
                let staging = self_update::staging(&install)?;
                let file = self_update::download(&http, &release, &staging, progress).await?;
                tokio::task::spawn_blocking(move || self_update::install(&install, &file))
                    .await
                    .map_err(|e| e.to_string())?
            }
            .await;
            on_ui(move |c| c.update_installed(result));
        });
    }

    fn update_installed(&self, result: Result<std::path::PathBuf, String>) {
        self.update_working.set(false);
        match result {
            Ok(program) => {
                tracing::info!("updated RomP in place; starting {}", program.display());
                self.restart_into.replace(Some(program));
                let _ = slint::quit_event_loop();
            }
            Err(e) => {
                tracing::warn!("updating RomP: {e}");
                self.update_failed
                    .replace(Some(tr::tr!("Couldn't update RomP: {e}", e)));
                self.show_update();
            }
        }
    }

    pub(super) fn download_update(&self) {
        let state = self.update_state();
        let Some(offer) = state.available(&updates::current_version()) else {
            return;
        };
        let url = offer.download.as_deref().unwrap_or(&offer.page);
        if let Err(e) = open::that_detached(url) {
            tracing::warn!("opening {url}: {e}");
        }
    }

    pub(super) fn open_update_notes(&self) {
        let state = self.update_state();
        if let Some(offer) = state.available(&updates::current_version()) {
            if let Err(e) = open::that_detached(&offer.page) {
                tracing::warn!("opening {}: {e}", offer.page);
            }
        }
    }

    pub(super) fn skip_update(&self) {
        let mut state = self.update_state();
        state.skipped = state.latest.as_ref().map(|r| r.version.clone());
        self.save_update_state(&state);
        self.show_update();
    }

    pub(super) fn dismiss_update(&self) {
        self.update_dismissed.set(true);
        self.update_failed.replace(None);
        self.show_update();
    }
}
