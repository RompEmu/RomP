//! Controller actions behind the game page's RomM feature lists.
use super::big_picture::{PANEL_HISTORY, PANEL_PATCHES, PANEL_PLAYTHROUGH, PANEL_STEAM};
use super::collections::DialogAction;
use super::Controller;
use crate::{AppWindow, BigPictureListRow};
use slint::{Model, SharedString};
use tr::tr;

#[derive(Clone)]
pub(super) enum Action {
    Read,
    Patch(i32),
    Playthrough(i32),
    Create,
    Restore(i32),
    Pin(i32, bool),
    Reveal(String),
}

impl Controller {
    pub(super) fn big_picture_feature_rows(
        &self,
        ui: &AppWindow,
        panel: i32,
    ) -> (String, Vec<BigPictureListRow>) {
        let mut state = self.big_picture_state.borrow_mut();
        let mut rows = Vec::new();
        let mut actions = Vec::new();
        let mut add = |label: SharedString, detail: SharedString, checked, action| {
            rows.push(BigPictureListRow {
                label,
                detail,
                checked,
            });
            actions.push(action);
        };
        let title = match panel {
            PANEL_PATCHES | PANEL_PLAYTHROUGH => {
                let patches = panel == PANEL_PATCHES;
                let (names, current) = if patches {
                    (ui.get_game_patches(), ui.get_game_patch_index())
                } else {
                    (ui.get_game_playthroughs(), ui.get_game_playthrough_index())
                };
                for (i, name) in names.iter().enumerate() {
                    let i = i as i32;
                    let action = if patches {
                        Action::Patch(i)
                    } else {
                        Action::Playthrough(i)
                    };
                    add(name, Default::default(), i == current, action);
                }
                if !patches && names.row_count() > 0 && ui.get_can_create_playthrough() {
                    add(
                        tr!("New playthrough name").into(),
                        Default::default(),
                        false,
                        Action::Create,
                    );
                }
                if patches {
                    tr!("Translation patches and hacks")
                } else {
                    tr!("Playthrough")
                }
            }
            PANEL_HISTORY => {
                let note = ui.get_game_history_note();
                if !note.is_empty() {
                    add(note, Default::default(), false, Action::Read);
                }
                for entry in ui.get_game_history().iter() {
                    let mut parts = vec![entry.device.to_string()];
                    if entry.current {
                        parts.push(tr!("Current"));
                    }
                    if entry.pinned {
                        parts.push(tr!("Pinned"));
                    }
                    if entry.unused {
                        parts.push(tr!("Not used"));
                    }
                    parts.retain(|p| !p.is_empty());
                    add(
                        entry.when.clone(),
                        parts.join(" · ").into(),
                        false,
                        Action::Read,
                    );
                    if entry.restorable {
                        add(
                            tr!("Restore").into(),
                            entry.when.clone(),
                            false,
                            Action::Restore(entry.id),
                        );
                    }
                    let pin = if entry.pinned {
                        tr!("Unpin")
                    } else {
                        tr!("Pin")
                    };
                    add(
                        pin.into(),
                        entry.when,
                        false,
                        Action::Pin(entry.id, !entry.pinned),
                    );
                }
                tr!("History")
            }
            PANEL_STEAM => {
                for item in ui.get_game_steam_achievements().iter() {
                    let title = item.title.to_string();
                    if item.hidden && !state.revealed.contains(&title) {
                        add(
                            tr!("Reveal hidden achievement").into(),
                            item.rarity,
                            false,
                            Action::Reveal(title),
                        );
                    } else {
                        add(item.title, item.rarity, item.hidden, Action::Read);
                    }
                }
                tr!("Steam achievements")
            }
            _ => unreachable!(),
        };
        state.feature_actions = actions;
        (title, rows)
    }

    pub(super) fn big_picture_feature_clicked(&self, ui: &AppWindow, index: usize) {
        let action = self
            .big_picture_state
            .borrow()
            .feature_actions
            .get(index)
            .cloned();
        match action {
            Some(Action::Reveal(title)) => {
                self.big_picture_state.borrow_mut().revealed.insert(title);
                self.show_big_picture_game();
            }
            _ if ui.get_game_busy() => {}
            Some(Action::Patch(i)) => self.choose_patch(i),
            Some(Action::Playthrough(i)) => self.choose_playthrough(i),
            Some(Action::Create) if ui.get_can_create_playthrough() => {
                if let Some(id) = self.current_game_id() {
                    self.open_dialog(DialogAction::CreatePlaythrough(id));
                }
            }
            Some(Action::Restore(id)) => self.ask_restore_snapshot(id),
            Some(Action::Pin(id, pinned)) => self.pin_snapshot(id, pinned),
            _ => {}
        }
    }
}
