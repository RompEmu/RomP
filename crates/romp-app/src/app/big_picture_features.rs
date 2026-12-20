//! Controller actions behind the game page's RomM feature lists.
use super::big_picture::{PANEL_HISTORY, PANEL_PATCHES, PANEL_PLAYTHROUGH, PANEL_STEAM};
use super::collections::DialogAction;
use super::Controller;
use crate::{AppWindow, BigPictureListRow};
use slint::{Model, SharedString};
use tr::tr;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Action {
    Read,
    Patch(i32),
    Playthrough(i32),
    Create,
    Restore(i32),
    Pin(i32, bool),
    Reveal(usize, String),
}

impl super::big_picture::BigPictureState {
    pub(super) fn feature_rows(
        &mut self,
        ui: &AppWindow,
        panel: i32,
    ) -> (String, Vec<BigPictureListRow>) {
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
                for (index, item) in ui.get_game_steam_achievements().iter().enumerate() {
                    let key = (index, item.title.to_string());
                    if item.hidden && !self.revealed.contains(&key) {
                        add(
                            tr!("Reveal hidden achievement").into(),
                            item.rarity,
                            false,
                            Action::Reveal(key.0, key.1),
                        );
                    } else {
                        add(item.title, item.rarity, item.hidden, Action::Read);
                    }
                }
                tr!("Steam achievements")
            }
            _ => unreachable!(),
        };
        self.feature_actions = actions;
        (title, rows)
    }
}

impl Controller {
    pub(super) fn big_picture_feature_clicked(&self, ui: &AppWindow, index: usize) {
        let action = self
            .big_picture_state
            .borrow()
            .feature_actions
            .get(index)
            .cloned();
        match action {
            Some(Action::Reveal(index, title)) => {
                self.big_picture_state
                    .borrow_mut()
                    .revealed
                    .insert((index, title));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::big_picture::BigPictureState;
    use slint::platform::software_renderer::MinimalSoftwareWindow;
    use slint::platform::{Platform, WindowAdapter};
    use slint::{ComponentHandle, ModelRc, PlatformError, VecModel};
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Duration;

    #[derive(Clone)]
    struct TestDisplay {
        window: Rc<MinimalSoftwareWindow>,
        time: Rc<Cell<Duration>>,
    }

    impl TestDisplay {
        fn install() -> Self {
            let display = Self {
                window: MinimalSoftwareWindow::new(Default::default()),
                time: Rc::default(),
            };
            slint::platform::set_platform(Box::new(display.clone())).unwrap();
            display
        }
    }

    impl Platform for TestDisplay {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
            Ok(self.window.clone())
        }

        fn duration_since_start(&self) -> Duration {
            self.time.get()
        }
    }

    #[test]
    fn big_picture_intro_runs_for_four_seconds_on_each_entry() {
        let display = TestDisplay::install();
        let ui = AppWindow::new().unwrap();
        ui.set_screen(crate::app::SCREEN_LIBRARY);
        ui.set_big_picture_intro(true);
        ui.show().unwrap();
        display.window.set_size(slint::PhysicalSize::new(960, 540));
        let render = |ms| {
            display.time.set(Duration::from_millis(ms));
            slint::platform::update_timers_and_animations();
            ui.window().request_redraw();
            let mut pixels = vec![slint::Rgb8Pixel::default(); 960 * 540];
            assert!(display.window.draw_if_needed(|renderer| {
                renderer.render(&mut pixels, 960);
            }));
            pixels
        };
        let black = slint::Rgb8Pixel::default();
        assert!(render(0).iter().all(|p| *p == black));
        ui.set_big_picture(true);
        for start in [0, 9000] {
            if start != 0 {
                render(start);
                ui.set_big_picture_intro(true);
                assert!(render(start + 1).iter().all(|p| *p == black));
            }
            let frame = render(start + 1800);
            assert_eq!(frame[0], black);
            assert_ne!(frame[270 * 960 + 480], black);
            render(start + 3999);
            assert!(ui.get_big_picture_intro());
            render(start + 4002);
            assert!(!ui.get_big_picture_intro());
        }
        ui.hide().unwrap();
    }

    #[test]
    fn fullscreen_game_menus_follow_the_open_games_data_and_permissions() {
        let display = TestDisplay::install().window;
        let ui = AppWindow::new().unwrap();
        ui.set_big_picture(true);
        ui.set_screen(crate::app::SCREEN_GAME);
        ui.show().unwrap();
        display.set_size(slint::PhysicalSize::new(1280, 720));
        let mut big_picture = BigPictureState::default();

        ui.set_can_create_playthrough(true);
        assert!(big_picture
            .feature_rows(&ui, PANEL_PLAYTHROUGH)
            .1
            .is_empty());
        ui.set_game_playthroughs(ModelRc::new(VecModel::from(vec![
            "Default".into(),
            "Run 2".into(),
        ])));
        ui.set_game_playthrough_index(1);
        let (_, rows) = big_picture.feature_rows(&ui, PANEL_PLAYTHROUGH);
        assert!(rows[1].checked);
        assert_eq!(
            big_picture.feature_actions,
            [
                Action::Playthrough(0),
                Action::Playthrough(1),
                Action::Create
            ]
        );
        ui.set_can_create_playthrough(false);
        assert_eq!(big_picture.feature_rows(&ui, PANEL_PLAYTHROUGH).1.len(), 2);

        ui.set_game_history(ModelRc::new(VecModel::from(vec![
            crate::HistoryEntry {
                id: 8,
                pinned: true,
                ..Default::default()
            },
            crate::HistoryEntry {
                id: 3,
                restorable: true,
                ..Default::default()
            },
        ])));
        big_picture.feature_rows(&ui, PANEL_HISTORY);
        assert_eq!(
            big_picture.feature_actions,
            [
                Action::Read,
                Action::Pin(8, false),
                Action::Read,
                Action::Restore(3),
                Action::Pin(3, true)
            ]
        );

        ui.set_game_patches(ModelRc::new(VecModel::from(vec![
            "Original".into(),
            "English".into(),
        ])));
        ui.set_game_patch_index(1);
        assert!(big_picture.feature_rows(&ui, PANEL_PATCHES).1[1].checked);
        assert_eq!(
            big_picture.feature_actions,
            [Action::Patch(0), Action::Patch(1)]
        );

        ui.set_game_steam_achievements(ModelRc::new(VecModel::from(vec![crate::SteamRow {
            title: "Secret".into(),
            hidden: true,
            rarity: "2%".into(),
            ..Default::default()
        }])));
        let (_, rows) = big_picture.feature_rows(&ui, PANEL_STEAM);
        assert_ne!(rows[0].label.as_str(), "Secret");
        assert_eq!(rows[0].detail.as_str(), "2%");
        assert_eq!(
            big_picture.feature_actions,
            [Action::Reveal(0, "Secret".into())]
        );
        big_picture.revealed.insert((0, "Secret".into()));
        let (_, rows) = big_picture.feature_rows(&ui, PANEL_STEAM);
        assert_eq!(rows[0].label.as_str(), "Secret");
        assert!(rows[0].checked);
        ui.set_big_picture_game_panel(PANEL_STEAM);
        ui.set_big_picture_game_list(ModelRc::new(VecModel::from(rows)));
        let mut frame = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(1280, 720);
        assert!(display.draw_if_needed(|renderer| {
            renderer.render(frame.make_mut_slice(), 1280);
        }));
        assert!(frame.as_slice().windows(2).any(|p| p[0] != p[1]));
        ui.hide().unwrap();
    }
}
