use crate::store::{CollectionItem, CollectionKind, GameItem, PlatformItem};
use sdl3_sys::power::{SDL_GetPowerInfo, SDL_PowerState};
use tr::tr;

pub const ROW_CAP: usize = 30;

/// Read the computer's power supply, independent of any connected controllers.
pub fn battery() -> crate::BigPictureBattery {
    let mut percent = -1;
    // SAFETY: Only the UI clock calls SDL_GetPowerInfo, which isn't thread safe.
    // SDL accepts a null time estimate and writes the percentage during the call.
    let state = unsafe { SDL_GetPowerInfo(std::ptr::null_mut(), &mut percent) };
    battery_status(state, percent)
}

fn battery_status(state: SDL_PowerState, percent: i32) -> crate::BigPictureBattery {
    crate::BigPictureBattery {
        present: matches!(
            state,
            SDL_PowerState::ON_BATTERY | SDL_PowerState::CHARGING | SDL_PowerState::CHARGED
        ),
        charging: state == SDL_PowerState::CHARGING,
        percent: if (0..=100).contains(&percent) {
            percent
        } else {
            -1
        },
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShelfKind {
    Continue,
    NowPlaying,
    Backlog,
    Added,
    Console(i64),
    Collection(String),
}

impl ShelfKind {
    pub fn key(&self) -> String {
        match self {
            Self::Continue => "recent".into(),
            Self::NowPlaying => "now-playing".into(),
            Self::Backlog => "backlog".into(),
            Self::Added => "all".into(),
            Self::Console(id) => format!("p:{id}"),
            Self::Collection(key) => key.clone(),
        }
    }
}

/// Whether a list can hold games of more than one console, so each has to say which it is for.
pub fn mixes_consoles(key: &str) -> bool {
    !key.starts_with("p:")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shelf {
    pub kind: ShelfKind,
    pub title: String,
    pub games: Vec<GameItem>,
    pub more: bool,
}

/// A collection tile shows a square of covers, at most this many along a side.
pub const MOSAIC_SIDE: usize = 4;

/// Cuts a collection's covers to the largest full square they can fill, so no cell is left empty.
pub fn mosaic(mut covers: Vec<(i64, String)>) -> Vec<(i64, String)> {
    let side = (1..=MOSAIC_SIDE)
        .rev()
        .find(|s| s * s <= covers.len())
        .unwrap_or(0);
    covers.truncate(side * side);
    covers
}

#[derive(Debug, Clone, Default)]
pub struct Sources {
    pub played: Vec<GameItem>,
    pub now_playing: Vec<GameItem>,
    pub backlog: Vec<GameItem>,
    pub added: Vec<GameItem>,
    pub consoles: Vec<(PlatformItem, Vec<GameItem>)>,
    pub collections: Vec<(CollectionItem, Vec<GameItem>)>,
}

/// RomM's automatic series, franchise and genre collections can run to hundreds, so they stay
/// on the Collections tab.
pub fn on_home(kind: CollectionKind) -> bool {
    matches!(
        kind,
        CollectionKind::Favorites
            | CollectionKind::Mine
            | CollectionKind::Shared
            | CollectionKind::Smart
    )
}

fn shelf(kind: ShelfKind, title: String, mut games: Vec<GameItem>) -> Option<Shelf> {
    if games.is_empty() {
        return None;
    }
    let more = games.len() > ROW_CAP;
    games.truncate(ROW_CAP);
    Some(Shelf {
        kind,
        title,
        games,
        more,
    })
}

pub fn shelves(sources: Sources) -> Vec<Shelf> {
    let mut out = Vec::new();
    out.extend(shelf(
        ShelfKind::Continue,
        tr!("Continue playing"),
        sources.played,
    ));
    out.extend(shelf(
        ShelfKind::NowPlaying,
        tr!("Now playing"),
        sources.now_playing,
    ));
    out.extend(shelf(ShelfKind::Backlog, tr!("Backlog"), sources.backlog));
    out.extend(shelf(
        ShelfKind::Added,
        tr!("Recently added"),
        sources.added,
    ));
    for (console, games) in sources.consoles {
        out.extend(shelf(ShelfKind::Console(console.id), console.name, games));
    }
    for (collection, games) in sources.collections {
        let title = if collection.kind == CollectionKind::Favorites {
            tr!("Favorites")
        } else {
            collection.name
        };
        out.extend(shelf(ShelfKind::Collection(collection.key), title, games));
    }
    out
}

/// Where `id` is now: the spot it was in if it's still there, else its first appearance.
pub fn find(shelves: &[Shelf], id: i64, near: (usize, usize)) -> Option<(usize, usize)> {
    let at = |(row, col): (usize, usize)| {
        shelves
            .get(row)
            .and_then(|s| s.games.get(col))
            .is_some_and(|g| g.id == id)
    };
    if at(near) {
        return Some(near);
    }
    shelves.iter().enumerate().find_map(|(row, s)| {
        s.games
            .iter()
            .position(|g| g.id == id)
            .map(|col| (row, col))
    })
}

/// The monitor Big Picture mode was last on, if it's still connected.
pub fn monitor_to_use(saved: Option<&str>, names: &[String]) -> Option<usize> {
    let saved = saved?;
    names.iter().position(|n| n == saved)
}

/// An entry of the Big Picture game page's "more" list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoreItem {
    Steam,
    History,
    Playthrough,
    Patches,
    Version,
    File,
    Status,
    InstallSystem,
    Favorite,
    RemoveDownload,
}

#[derive(Debug, Clone, Copy)]
pub struct MoreState {
    pub steam: bool,
    pub history: bool,
    pub playthrough: bool,
    pub patches: bool,
    pub versions: usize,
    pub files: usize,
    pub can_edit_status: bool,
    pub installs_systems: bool,
    pub can_favorite: bool,
    pub downloaded: bool,
    pub in_library: bool,
    pub busy: bool,
}

pub fn more_items(s: MoreState) -> Vec<MoreItem> {
    [
        (s.versions > 1, MoreItem::Version),
        (s.files > 1, MoreItem::File),
        (s.patches, MoreItem::Patches),
        (s.playthrough, MoreItem::Playthrough),
        (s.history, MoreItem::History),
        (s.steam, MoreItem::Steam),
        (s.can_edit_status, MoreItem::Status),
        (
            s.installs_systems && s.downloaded && !s.busy,
            MoreItem::InstallSystem,
        ),
        (s.can_favorite, MoreItem::Favorite),
        // RomM's own files are never RomP's to delete.
        (
            s.downloaded && !s.in_library && !s.busy,
            MoreItem::RemoveDownload,
        ),
    ]
    .into_iter()
    .filter_map(|(offered, item)| offered.then_some(item))
    .collect()
}

/// Where a panel's focus goes once it has `count` rows, or `None` when it has none left to show.
pub fn panel_focus(focus: i32, count: usize) -> Option<i32> {
    let last = i32::try_from(count)
        .ok()?
        .checked_sub(1)
        .filter(|l| *l >= 0)?;
    Some(focus.clamp(0, last))
}

/// A row of Big Picture mode's notifications panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InboxRow {
    /// The game sent from RomM, by how far it has come: neither downloading, done nor failed is
    /// waiting its turn.
    Install {
        downloading: bool,
        done: bool,
        failed: bool,
    },
    /// One of RomM's own notifications, by its id.
    Note(i64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InboxPress {
    Focus(usize),
    OpenGame,
    Play,
    CancelInstall,
    DismissInstall,
    DismissNote(i64),
    Close,
    Nothing,
}

/// The panel's rows: the install first, as it is what there is something to do about.
pub fn inbox_rows(install: Option<InboxRow>, notes: &[i64]) -> Vec<InboxRow> {
    install
        .into_iter()
        .chain(notes.iter().copied().map(InboxRow::Note))
        .collect()
}

/// Where the focus is once the rows have changed: still on the notification it was on, wherever
/// that now is, so a press meant for it doesn't land on a row that arrived above it.
pub fn inbox_focus(was: Option<InboxRow>, focus: usize, rows: &[InboxRow]) -> usize {
    was.filter(|row| matches!(row, InboxRow::Note(_)))
        .and_then(|row| rows.iter().position(|r| *r == row))
        .unwrap_or(focus)
        .min(rows.len().saturating_sub(1))
}

/// What the confirm button and X do on a row.
pub fn inbox_actions(row: Option<InboxRow>) -> (Option<InboxPress>, Option<InboxPress>) {
    match row {
        Some(InboxRow::Install { done: true, .. }) => {
            (Some(InboxPress::Play), Some(InboxPress::DismissInstall))
        }
        Some(InboxRow::Install { failed: true, .. }) => {
            (Some(InboxPress::OpenGame), Some(InboxPress::DismissInstall))
        }
        Some(InboxRow::Install {
            downloading: true, ..
        }) => (Some(InboxPress::OpenGame), Some(InboxPress::CancelInstall)),
        // One that waits has no download of its own to stop: another may be going on.
        Some(InboxRow::Install { .. }) => (Some(InboxPress::OpenGame), None),
        Some(InboxRow::Note(id)) => (None, Some(InboxPress::DismissNote(id))),
        None => (None, None),
    }
}

pub fn inbox_button(button: u32, focus: usize, rows: &[InboxRow]) -> InboxPress {
    use crate::input::{A, B, DOWN, SELECT, UP, X};
    let (confirm, x) = inbox_actions(rows.get(focus).copied());
    match button {
        UP if focus > 0 => InboxPress::Focus(focus - 1),
        DOWN if focus + 1 < rows.len() => InboxPress::Focus(focus + 1),
        A => confirm.unwrap_or(InboxPress::Nothing),
        X => x.unwrap_or(InboxPress::Nothing),
        B | SELECT => InboxPress::Close,
        _ => InboxPress::Nothing,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainAction {
    Resume,
    Play,
    Download,
    Downloading,
    /// RomP is looking for the game in RomM's library folder; the answer is a moment away.
    Looking,
    Unavailable,
}

#[derive(Debug, Clone, Copy)]
pub struct PageState {
    pub downloaded: bool,
    pub busy: bool,
    pub playable: bool,
    pub can_download: bool,
    pub resumable: bool,
    pub looking: bool,
}

pub fn main_action(s: PageState) -> MainAction {
    if s.downloaded {
        if s.resumable {
            MainAction::Resume
        } else {
            MainAction::Play
        }
    } else if s.busy {
        MainAction::Downloading
    } else if s.looking {
        MainAction::Looking
    } else if s.playable && s.can_download {
        MainAction::Download
    } else {
        MainAction::Unavailable
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn install(downloading: bool, done: bool, failed: bool) -> InboxRow {
        InboxRow::Install {
            downloading,
            done,
            failed,
        }
    }

    #[test]
    fn only_a_system_battery_gets_an_indicator() {
        for state in [
            SDL_PowerState::ERROR,
            SDL_PowerState::UNKNOWN,
            SDL_PowerState::NO_BATTERY,
        ] {
            assert!(!battery_status(state, 100).present);
        }
        let full = battery_status(SDL_PowerState::CHARGED, 100);
        assert!(full.present && !full.charging);
        assert_eq!(full.percent, 100);
        let empty = battery_status(SDL_PowerState::ON_BATTERY, 0);
        assert!(empty.present && !empty.charging);
        assert_eq!(empty.percent, 0);
        let charging = battery_status(SDL_PowerState::CHARGING, 46);
        assert!(charging.present && charging.charging);
        assert_eq!(charging.percent, 46);
        let unknown = battery_status(SDL_PowerState::ON_BATTERY, -1);
        assert!(unknown.present);
        assert_eq!(unknown.percent, -1);
    }

    #[test]
    fn the_install_leads_the_notifications_panel() {
        let downloading = install(true, false, false);
        assert_eq!(
            inbox_rows(Some(downloading), &[7, 9]),
            [downloading, InboxRow::Note(7), InboxRow::Note(9)]
        );
        assert_eq!(inbox_rows(None, &[7]), [InboxRow::Note(7)]);
    }

    #[test]
    fn the_panel_acts_on_the_row_in_focus() {
        use crate::input::{A, B, DOWN, SELECT, UP, X};
        let press = |button, focus, rows: &[InboxRow]| inbox_button(button, focus, rows);
        let downloading = [install(true, false, false), InboxRow::Note(7)];
        assert_eq!(press(A, 0, &downloading), InboxPress::OpenGame);
        assert_eq!(press(X, 0, &downloading), InboxPress::CancelInstall);
        let ready = [install(false, true, false)];
        assert_eq!(press(A, 0, &ready), InboxPress::Play);
        assert_eq!(press(X, 0, &ready), InboxPress::DismissInstall);
        let failed = [install(false, false, true)];
        assert_eq!(press(A, 0, &failed), InboxPress::OpenGame);
        assert_eq!(press(X, 0, &failed), InboxPress::DismissInstall);
        assert_eq!(press(A, 1, &downloading), InboxPress::Nothing);
        assert_eq!(press(X, 1, &downloading), InboxPress::DismissNote(7));
        assert_eq!(press(DOWN, 0, &downloading), InboxPress::Focus(1));
        assert_eq!(press(DOWN, 1, &downloading), InboxPress::Nothing);
        assert_eq!(press(UP, 1, &downloading), InboxPress::Focus(0));
        assert_eq!(press(UP, 0, &downloading), InboxPress::Nothing);
        for button in [B, SELECT] {
            assert_eq!(press(button, 0, &downloading), InboxPress::Close);
            assert_eq!(press(button, 0, &[]), InboxPress::Close);
        }
        assert_eq!(press(A, 0, &[]), InboxPress::Nothing);
    }

    #[test]
    fn an_install_that_waits_has_no_download_to_cancel() {
        use crate::input::{A, X};
        let waiting = [install(false, false, false)];
        assert_eq!(inbox_button(A, 0, &waiting), InboxPress::OpenGame);
        assert_eq!(inbox_button(X, 0, &waiting), InboxPress::Nothing);
    }

    #[test]
    fn the_focus_stays_on_its_notification_as_rows_come_and_go() {
        let note = Some(InboxRow::Note(7));
        let arrived = [install(true, false, false), InboxRow::Note(7)];
        assert_eq!(inbox_focus(note, 0, &arrived), 1);
        assert_eq!(inbox_focus(note, 1, &[InboxRow::Note(7)]), 0);
        // Its own row gone, the focus keeps its place, as far as there are rows.
        assert_eq!(
            inbox_focus(note, 1, &[InboxRow::Note(8), InboxRow::Note(9)]),
            1
        );
        assert_eq!(inbox_focus(note, 1, &[InboxRow::Note(8)]), 0);
        assert_eq!(inbox_focus(Some(arrived[0]), 0, &[InboxRow::Note(7)]), 0);
        assert_eq!(inbox_focus(None, 3, &[]), 0);
    }

    #[test]
    fn only_a_console_list_holds_one_console() {
        assert!(!mixes_consoles(&ShelfKind::Console(4).key()));
        assert!(mixes_consoles(&ShelfKind::Collection("c:7".into()).key()));
        assert!(mixes_consoles(&ShelfKind::Backlog.key()));
        assert!(mixes_consoles(&ShelfKind::Added.key()));
    }
    use crate::store::{CollectionItem, CollectionKind, GameItem, PlatformItem};

    fn game(id: i64) -> GameItem {
        GameItem {
            id,
            title: format!("Game {id}"),
            platform: "SNES".into(),
            platform_slug: "snes".into(),
            cover: None,
            downloaded: false,
            favorite: false,
            versions: 1,
            local_path: None,
        }
    }

    #[test]
    fn a_collection_tile_shows_the_largest_full_square_of_covers() {
        let covers =
            |n: i64| -> Vec<(i64, String)> { (0..n).map(|id| (id, format!("c{id}"))).collect() };
        assert!(mosaic(covers(0)).is_empty());
        assert_eq!(mosaic(covers(1)).len(), 1);
        assert_eq!(mosaic(covers(3)).len(), 1);
        assert_eq!(mosaic(covers(8)).len(), 4);
        assert_eq!(mosaic(covers(15)).len(), 9);
        assert_eq!(mosaic(covers(40)), covers(16));
    }

    fn games(ids: std::ops::Range<i64>) -> Vec<GameItem> {
        ids.map(game).collect()
    }

    fn console(id: i64, name: &str) -> PlatformItem {
        PlatformItem {
            id,
            slug: name.to_lowercase(),
            name: name.into(),
            count: 0,
            aliases: vec![],
            release_year: None,
        }
    }

    fn collection(key: &str, kind: CollectionKind) -> CollectionItem {
        CollectionItem {
            key: key.into(),
            kind,
            remote_id: String::new(),
            name: key.into(),
            owner: None,
            count: 1,
        }
    }

    fn plain() -> MoreState {
        MoreState {
            patches: false,
            playthrough: false,
            history: false,
            steam: false,
            versions: 1,
            files: 1,
            can_edit_status: false,
            installs_systems: false,
            can_favorite: true,
            downloaded: false,
            in_library: false,
            busy: false,
        }
    }

    #[test]
    fn a_plain_game_offers_only_its_favorite() {
        assert_eq!(more_items(plain()), [MoreItem::Favorite]);
    }

    #[test]
    fn the_more_list_follows_what_the_game_has() {
        let all = MoreState {
            patches: true,
            playthrough: true,
            history: true,
            steam: true,
            versions: 3,
            files: 2,
            can_edit_status: true,
            installs_systems: true,
            downloaded: true,
            ..plain()
        };
        assert_eq!(
            more_items(all),
            [
                MoreItem::Version,
                MoreItem::File,
                MoreItem::Patches,
                MoreItem::Playthrough,
                MoreItem::History,
                MoreItem::Steam,
                MoreItem::Status,
                MoreItem::InstallSystem,
                MoreItem::Favorite,
                MoreItem::RemoveDownload
            ]
        );
    }

    #[test]
    fn a_game_in_romms_folder_has_no_download_to_remove() {
        let s = MoreState {
            downloaded: true,
            in_library: true,
            ..plain()
        };
        assert!(!more_items(s).contains(&MoreItem::RemoveDownload));
    }

    #[test]
    fn nothing_is_removed_or_installed_while_the_page_is_busy() {
        let s = MoreState {
            downloaded: true,
            installs_systems: true,
            busy: true,
            ..plain()
        };
        assert_eq!(more_items(s), [MoreItem::Favorite]);
    }

    #[test]
    fn shelves_run_played_added_consoles_then_collections() {
        let s = shelves(Sources {
            now_playing: vec![],
            backlog: vec![],
            played: games(1..3),
            added: games(3..5),
            consoles: vec![(console(7, "SNES"), games(5..6))],
            collections: vec![(collection("fav", CollectionKind::Favorites), games(1..2))],
        });
        let kinds: Vec<_> = s.iter().map(|s| s.kind.clone()).collect();
        assert_eq!(
            kinds,
            [
                ShelfKind::Continue,
                ShelfKind::Added,
                ShelfKind::Console(7),
                ShelfKind::Collection("fav".into())
            ]
        );
        assert_eq!(s[2].title, "SNES");
    }

    #[test]
    fn empty_shelves_are_left_out() {
        let s = shelves(Sources {
            now_playing: vec![],
            backlog: vec![],
            added: games(1..2),
            consoles: vec![(console(7, "SNES"), vec![])],
            ..Sources::default()
        });
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].kind, ShelfKind::Added);
    }

    #[test]
    fn a_long_shelf_stops_at_the_cap_and_offers_more() {
        let s = shelves(Sources {
            now_playing: vec![],
            backlog: vec![],
            consoles: vec![(console(7, "SNES"), games(0..45))],
            ..Sources::default()
        });
        assert_eq!(s[0].games.len(), ROW_CAP);
        assert!(s[0].more);
        let short = shelves(Sources {
            now_playing: vec![],
            backlog: vec![],
            consoles: vec![(console(7, "SNES"), games(0..3))],
            ..Sources::default()
        });
        assert!(!short[0].more);
    }

    #[test]
    fn only_personal_collections_get_a_home_shelf() {
        assert!(on_home(CollectionKind::Favorites) && on_home(CollectionKind::Mine));
        assert!(on_home(CollectionKind::Shared) && on_home(CollectionKind::Smart));
        assert!(!on_home(CollectionKind::Genre));
        assert!(!on_home(CollectionKind::Series) && !on_home(CollectionKind::Franchise));
    }

    #[test]
    fn see_all_opens_the_matching_library_view() {
        assert_eq!(ShelfKind::Continue.key(), "recent");
        assert_eq!(ShelfKind::Added.key(), "all");
        assert_eq!(ShelfKind::Console(7).key(), "p:7");
        assert_eq!(ShelfKind::Collection("abc".into()).key(), "abc");
    }

    #[test]
    fn the_page_leads_with_what_the_game_needs_next() {
        let base = PageState {
            downloaded: true,
            busy: false,
            playable: true,
            can_download: true,
            resumable: false,
            looking: false,
        };
        assert_eq!(main_action(base), MainAction::Play);
        let resumable = PageState {
            resumable: true,
            ..base
        };
        assert_eq!(main_action(resumable), MainAction::Resume);
        let remote = PageState {
            downloaded: false,
            ..base
        };
        assert_eq!(main_action(remote), MainAction::Download);
        let busy = PageState {
            busy: true,
            ..remote
        };
        assert_eq!(main_action(busy), MainAction::Downloading);
        let offline = PageState {
            can_download: false,
            ..remote
        };
        assert_eq!(main_action(offline), MainAction::Unavailable);
        let unplayable = PageState {
            playable: false,
            ..remote
        };
        assert_eq!(main_action(unplayable), MainAction::Unavailable);
    }

    #[test]
    fn now_playing_and_backlog_follow_continue_playing() {
        let shelves = shelves(Sources {
            played: games(1..3),
            now_playing: games(3..5),
            backlog: games(5..7),
            added: games(7..9),
            consoles: vec![],
            collections: vec![],
        });
        let kinds: Vec<_> = shelves.iter().map(|s| s.kind.clone()).collect();
        assert_eq!(
            kinds,
            [
                ShelfKind::Continue,
                ShelfKind::NowPlaying,
                ShelfKind::Backlog,
                ShelfKind::Added
            ]
        );
        assert_eq!(shelves[1].kind.key(), "now-playing");
        assert_eq!(shelves[2].kind.key(), "backlog");
    }

    #[test]
    fn an_empty_backlog_has_no_shelf() {
        let shelves = shelves(Sources {
            played: games(1..3),
            now_playing: vec![],
            backlog: vec![],
            added: games(7..9),
            consoles: vec![],
            collections: vec![],
        });
        assert_eq!(shelves.len(), 2);
    }

    #[test]
    fn a_panel_keeps_its_place_until_its_last_row_goes() {
        assert_eq!(panel_focus(1, 3), Some(1));
        assert_eq!(panel_focus(2, 2), Some(1), "the last row was deleted");
        assert_eq!(panel_focus(-1, 2), Some(0));
        assert_eq!(panel_focus(0, 0), None, "nothing left to show");
    }

    #[test]
    fn looking_in_romms_folder_is_not_unavailable() {
        let s = PageState {
            downloaded: false,
            busy: false,
            playable: true,
            can_download: false,
            resumable: false,
            looking: true,
        };
        assert_eq!(main_action(s), MainAction::Looking);
    }

    #[test]
    fn big_picture_mode_returns_to_the_monitor_it_was_on() {
        let names = ["Built-in".to_string(), "LG TV".to_string()];
        assert_eq!(monitor_to_use(Some("LG TV"), &names), Some(1));
        assert_eq!(monitor_to_use(Some("Gone"), &names), None);
        assert_eq!(monitor_to_use(None, &names), None);
    }

    #[test]
    fn shelves_keep_the_focused_game_when_rebuilt() {
        let s = shelves(Sources {
            now_playing: vec![],
            backlog: vec![],
            played: games(1..4),
            added: games(4..9),
            ..Sources::default()
        });
        assert_eq!(find(&s, 6, (1, 2)), Some((1, 2)));
        assert_eq!(find(&s, 2, (1, 0)), Some((0, 1)));
        assert_eq!(find(&s, 99, (1, 3)), None);
    }
}
