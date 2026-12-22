//! `romm://play/<game id>` links, such as RomM's "Play on this device" button.
use super::Controller;

/// The game a link names. Any website can open a link, so it only ever carries an id.
fn game_in(link: &str) -> Option<i64> {
    let url = url::Url::parse(link).ok()?;
    if url.scheme() != "romm" || url.host_str() != Some("play") {
        return None;
    }
    let id = url.path().strip_prefix('/')?;
    if !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    id.parse().ok().filter(|&id| id > 0)
}

impl Controller {
    /// Shows the page of the game a link names, leaving Play to the player.
    pub(super) fn open_romm_link(&self, link: &str) {
        let Some(id) = game_in(link) else {
            tracing::warn!("ignoring a link RomP doesn't know");
            return;
        };
        self.linked_game.set(Some(id));
        self.show_linked_game();
    }

    /// Shows the linked game once RomP is signed in and has it in the library.
    pub(super) fn show_linked_game(&self) {
        if self.client.borrow().is_none() {
            return;
        }
        let Some(id) = self.linked_game.get() else {
            return;
        };
        if self.shared.store.lock().unwrap().game(id).is_some() {
            self.linked_game.set(None);
            self.open_game(id);
        } else {
            // It may be newer than the last sync, which shows it when it finishes.
            self.sync();
        }
    }

    /// Gives up on a linked game the library still doesn't have after a sync.
    pub(super) fn settle_linked_game(&self) {
        let Some(id) = self.linked_game.take() else {
            return;
        };
        if self.shared.store.lock().unwrap().game(id).is_some() {
            self.open_game(id);
        } else {
            tracing::warn!(id, "a link names a game that isn't in the library");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::game_in;

    #[test]
    fn reads_the_game_from_a_play_link() {
        assert_eq!(game_in("romm://play/123"), Some(123));
        assert_eq!(game_in("romm://play/123?save_id=456"), Some(123));
    }

    #[test]
    fn ignores_anything_else() {
        for link in [
            "",
            "123",
            "https://play/123",
            "romm://install/123",
            "romm://play",
            "romm://play/",
            "romm://play/0",
            "romm://play/-1",
            "romm://play/+1",
            "romm://play/12/3",
            "romm://play/../123x",
            "romm://play/99999999999999999999",
        ] {
            assert_eq!(game_in(link), None, "{link}");
        }
    }
}
