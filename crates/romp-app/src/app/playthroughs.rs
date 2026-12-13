use super::{on_ui, Controller};
use crate::channels;
use crate::romm::snapshots::Channel;
use crate::saves::GameSaves;
use slint::{ModelRc, SharedString, VecModel};
use tr::tr;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Choices {
    file: i64,
    channels: Vec<(String, String)>,
    selected: Option<String>,
}

impl Choices {
    pub(super) fn for_game(file: i64, listed: &[Channel], game: &GameSaves) -> Option<Self> {
        if game.variant.is_some() && game.playthrough.is_none() {
            return None;
        }
        let mut default = game.clone();
        default.playthrough = None;
        default.variant = None;
        let automatic = channels::selected_channel(listed, &default);
        let channels = listed
            .iter()
            .filter(|c| {
                channels::compatible_channel(c, game)
                    && automatic.is_none_or(|a| a.id != c.id)
                    && !c.label.starts_with("RomP patch ")
            })
            .map(|c| (c.id.clone(), c.label.clone()))
            .collect();
        Some(Self {
            file,
            channels,
            selected: game.playthrough.clone(),
        })
    }
}

pub(super) fn key(id: i64, core: &str) -> String {
    format!("playthrough:{id}:{core}")
}

impl Controller {
    pub(super) fn show_playthroughs(&self, choices: Option<Choices>) {
        let Some(ui) = self.ui() else { return };
        let mut labels: Vec<SharedString> = Vec::new();
        let mut index = 0;
        if let Some(choices) = &choices {
            labels.push(tr!("Default playthrough").into());
            for (id, name) in &choices.channels {
                if Some(id) == choices.selected.as_ref() {
                    index = labels.len() as i32;
                }
                labels.push(name.as_str().into());
            }
            if choices.selected.is_some() && index == 0 {
                index = labels.len() as i32;
                labels.push(tr!("Unavailable playthrough").into());
            }
        }
        ui.set_game_playthroughs(ModelRc::new(VecModel::from(labels)));
        ui.set_game_playthrough_index(index);
        ui.set_can_create_playthrough(self.has_scope("assets.write") && !self.offline.get());
        if let Some(game) = self.game.borrow_mut().as_mut() {
            game.playthroughs = choices;
        }
        self.show_big_picture_game();
    }

    pub(super) fn can_switch_saves(&self, id: i64) -> bool {
        if self.running.borrow().is_some() || self.preparing.get() {
            self.game_status(id, tr!("Close the running game first."));
            return false;
        }
        if self.syncing_game.get() == Some(id)
            || self.syncs.borrow().syncing(id)
            || self.shared.store.lock().unwrap().pending().contains(&id)
        {
            self.game_status(id, tr!("Still syncing your saves. Try again in a moment."));
            return false;
        }
        true
    }

    pub(super) fn choose_playthrough(&self, index: i32) {
        let choices = self
            .game
            .borrow()
            .as_ref()
            .and_then(|g| g.playthroughs.clone());
        let Some(choices) = choices else { return };
        let selected = match index {
            0 => None,
            n if n > 0 => match choices.channels.get(n as usize - 1) {
                Some((id, _)) => Some(id.as_str()),
                None => return,
            },
            _ => return,
        };
        if !self.set_playthrough(selected) {
            self.show_playthroughs(Some(choices));
        }
    }

    fn set_playthrough(&self, selected: Option<&str>) -> bool {
        let Some(detail) = self.current_game() else {
            return false;
        };
        let Some(game) = self.game_saves(&detail) else {
            return false;
        };
        if self.channels.get() != Some(true) || !self.can_switch_saves(detail.id) {
            return false;
        }
        {
            let store = self.shared.store.lock().unwrap();
            let key = key(detail.id, &game.emulator);
            match selected {
                Some(id) => store.set(&key, id),
                None => store.remove(&key),
            }
        }
        self.forget_history();
        self.show_save_slots(&detail);
        true
    }

    pub(super) fn create_playthrough(&self, name: &str) {
        let Some(detail) = self.current_game() else {
            return;
        };
        let choices = self
            .game
            .borrow()
            .as_ref()
            .and_then(|g| g.playthroughs.clone());
        let Some(choices) = choices else { return };
        let Some(client) = self.client.borrow().clone() else {
            return;
        };
        if name.is_empty()
            || self.offline.get()
            || !self.has_scope("assets.write")
            || !self.can_switch_saves(detail.id)
        {
            return;
        }
        if name.chars().count() > 255
            || name.eq_ignore_ascii_case("default")
            || name.starts_with("RomP patch ")
            || choices
                .channels
                .iter()
                .any(|(_, label)| label.eq_ignore_ascii_case(name))
        {
            return self.game_status(detail.id, tr!("Choose a different playthrough name."));
        }
        let name = name.to_owned();
        self.preparing.set(true);
        self.shared.rt.spawn(async move {
            let result = client.create_channel(choices.file, &name).await;
            on_ui(move |c| {
                c.preparing.set(false);
                if c.current_game_id() != Some(detail.id) || c.server() != client.base().as_str() {
                    return;
                }
                match result {
                    Ok(channel) => {
                        c.set_playthrough(Some(&channel.id));
                    }
                    Err(e) => {
                        c.game_status(detail.id, tr!("Couldn't create the playthrough: {e}.", e));
                    }
                }
            });
        });
    }
}
