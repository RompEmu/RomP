use super::{on_ui, Controller};
use crate::channels::{self, ChannelConflict, Outcome, Session};
use crate::cores::{is_default_core, CoreInfo};
use crate::paths;
use crate::play::CoreIdentity;
use crate::romm::client::{Client, Error};
use crate::romm::types::RomDetail;
use crate::saves::{self, GameSaves, Keep, SramConflict, SramOutcome};
use crate::store::{GameDetail, Store};
use serde::{Deserialize, Serialize};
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
    pub conflict: Conflict,
}

/// What the player is asked about before a game starts.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Conflict {
    /// From the sync servers before RomM 5.5 take, and from a 5.5 channel's first sync.
    Sram(SramConflict),
    Channel(ChannelConflict),
}

/// What a sync came to, whichever sync RomM takes.
#[derive(Debug, PartialEq)]
pub(super) enum Synced {
    Sram(SramOutcome),
    Channel(ChannelConflict),
    /// RomM's save is one this emulator can't use; trying again would find the same.
    Unreadable,
}

impl Synced {
    pub(super) fn conflict(self) -> Option<Conflict> {
        match self {
            Synced::Sram(SramOutcome::Conflict(c)) => Some(Conflict::Sram(c)),
            Synced::Channel(c) => Some(Conflict::Channel(c)),
            _ => None,
        }
    }
}

pub(super) fn from_channel(outcome: Outcome) -> Result<Synced, Error> {
    Ok(match outcome {
        Outcome::InSync => Synced::Sram(SramOutcome::InSync),
        Outcome::Uploaded => Synced::Sram(SramOutcome::Uploaded),
        Outcome::Downloaded => Synced::Sram(SramOutcome::Downloaded { backup: None }),
        Outcome::OldConflict(c) => Synced::Sram(SramOutcome::Conflict(c)),
        Outcome::Conflict(c) => Synced::Channel(c),
        Outcome::Unreadable => Synced::Unreadable,
        Outcome::UnknownFile => return Err(Error::Status(404)),
    })
}

pub(super) fn unreadable_text() -> String {
    tr!("This save can't be read by this emulator")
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
pub(super) fn keeps_retrying(result: &Result<Synced, Error>) -> bool {
    !matches!(result, Err(Error::Unreachable))
}

/// Whether a game stays queued after a sync: a conflict is asked about at the next play.
pub(super) fn stays_queued(result: &Result<Synced, Error>) -> bool {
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

fn when(t: &Option<String>) -> String {
    t.as_deref()
        .and_then(crate::sync::parse_iso)
        .map(|ms| {
            let time = std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms.max(0) as u64);
            crate::sync::iso_utc(time)
                .replace('T', " ")
                .replace("+00:00", " UTC")
        })
        .unwrap_or_else(|| tr!("unknown"))
}

pub(super) fn conflict_text(conflict: &SramConflict) -> String {
    tr!(
        "This computer: {0}. Server: {1}. The one you don't choose is kept as a backup.",
        when(&conflict.local_updated_at),
        when(&conflict.server_updated_at)
    )
}

pub(super) fn slot_choice_status() -> String {
    tr!("Two save states share a slot. Next time you play, you can choose which one to move.")
}

fn rename_text(number: usize, free: usize, conflict: &ChannelConflict) -> String {
    let move_to = if free < saves::STATE_SLOTS.len() - 1 {
        tr!(
            "The other state will move to Slot {0} in RomP (slot {1} on RomM).",
            free + 1,
            free
        )
    } else {
        tr!("The other state will move to slot {0} on RomM. You can find it there, outside RomP's five slots.", free)
    };
    let names = if conflict.local_at.is_some() || conflict.server_at.is_some() {
        tr!(
            "RomP's slot-{0} ({1}) and RomM slot {2} ({3}) hold different states.",
            number,
            when(&conflict.local_at),
            number - 1,
            when(&conflict.server_at)
        )
    } else {
        tr!(
            "RomP's old slot-{0} and RomM slot {1} hold different states.",
            number,
            number - 1
        )
    };
    format!("{names} {move_to}")
}

pub(super) fn channel_conflict_text(conflict: &ChannelConflict) -> String {
    if let Some(pair) = conflict.renames.as_ref().and_then(|r| r.next()) {
        return rename_text(pair.number, pair.free, conflict);
    }
    let text = tr!(
        "This computer: {0}. Server: {1}. The one you don't choose stays in this game's history.",
        when(&conflict.local_at),
        when(&conflict.server_at)
    );
    if conflict.hardcore {
        tr!(
            "The save on the server was made in hardcore mode. {0}",
            text
        )
    } else {
        text
    }
}

fn prompt_text(conflict: &Conflict) -> String {
    match conflict {
        Conflict::Sram(c) => conflict_text(c),
        Conflict::Channel(c) => channel_conflict_text(c),
    }
}

/// What a game's page says once the sync after playing it is done.
pub(super) fn after_play_status(id: i64, result: Result<Synced, Error>) -> String {
    match result {
        Ok(Synced::Channel(c)) if c.renames.is_some() => slot_choice_status(),
        Ok(Synced::Sram(SramOutcome::Conflict(_)) | Synced::Channel(_)) => {
            tr!("The save here and the one on RomM differ. You'll be asked which to keep next time you play.")
        }
        Ok(Synced::Unreadable) => unreadable_text(),
        Ok(Synced::Sram(_)) => tr!("In-game save and save states synced."),
        Err(e) if retry_later(&e) => {
            tracing::info!("syncing saves for {id} again later: {e}");
            tr!("Saves will sync when the server is reachable.")
        }
        Err(e) => {
            tracing::warn!("syncing saves for {id}: {e}");
            tr!("Couldn't sync saves: {e}.", e)
        }
    }
}

/// Whether RomM syncs saves by channel, from its heartbeat; None when it can't be asked.
pub(super) async fn channels_on(client: &Client) -> Option<bool> {
    match client.heartbeat().await {
        Ok(heartbeat) => Some(heartbeat.save_sync.is_some()),
        Err(e) => {
            tracing::info!("asking RomM which save sync it takes: {e}");
            None
        }
    }
}

/// The file of a game RomM keys its channels to, as its detail last said.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct ChannelFile {
    pub id: i64,
    pub name: Option<String>,
}

fn channel_file_key(rom_id: i64) -> String {
    format!("channel_file:{rom_id}")
}

pub(super) fn channel_file(store: &Store, rom_id: i64) -> Option<ChannelFile> {
    serde_json::from_str(&store.get(&channel_file_key(rom_id))?).ok()
}

/// Written on each read of the game's detail: a page's achievements or first file list, a play
/// with achievements, a sync with no entry or whose file RomM no longer knows. Nothing else
/// RomM sends names the file.
pub(super) fn remember_channel_file(store: &Mutex<Store>, rom: &RomDetail) {
    let key = channel_file_key(rom.id);
    let store = store.lock().unwrap();
    let Some(id) = rom.channel_file_id else {
        return store.remove(&key);
    };
    let file = ChannelFile {
        id,
        name: rom
            .files
            .iter()
            .find(|f| f.id == id)
            .map(|f| f.file_name.clone()),
    };
    if let Ok(json) = serde_json::to_string(&file) {
        store.set(&key, &json);
    }
}

/// `game` with its channel file, read from RomM when no page of the game was ever opened.
pub(super) async fn with_channel_file(
    client: &Client,
    store: &Mutex<Store>,
    game: &GameSaves,
) -> Result<GameSaves, Error> {
    let mut game = game.clone();
    if game.channel_file_id.is_none() {
        remember_channel_file(store, &client.rom_detail(game.rom_id).await?);
        if let Some(file) = channel_file(&store.lock().unwrap(), game.rom_id) {
            game.channel_file_id = Some(file.id);
            game.channel_file_name = file.name;
        }
    }
    Ok(game)
}

/// Runs `run` on `game` with its channel file, and once more if RomM knows no file by that id
/// but the game's detail now names another, as after RomM rescanned the game.
pub(super) async fn on_channel_file<E, F, Fut>(
    client: &Client,
    store: &Mutex<Store>,
    game: &GameSaves,
    run: F,
) -> Result<Outcome, E>
where
    E: From<Error>,
    F: Fn(GameSaves) -> Fut,
    Fut: std::future::Future<Output = Result<Outcome, E>>,
{
    let mut game = with_channel_file(client, store, game).await?;
    let outcome = run(game.clone()).await?;
    if outcome != Outcome::UnknownFile {
        return Ok(outcome);
    }
    remember_channel_file(store, &client.rom_detail(game.rom_id).await?);
    let file = channel_file(&store.lock().unwrap(), game.rom_id);
    if file.as_ref().map(|f| f.id) == game.channel_file_id {
        return Ok(outcome);
    }
    game.channel_file_id = file.as_ref().map(|f| f.id);
    game.channel_file_name = file.and_then(|f| f.name);
    run(game).await
}

async fn channel_sync(
    client: &Client,
    store: &Mutex<Store>,
    device_id: &str,
    game: &GameSaves,
    session: Session<'_>,
) -> Result<Synced, Error> {
    let outcome = on_channel_file(client, store, game, |game| async move {
        channels::sync_channel(client, store, device_id, &game, session).await
    })
    .await?;
    from_channel(outcome)
}

async fn answer_conflict(
    client: &Client,
    store: &Mutex<Store>,
    device_id: &str,
    game: &GameSaves,
    channels: bool,
    conflict: &Conflict,
    keep: Keep,
) -> Result<Synced, Error> {
    let version = store.lock().unwrap().get(&version_key(game));
    let session = Session {
        hardcore: false,
        core_version: version.as_deref(),
    };
    match conflict {
        Conflict::Sram(conflict) => {
            let outcome = saves::resolve_sram(client, device_id, game, conflict, keep).await?;
            saves::remember_outcome(store, game, &outcome);
            // On first sync the old save routes can ask before we even see the
            // channel. Finish checking its slots before starting the game.
            if channels {
                channel_sync(client, store, device_id, game, session).await
            } else {
                Ok(Synced::Sram(outcome))
            }
        }
        Conflict::Channel(conflict) => {
            let outcome = on_channel_file(client, store, game, |game| async move {
                channels::resolve_channel(client, store, device_id, &game, session, conflict, keep)
                    .await
            })
            .await?;
            from_channel(outcome)
        }
    }
}

/// The default emulator's key is the one RomP used before a platform had a second emulator.
pub(super) fn version_key(game: &GameSaves) -> String {
    match &game.states_core {
        Some(core) => format!("core_version:{}:{core}", game.rom_id),
        None => format!("core_version:{}", game.rom_id),
    }
}

/// `channels` is whether RomM takes channels, None until its heartbeat says.
pub(super) async fn sync_game(
    client: &Client,
    store: &Mutex<Store>,
    device_id: &str,
    game: &GameSaves,
    channels: Option<bool>,
    session: Session<'_>,
) -> Result<Synced, Error> {
    match channels {
        None => Err(Error::Unreachable),
        Some(true) => channel_sync(client, store, device_id, game, session).await,
        Some(false) => old_sync(client, store, device_id, game, session.core_version)
            .await
            .map(Synced::Sram),
    }
}

async fn old_sync(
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

/// One game of the queue: synced, and off the queue unless trying again may help. A queued
/// sync has no play session behind it.
pub(super) async fn sync_queued(
    client: &Client,
    store: &Mutex<Store>,
    device_id: &str,
    game: &GameSaves,
    channels: Option<bool>,
    core_version: Option<&str>,
) -> Result<Synced, Error> {
    let session = Session {
        hardcore: false,
        core_version,
    };
    let result = sync_game(client, store, device_id, game, channels, session).await;
    if !stays_queued(&result) {
        store.lock().unwrap().remove_pending(game.rom_id);
    }
    result
}

/// Whether RomM takes channels: as already known, or asked now. None only when RomM could not
/// say, which the sync that needed it treats as RomM out of reach.
pub(super) async fn known_or_ask(client: &Client, known: Option<bool>) -> Option<bool> {
    match known {
        Some(known) => Some(known),
        None => channels_on(client).await,
    }
}

/// The sync before a game starts, with what RomM said of channels if it was asked. Before
/// RomM 5.5 it is the in-game save's alone.
pub(super) async fn sync_before_play(
    client: &Client,
    store: &Mutex<Store>,
    device_id: &str,
    game: &GameSaves,
    known: Option<bool>,
    core_version: Option<&str>,
) -> (Option<bool>, Result<Synced, Error>) {
    let channels = known_or_ask(client, known).await;
    let result = match channels {
        None => Err(Error::Unreachable),
        Some(channels) => before_play(client, store, device_id, game, channels, core_version).await,
    };
    (channels, result)
}

async fn before_play(
    client: &Client,
    store: &Mutex<Store>,
    device_id: &str,
    game: &GameSaves,
    channels: bool,
    core_version: Option<&str>,
) -> Result<Synced, Error> {
    if channels {
        let session = Session {
            hardcore: false,
            core_version,
        };
        return channel_sync(client, store, device_id, game, session).await;
    }
    let last = store
        .lock()
        .unwrap()
        .in_game_save_record(game.rom_id, game.record_variant());
    let result = saves::sync_sram(client, device_id, game, last.as_ref()).await;
    if let Ok(outcome) = &result {
        saves::remember_outcome(store, game, outcome);
    }
    result.map(Synced::Sram)
}

/// The sync after a game closes. `version` is the one the emulator reported this session.
pub(super) async fn sync_after_play(
    client: &Client,
    store: &Mutex<Store>,
    device_id: &str,
    game: &GameSaves,
    known: Option<bool>,
    hardcore: bool,
    version: Option<String>,
) -> (Option<bool>, Result<Synced, Error>) {
    let channels = known_or_ask(client, known).await;
    let version = match (version, channels) {
        (Some(version), _) => Some(version),
        // A channel sync goes ahead with the version this emulator last reported.
        (None, Some(true)) => store.lock().unwrap().get(&version_key(game)),
        (None, _) => None,
    };
    let session = Session {
        hardcore,
        core_version: version.as_deref(),
    };
    let result = sync_game(client, store, device_id, game, channels, session).await;
    (channels, result)
}

/// How the sync after deleting a state runs beside the game's other syncs.
#[derive(Debug, PartialEq)]
pub(super) enum DeleteSync {
    /// The older server's, which sends only the deletion, or none at all without a device.
    Free,
    /// RomM 5.5's, a whole sync of the game, which launches, restores and quitting wait for.
    Guarded,
    /// Left to the queue, as the game is syncing already and two syncs of it must not overlap.
    Queued,
}

/// `known` is whether RomM takes channels; unknown counts as yes, as the sync may learn it.
pub(super) fn delete_sync(known: Option<bool>, has_device: bool, syncing: bool) -> DeleteSync {
    match (known, has_device) {
        (Some(false), _) | (_, false) => DeleteSync::Free,
        _ if syncing => DeleteSync::Queued,
        _ => DeleteSync::Guarded,
    }
}

/// Sends a state deleted here to RomM: on 5.5 as a snapshot whose bank lacks it, before that
/// as the states sync, which needs the emulator's version.
pub(super) async fn sync_after_delete(
    client: &Client,
    store: &Mutex<Store>,
    device_id: Option<&str>,
    game: &GameSaves,
    known: Option<bool>,
    core_version: Option<&str>,
) -> (Option<bool>, Result<(), Error>) {
    if known.is_none() && device_id.is_none() && core_version.is_none() {
        // Neither sync could run, so RomM is not asked.
        return (None, Ok(()));
    }
    let channels = known_or_ask(client, known).await;
    let result = match (channels, device_id, core_version) {
        (None, _, _) => Err(Error::Unreachable),
        (Some(true), Some(device_id), _) => {
            let session = Session {
                hardcore: false,
                core_version,
            };
            channel_sync(client, store, device_id, game, session)
                .await
                .map(|_| ())
        }
        (Some(false), _, Some(_)) => saves::sync_states(client, store, game, device_id)
            .await
            .map(|_| ()),
        _ => Ok(()),
    };
    (channels, result)
}

fn selected_saves(
    store: &Store,
    detail: &GameDetail,
    core: &'static CoreInfo,
    base: PathBuf,
    allow_channels: bool,
) -> GameSaves {
    let mut variant = store
        .chosen_file(detail.id)
        .map(|file| crate::saves::variant_of(&file));
    let mut base_dir = base;
    let mut playthrough = None;
    let mut patched = false;
    if variant.is_none() && allow_channels {
        if let Some(patch) = super::patches::selected(store, detail.id) {
            patched = true;
            base_dir = base_dir.join("patches");
            variant = Some(patch.save_label());
        } else if let Some(id) = store.get(&super::playthroughs::key(detail.id, core.id)) {
            base_dir = base_dir.join("playthroughs");
            variant = Some(format!("channel-{:016x}", paths::fnv1a(id.as_bytes())));
            playthrough = Some(id);
        }
    }
    let mut game = saves_for(
        detail,
        core,
        base_dir,
        variant,
        channel_file(store, detail.id),
    );
    game.patched = patched;
    game.playthrough = playthrough;
    game
}

fn saves_for(
    detail: &GameDetail,
    core: &'static CoreInfo,
    base: PathBuf,
    variant: Option<String>,
    channel_file: Option<ChannelFile>,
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
        patched: false,
        playthrough: None,
        variant,
        states_core: (!is_default_core(&detail.platform_slug, core.id))
            .then(|| core.id.to_string()),
        state_base: crate::saves::state_base(detail.local_path.as_deref(), &detail.title),
        channel_file_id: channel_file.as_ref().map(|f| f.id),
        channel_file_name: channel_file.and_then(|f| f.name),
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
        let base = paths::game_save_dir(&paths::data_dir(), &self.server(), detail.id);
        selected_saves(
            &self.shared.store.lock().unwrap(),
            detail,
            core,
            base,
            self.channels.get() != Some(false),
        )
    }

    /// Asks RomM which save sync it takes, once a session, then syncs what waits for that.
    pub(super) fn learn_channels(&self) {
        if self.channels.get().is_some() || self.asking_channels.replace(true) {
            return;
        }
        let client = self.client.borrow().clone();
        let Some(client) = client.filter(|_| !self.offline.get()) else {
            return self.asking_channels.set(false);
        };
        self.shared.rt.spawn(async move {
            let known = channels_on(&client).await;
            let base = client.base().clone();
            on_ui(move |c| {
                c.asking_channels.set(false);
                if !c.heard_channels(&base, known) {
                    return c.learn_channels();
                }
                if known.is_some() {
                    c.sync_pending();
                }
            });
        });
    }

    /// Keeps whether `base` takes channels, unless RomP moved to another server while it was
    /// asked, as the answer would be the old server's. Returns whether `base` is still current.
    pub(super) fn heard_channels(&self, base: &url::Url, known: Option<bool>) -> bool {
        let same = self
            .client
            .borrow()
            .as_ref()
            .is_some_and(|now| now.base() == base);
        if same && known.is_some() {
            self.channels.set(known);
        }
        same
    }

    pub(super) fn clear_conflict(&self) {
        if self.pending_launch.borrow_mut().take().is_some() {
            self.finish_preparing();
        }
        if let Some(ui) = self.ui() {
            ui.set_save_conflict(false);
        }
    }

    pub(super) fn show_conflict(&self, pending: PendingLaunch) {
        if let Some(ui) = self.ui() {
            let slot = match &pending.conflict {
                Conflict::Channel(c) => c.renames.as_ref().and_then(|r| r.next()),
                Conflict::Sram(_) => None,
            };
            ui.set_rename_slot(slot.map_or(0, |pair| pair.number as i32));
            ui.set_conflict_text(prompt_text(&pending.conflict).into());
            ui.set_save_conflict(true);
            ui.set_game_status("".into());
        }
        *self.pending_launch.borrow_mut() = Some(pending);
    }

    pub(super) fn keep_save(&self, keep: Keep) {
        let Some(pending) = self.pending_launch.borrow_mut().take() else {
            return;
        };
        if self.visible_game_id() != Some(pending.detail.id) {
            self.clear_conflict();
            return self.finish_preparing();
        }
        let game = self.game_saves_for(&pending.detail, pending.core);
        let (Some(client), Some(device)) = (self.client.borrow().clone(), self.sync_device())
        else {
            self.finish_preparing();
            if let Some(ui) = self.ui() {
                ui.set_save_conflict(false);
            }
            return;
        };
        if let Some(ui) = self.ui() {
            ui.set_save_conflict(false);
            ui.set_game_status(tr!("Syncing your save…").into());
        }
        let store = self.shared.store.clone();
        let channels = self.channels.get() == Some(true);
        self.shared.rt.spawn(async move {
            let result = answer_conflict(
                &client,
                &store,
                &device,
                &game,
                channels,
                &pending.conflict,
                keep,
            )
            .await;
            on_ui(move |c| {
                if c.visible_game_id() != Some(pending.detail.id) {
                    return c.finish_preparing();
                }
                match result {
                    Err(e) => {
                        c.finish_preparing();
                        let text = if matches!(e, Error::Conflict) {
                            tr!("Your saves changed. Press Play to check them again.")
                        } else {
                            tr!("Couldn't sync saves: {e}.", e)
                        };
                        return c.game_status(pending.detail.id, text);
                    }
                    Ok(Synced::Unreadable) => {
                        c.game_status(pending.detail.id, unreadable_text());
                    }
                    Ok(other) => {
                        if let Some(next) = other.conflict() {
                            return c.show_conflict(PendingLaunch {
                                conflict: next,
                                ..pending
                            });
                        }
                    }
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
        hardcore: bool,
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
        let known = self.channels.get();
        let version = identity.map(|(_, v)| v);
        let id = detail.id;
        store.lock().unwrap().add_pending(id);
        self.syncing_game.set(Some(id));
        let token = self.syncs.borrow_mut().begin(id, detail.title.clone());
        self.shared.rt.spawn(async move {
            let (channels, result) =
                sync_after_play(&client, &store, &device, &game, known, hardcore, version).await;
            let base = client.base().clone();
            on_ui(move |c| {
                c.heard_channels(&base, channels);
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

    fn after_play_synced(&self, id: i64, result: Result<Synced, Error>) {
        self.syncing_game.set(None);
        if !stays_queued(&result) {
            self.shared.store.lock().unwrap().remove_pending(id);
        }
        self.game_status(id, after_play_status(id, result));
        if let Some(detail) = self.current_game().filter(|d| d.id == id) {
            self.show_save_slots(&detail);
        }
        self.retry_after_close();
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
        let Some(channels) = self.channels.get() else {
            return self.learn_channels();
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
                let result = sync_queued(
                    &client,
                    &store,
                    &device,
                    &game,
                    Some(channels),
                    version.as_deref(),
                )
                .await;
                let id = game.rom_id;
                if let Err(e) = &result {
                    tracing::warn!("pending save sync for {id}: {e}");
                }
                let go_on = keeps_retrying(&result);
                let unreadable = matches!(result, Ok(Synced::Unreadable));
                let failed = result
                    .as_ref()
                    .err()
                    .filter(|e| !retry_later(e))
                    .map(ToString::to_string);
                on_ui(move |c| {
                    if let Some(e) = failed {
                        c.game_status(id, tr!("Couldn't sync saves: {e}.", e));
                    }
                    if unreadable {
                        c.game_status(id, unreadable_text());
                    }
                    if let Some(detail) = c.current_game().filter(|d| d.id == id) {
                        c.show_history(&detail);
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
        assert!(keeps_retrying(&Ok(Synced::Sram(SramOutcome::Uploaded))));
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
    fn only_a_channel_sync_after_a_delete_waits_for_the_games_other_syncs() {
        use DeleteSync::*;
        for (known, device, syncing, expected) in [
            (Some(true), true, false, Guarded),
            (Some(true), true, true, Queued),
            (None, true, false, Guarded),
            (None, true, true, Queued),
            (Some(false), true, false, Free),
            (Some(false), true, true, Free),
            (Some(true), false, true, Free),
            (None, false, true, Free),
        ] {
            assert_eq!(
                delete_sync(known, device, syncing),
                expected,
                "{known:?} {device} {syncing}"
            );
        }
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
        assert!(!stays_queued(&Ok(Synced::Sram(SramOutcome::Uploaded))));
        assert!(!stays_queued(&Ok(Synced::Sram(SramOutcome::Conflict(
            conflict
        )))));
        assert!(!stays_queued(&Ok(Synced::Unreadable)));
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
            patched: false,
            playthrough: None,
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

    #[test]
    fn playthroughs_keep_their_files_and_sync_records_apart() {
        let store = Store::open_in_memory().unwrap();
        let detail = psx_detail();
        let core = crate::cores::core_for_platform_with("psx", Some("swanstation")).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let saves = |allowed| selected_saves(&store, &detail, core, dir.path().into(), allowed);
        let original = saves(true);
        for id in ["first", "randomizer"] {
            store.set(&super::super::playthroughs::key(detail.id, core.id), id);
            let chosen = saves(true);
            assert_eq!(chosen.playthrough.as_deref(), Some(id));
            assert_ne!(chosen.record_variant(), original.record_variant());
            assert_ne!(chosen.dir, original.dir);
            crate::saves::make_save_folder(&chosen).unwrap();
            assert!(!chosen.sram_path().exists());
            std::fs::write(chosen.sram_path(), id).unwrap();
        }
        store.set(
            &super::super::playthroughs::key(detail.id, core.id),
            "first",
        );
        assert_eq!(std::fs::read(saves(true).sram_path()).unwrap(), b"first");
        assert_eq!(saves(false).dir, original.dir);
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
            server_file: crate::romm::types::ServerFile::Present,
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
        let beetle = saves_for(
            &psx_detail(),
            core("mednafen_psx_hw"),
            base.into(),
            None,
            None,
        );
        assert_eq!(beetle.emulator, "mednafen_psx_hw");
        assert_eq!(beetle.states_dir(), base);
        assert_eq!(version_key(&beetle), "core_version:7");
        let swan = saves_for(&psx_detail(), core("swanstation"), base.into(), None, None);
        assert_eq!(swan.emulator, "swanstation");
        assert_eq!(swan.states_dir(), base.join("swanstation"));
        assert_eq!(version_key(&swan), "core_version:7:swanstation");
        let disc = saves_for(
            &psx_detail(),
            core("swanstation"),
            base.into(),
            Some("Disc 2".into()),
            None,
        );
        assert_eq!(
            disc.states_dir(),
            base.join(saves::VARIANTS)
                .join("Disc 2")
                .join("swanstation")
        );
    }

    #[test]
    fn rename_prompt_distinguishes_a_free_romp_slot_from_a_server_only_slot() {
        let mut conflict = ChannelConflict {
            snapshot_id: None,
            local: None,
            renames: None,
            hardcore: false,
            local_at: None,
            server_at: None,
        };
        let text = rename_text(1, 2, &conflict);
        assert!(text.contains("slot-1 and RomM slot 0"), "{text}");
        assert!(text.contains("Slot 3 in RomP (slot 2 on RomM)"), "{text}");
        conflict.local_at = Some("2026-09-26T10:00:00+00:00".into());
        let text = rename_text(5, 6, &conflict);
        assert!(text.contains("slot-5 (2026-09-26 10:00:00 UTC)"), "{text}");
        assert!(text.contains("slot 6 on RomM"), "{text}");
        assert!(text.contains("outside RomP"), "{text}");
    }

    #[test]
    fn the_conflict_text_says_the_other_stays_in_history() {
        let text = channel_conflict_text(&ChannelConflict {
            snapshot_id: None,
            local: None,
            renames: None,
            hardcore: false,
            server_at: Some("2026-09-26T10:00:00+00:00".into()),
            local_at: None,
        });
        assert_eq!(
            text,
            "This computer: unknown. Server: 2026-09-26 10:00:00 UTC. The one you don't choose stays in this game's history."
        );
        let old = conflict_text(&SramConflict {
            save_id: Some(1),
            server_updated_at: None,
            local_updated_at: None,
        });
        assert!(old.ends_with("The one you don't choose is kept as a backup."));
    }

    #[test]
    fn a_hardcore_conflict_says_so() {
        let text = channel_conflict_text(&ChannelConflict {
            snapshot_id: None,
            local: None,
            renames: None,
            hardcore: true,
            server_at: None,
            local_at: Some("2026-09-26T10:00:00+00:00".into()),
        });
        assert_eq!(
            text,
            "The save on the server was made in hardcore mode. This computer: 2026-09-26 10:00:00 UTC. Server: unknown. The one you don't choose stays in this game's history."
        );
    }

    mod with_romm {
        use super::*;
        use crate::channels::Session;
        use crate::romm::client::tests::base_of;
        use crate::saves::{md5_hex, SRAM_FILE};
        use crate::store::ChannelRecord;
        use serde_json::{json, Value};
        use std::collections::BTreeMap;
        use std::path::Path;
        use wiremock::matchers::{method, path, query_param};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        const AT: &str = "2026-12-07T10:00:00+00:00";

        fn game(dir: &Path, core: &str, channel_file_id: Option<i64>) -> GameSaves {
            GameSaves {
                rom_id: 5,
                dir: dir.to_path_buf(),
                title: "Zelda".into(),
                emulator: core.into(),
                save_file: SRAM_FILE.into(),
                save_emulator: core.into(),
                patched: false,
                playthrough: None,
                variant: None,
                states_core: None,
                state_base: "Zelda".into(),
                channel_file_id,
                channel_file_name: None,
                platform_slug: "nes".into(),
            }
        }

        fn client(server: &MockServer) -> Client {
            Client::new(base_of(server, "/")).with_token("t".into())
        }

        fn store() -> Mutex<Store> {
            Mutex::new(Store::open_in_memory().unwrap())
        }

        fn h(bytes: &[u8]) -> String {
            md5_hex(bytes)
        }

        fn put(dir: &Path, name: &str, bytes: &[u8]) {
            std::fs::write(dir.join(name), bytes).unwrap();
        }

        async fn heartbeat(server: &MockServer, save_sync: bool) {
            let mut body = json!({"SYSTEM": {"VERSION": "5.5.0"}});
            if save_sync {
                body["SAVE_SYNC"] = json!({"SNAPSHOT_RETENTION": 10});
            } else {
                body["SYSTEM"]["VERSION"] = json!("5.4.0");
            }
            Mock::given(method("GET"))
                .and(path("/api/heartbeat"))
                .respond_with(ResponseTemplate::new(200).set_body_json(body))
                .mount(server)
                .await;
        }

        fn snap(id: i64, core: &str, save: &[u8], states: &[(&str, &[u8])]) -> Value {
            let bank: serde_json::Map<String, Value> = states
                .iter()
                .enumerate()
                .map(|(i, (slot, bytes))| {
                    (
                        slot.to_string(),
                        json!({"id": 100 + i, "content_hash": h(bytes),
                               "download_path": format!("/api/dl/{}", h(bytes)),
                               "screenshot": null}),
                    )
                })
                .collect();
            json!({
                "id": id, "kind": "channel", "parent_snapshot_id": null,
                "channel_id": "c1", "device": null, "is_hardcore": false, "is_pinned": false,
                "created_at": AT,
                "save": {"id": 50, "content_hash": h(save), "shape": "SINGLE",
                    "format": "native", "emulator": core, "core": core,
                    "download_path": format!("/api/dl/{}", h(save))},
                "states": if bank.is_empty() { json!({}) } else { json!({core: bank}) },
            })
        }

        async fn listed(server: &MockServer, current: Value) {
            Mock::given(method("GET"))
                .and(path("/api/channels"))
                .and(query_param("rom_file_id", "7"))
                .and(query_param("device_id", "dev"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!([{
                    "id": "c1", "label": "default", "is_own": true, "is_hardcore": false,
                    "rom_file_id": 7, "created_at": AT, "current": current
                }])))
                .mount(server)
                .await;
        }

        fn held(store: &Mutex<Store>, core: &str, save: &[u8], states: &[(&str, &[u8])]) {
            let record = ChannelRecord {
                channel_id: "c1".into(),
                held_snapshot_id: Some(3),
                held_save_hash: Some(h(save)),
                local_save_hash: Some(h(save)),
                states: BTreeMap::from([(
                    core.to_string(),
                    states.iter().map(|(s, b)| (s.to_string(), h(b))).collect(),
                )]),
                adopted: true,
            };
            store
                .lock()
                .unwrap()
                .set_channel_record(5, "", core, &record);
        }

        async fn paths(server: &MockServer) -> Vec<String> {
            server
                .received_requests()
                .await
                .unwrap()
                .iter()
                .map(|r| r.url.path().to_string())
                .collect()
        }

        fn rom_detail(channel_file_id: Option<i64>) -> RomDetail {
            serde_json::from_value(json!({
                "id": 5, "platform_slug": "nes", "fs_name": "Zelda", "fs_path": "roms/nes",
                "has_multiple_files": true,
                "files": [
                    {"id": 6, "file_name": "Zelda (Hack).nes", "file_path": "roms/nes/Zelda",
                     "file_size_bytes": 1, "sha1_hash": null},
                    {"id": 7, "file_name": "Zelda.nes", "file_path": "roms/nes/Zelda",
                     "file_size_bytes": 1, "sha1_hash": null}
                ],
                "channel_file_id": channel_file_id
            }))
            .unwrap()
        }

        fn session(core_version: Option<&str>) -> Session<'_> {
            Session {
                hardcore: false,
                core_version,
            }
        }

        #[tokio::test]
        async fn an_older_server_never_sees_a_channel_request() {
            let server = MockServer::start().await;
            heartbeat(&server, false).await;
            Mock::given(method("GET"))
                .and(path("/api/saves"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(path("/api/states"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
                .mount(&server)
                .await;
            let client = client(&server);
            let channels = channels_on(&client).await;
            assert_eq!(channels, Some(false));
            let dir = tempfile::tempdir().unwrap();
            let store = store();
            store.lock().unwrap().add_pending(5);
            let game = game(dir.path(), "nestopia", None);
            let result =
                sync_game(&client, &store, "dev", &game, channels, session(Some("1"))).await;
            assert_eq!(result.unwrap(), Synced::Sram(SramOutcome::InSync));
            let result = sync_queued(&client, &store, "dev", &game, channels, Some("1")).await;
            assert_eq!(result.unwrap(), Synced::Sram(SramOutcome::InSync));
            assert!(store.lock().unwrap().pending().is_empty());
            for known in [None, Some(false)] {
                let (asked, result) =
                    sync_before_play(&client, &store, "dev", &game, known, Some("1")).await;
                assert_eq!(asked, Some(false));
                assert_eq!(result.unwrap(), Synced::Sram(SramOutcome::InSync));
                let (asked, result) =
                    sync_after_delete(&client, &store, Some("dev"), &game, known, Some("1")).await;
                assert_eq!(asked, Some(false));
                result.unwrap();
            }
            let mut wrong = paths(&server).await.into_iter().filter(|p| {
                p.starts_with("/api/channels")
                    || p.starts_with("/api/snapshots")
                    || p.starts_with("/api/roms")
            });
            assert_eq!(wrong.next(), None);
            assert!(paths(&server).await.contains(&"/api/states".to_string()));
        }

        #[tokio::test]
        async fn an_in_game_save_answer_still_checks_for_slot_choices_on_snapshot_servers() {
            for channels in [true, false] {
                let server = MockServer::start().await;
                let saved = json!({"id": 20, "rom_id": 5, "file_name": "Zelda.srm", "slot": "autosave",
                    "updated_at": AT, "content_hash": h(b"S"), "emulator": "nestopia"});
                Mock::given(method("POST"))
                    .and(path("/api/saves"))
                    .respond_with(ResponseTemplate::new(200).set_body_json(&saved))
                    .expect(1)
                    .mount(&server)
                    .await;
                if channels {
                    Mock::given(method("GET"))
                        .and(path("/api/saves"))
                        .respond_with(ResponseTemplate::new(200).set_body_json(json!([saved])))
                        .mount(&server)
                        .await;
                    listed(
                        &server,
                        snap(4, "nestopia", b"S", &[("slot-1", b"A"), ("0", b"B")]),
                    )
                    .await;
                }
                let dir = tempfile::tempdir().unwrap();
                put(dir.path(), SRAM_FILE, b"S");
                let game = game(dir.path(), "nestopia", Some(7));
                let conflict = Conflict::Sram(SramConflict {
                    local_updated_at: None,
                    server_updated_at: Some(AT.into()),
                    save_id: Some(19),
                });
                let result = answer_conflict(
                    &client(&server),
                    &store(),
                    "dev",
                    &game,
                    channels,
                    &conflict,
                    Keep::Local,
                )
                .await
                .unwrap();
                if channels {
                    assert!(matches!(result, Synced::Channel(c) if c.renames.is_some()));
                } else {
                    assert_eq!(result, Synced::Sram(SramOutcome::Uploaded));
                    assert_eq!(paths(&server).await, ["/api/saves"]);
                }
            }
        }

        #[tokio::test]
        async fn a_5_5_server_syncs_by_channel() {
            let server = MockServer::start().await;
            heartbeat(&server, true).await;
            listed(&server, snap(3, "nestopia", b"S", &[("auto", b"A")])).await;
            let client = client(&server);
            let channels = channels_on(&client).await;
            assert_eq!(channels, Some(true));
            let dir = tempfile::tempdir().unwrap();
            put(dir.path(), SRAM_FILE, b"S");
            put(dir.path(), "auto.state", b"A");
            let store = store();
            held(&store, "nestopia", b"S", &[("auto", b"A")]);
            let game = game(dir.path(), "nestopia", Some(7));
            let result = sync_game(&client, &store, "dev", &game, channels, session(None)).await;
            assert_eq!(result.unwrap(), Synced::Sram(SramOutcome::InSync));
            assert_eq!(paths(&server).await, ["/api/heartbeat", "/api/channels"]);
        }

        #[tokio::test]
        async fn an_unknown_flag_is_asked_for_before_the_sync_before_play() {
            let older = MockServer::start().await;
            heartbeat(&older, false).await;
            Mock::given(method("GET"))
                .and(path("/api/saves"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
                .mount(&older)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let store = store();
            let game = game(dir.path(), "nestopia", Some(7));
            let (asked, result) =
                sync_before_play(&client(&older), &store, "dev", &game, None, None).await;
            assert_eq!(asked, Some(false));
            assert_eq!(result.unwrap(), Synced::Sram(SramOutcome::InSync));
            assert_eq!(paths(&older).await, ["/api/heartbeat", "/api/saves"]);

            let newer = MockServer::start().await;
            heartbeat(&newer, true).await;
            listed(&newer, snap(3, "nestopia", b"S", &[])).await;
            put(dir.path(), SRAM_FILE, b"S");
            held(&store, "nestopia", b"S", &[]);
            let (asked, result) =
                sync_before_play(&client(&newer), &store, "dev", &game, None, None).await;
            assert_eq!(asked, Some(true));
            assert_eq!(result.unwrap(), Synced::Sram(SramOutcome::InSync));
            assert_eq!(paths(&newer).await, ["/api/heartbeat", "/api/channels"]);
        }

        #[tokio::test]
        async fn a_failed_heartbeat_syncs_nothing_and_keeps_the_game_queued() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/api/heartbeat"))
                .respond_with(ResponseTemplate::new(503))
                .mount(&server)
                .await;
            let client = client(&server);
            let dir = tempfile::tempdir().unwrap();
            put(dir.path(), SRAM_FILE, b"S");
            let store = store();
            store.lock().unwrap().add_pending(5);
            let game = game(dir.path(), "nestopia", Some(7));
            let (asked, result) = sync_before_play(&client, &store, "dev", &game, None, None).await;
            assert_eq!(asked, None);
            assert!(!asks_before_playing(&result.unwrap_err()));
            let (asked, result) =
                sync_after_play(&client, &store, "dev", &game, None, false, None).await;
            assert_eq!(asked, None);
            assert!(stays_queued(&result), "{result:?}");
            let (asked, result) =
                sync_after_delete(&client, &store, Some("dev"), &game, None, Some("1")).await;
            assert_eq!(asked, None);
            assert!(result.is_err());
            assert_eq!(store.lock().unwrap().pending(), [5]);
            assert!(paths(&server).await.iter().all(|p| p == "/api/heartbeat"));
        }

        #[tokio::test]
        async fn an_unknown_server_keeps_the_game_queued() {
            let server = MockServer::start().await;
            let client = client(&server);
            let dir = tempfile::tempdir().unwrap();
            let store = store();
            store.lock().unwrap().add_pending(5);
            let game = game(dir.path(), "nestopia", Some(7));
            let result = sync_queued(&client, &store, "dev", &game, None, Some("1")).await;
            assert!(matches!(result, Err(Error::Unreachable)), "{result:?}");
            assert!(stays_queued(&result));
            assert_eq!(store.lock().unwrap().pending(), [5]);
            assert!(server.received_requests().await.unwrap().is_empty());
        }

        #[tokio::test]
        async fn a_game_never_opened_fetches_its_detail_before_syncing() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/api/roms/5"))
                .respond_with(ResponseTemplate::new(200).set_body_json(rom_detail_json()))
                .expect(1)
                .mount(&server)
                .await;
            listed(&server, snap(3, "nestopia", b"S", &[])).await;
            let dir = tempfile::tempdir().unwrap();
            put(dir.path(), SRAM_FILE, b"S");
            let store = store();
            held(&store, "nestopia", b"S", &[]);
            let game = game(dir.path(), "nestopia", None);
            let client = client(&server);
            let result = sync_game(&client, &store, "dev", &game, Some(true), session(None)).await;
            assert_eq!(result.unwrap(), Synced::Sram(SramOutcome::InSync));
            assert_eq!(
                channel_file(&store.lock().unwrap(), 5),
                Some(ChannelFile {
                    id: 7,
                    name: Some("Zelda.nes".into())
                })
            );
        }

        async fn unknown_file(server: &MockServer, file: &str) {
            Mock::given(method("GET"))
                .and(path("/api/channels"))
                .and(query_param("rom_file_id", file))
                .respond_with(ResponseTemplate::new(404))
                .mount(server)
                .await;
        }

        fn listed_files(requests: &[wiremock::Request]) -> Vec<String> {
            requests
                .iter()
                .filter(|r| r.url.path() == "/api/channels")
                .filter_map(|r| {
                    r.url
                        .query_pairs()
                        .find(|(k, _)| k == "rom_file_id")
                        .map(|(_, v)| v.to_string())
                })
                .collect()
        }

        #[tokio::test]
        async fn a_file_romm_no_longer_knows_is_read_again_from_the_detail() {
            let server = MockServer::start().await;
            unknown_file(&server, "9").await;
            Mock::given(method("GET"))
                .and(path("/api/roms/5"))
                .respond_with(ResponseTemplate::new(200).set_body_json(rom_detail_json()))
                .expect(1)
                .mount(&server)
                .await;
            listed(&server, snap(3, "nestopia", b"S", &[])).await;
            let dir = tempfile::tempdir().unwrap();
            put(dir.path(), SRAM_FILE, b"S");
            let store = store();
            held(&store, "nestopia", b"S", &[]);
            let game = game(dir.path(), "nestopia", Some(9));
            let client = client(&server);
            let result = sync_game(&client, &store, "dev", &game, Some(true), session(None)).await;
            assert_eq!(result.unwrap(), Synced::Sram(SramOutcome::InSync));
            let requests = server.received_requests().await.unwrap();
            assert_eq!(listed_files(&requests), ["9", "7"]);
            assert_eq!(
                channel_file(&store.lock().unwrap(), 5).map(|f| f.id),
                Some(7)
            );
        }

        #[tokio::test]
        async fn a_file_the_detail_still_names_is_not_tried_again() {
            let server = MockServer::start().await;
            unknown_file(&server, "7").await;
            Mock::given(method("GET"))
                .and(path("/api/roms/5"))
                .respond_with(ResponseTemplate::new(200).set_body_json(rom_detail_json()))
                .expect(1)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            put(dir.path(), SRAM_FILE, b"S");
            let store = store();
            held(&store, "nestopia", b"S", &[]);
            let game = game(dir.path(), "nestopia", Some(7));
            let client = client(&server);
            let result = sync_game(&client, &store, "dev", &game, Some(true), session(None)).await;
            assert!(matches!(result, Err(Error::Status(404))), "{result:?}");
            let requests = server.received_requests().await.unwrap();
            assert_eq!(listed_files(&requests), ["7"]);
        }

        #[tokio::test]
        async fn a_refused_push_never_reads_the_detail_again() {
            let server = MockServer::start().await;
            listed(&server, snap(3, "nestopia", b"S", &[])).await;
            Mock::given(method("POST"))
                .and(path("/api/snapshots"))
                .respond_with(ResponseTemplate::new(404))
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            put(dir.path(), SRAM_FILE, b"S2");
            let store = store();
            held(&store, "nestopia", b"S", &[]);
            let game = game(dir.path(), "nestopia", Some(7));
            let client = client(&server);
            let result = sync_game(&client, &store, "dev", &game, Some(true), session(None)).await;
            assert!(matches!(result, Err(Error::Status(404))), "{result:?}");
            let paths = paths(&server).await;
            assert!(
                !paths.iter().any(|p| p.starts_with("/api/roms")),
                "{paths:?}"
            );
            assert_eq!(
                listed_files(&server.received_requests().await.unwrap()),
                ["7"]
            );
        }

        fn rom_detail_json() -> Value {
            json!({
                "id": 5, "platform_slug": "nes", "fs_name": "Zelda", "fs_path": "roms/nes",
                "has_multiple_files": false,
                "files": [{"id": 7, "file_name": "Zelda.nes", "file_path": "roms/nes",
                           "file_size_bytes": 1, "sha1_hash": null}],
                "channel_file_id": 7
            })
        }

        #[tokio::test]
        async fn an_unreadable_save_leaves_the_queue() {
            // A card core outside a card platform takes RomM's save as it is, and a card of
            // the wrong size is one it can't read.
            const CORE: &str = "mednafen_psx_hw";
            let server = MockServer::start().await;
            listed(&server, snap(4, CORE, b"S1", &[])).await;
            Mock::given(method("GET"))
                .and(path(format!("/api/dl/{}", h(b"S1"))))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(b"S1".to_vec()))
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            put(dir.path(), SRAM_FILE, b"S0");
            let store = store();
            held(&store, CORE, b"S0", &[]);
            store.lock().unwrap().add_pending(5);
            let game = game(dir.path(), CORE, Some(7));
            let result =
                sync_queued(&client(&server), &store, "dev", &game, Some(true), None).await;
            assert_eq!(result.as_ref().unwrap(), &Synced::Unreadable);
            assert!(store.lock().unwrap().pending().is_empty());
            assert_eq!(
                after_play_status(5, result),
                "This save can't be read by this emulator"
            );
            assert_eq!(std::fs::read(dir.path().join(SRAM_FILE)).unwrap(), b"S0");
        }

        #[tokio::test]
        async fn deleting_a_state_on_5_5_pushes_a_bank_without_it() {
            let server = MockServer::start().await;
            listed(
                &server,
                snap(3, "nestopia", b"S", &[("auto", b"A"), ("0", b"B")]),
            )
            .await;
            Mock::given(method("POST"))
                .and(path("/api/snapshots"))
                .respond_with(ResponseTemplate::new(201).set_body_json(snap(
                    4,
                    "nestopia",
                    b"S",
                    &[("auto", b"A")],
                )))
                .expect(1)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            put(dir.path(), SRAM_FILE, b"S");
            put(dir.path(), "auto.state", b"A");
            put(dir.path(), "slot-1.state", b"B");
            let store = store();
            held(
                &store,
                "nestopia",
                b"S",
                &[("auto", b"A"), ("slot-1", b"B")],
            );
            let game = game(dir.path(), "nestopia", Some(7));
            saves::delete_state(&store, &game, "slot-1").unwrap();
            let (_, result) = sync_after_delete(
                &client(&server),
                &store,
                Some("dev"),
                &game,
                Some(true),
                None,
            )
            .await;
            result.unwrap();
            let requests = server.received_requests().await.unwrap();
            let push = requests
                .iter()
                .find(|r| r.method.as_str() == "POST")
                .unwrap();
            let body = String::from_utf8_lossy(&push.body);
            assert!(
                body.contains(&format!("\"auto\":\"{}\"", h(b"A"))),
                "{body}"
            );
            assert!(!body.contains("slot-1"), "{body}");
            assert!(!paths(&server).await.iter().any(|p| p == "/api/states"));
        }

        #[tokio::test]
        async fn a_session_that_ended_in_hardcore_says_so_to_romm() {
            let server = MockServer::start().await;
            listed(&server, snap(3, "nestopia", b"S0", &[("auto", b"A")])).await;
            Mock::given(method("POST"))
                .and(path("/api/snapshots"))
                .respond_with(ResponseTemplate::new(201).set_body_json(snap(
                    4,
                    "nestopia",
                    b"S1",
                    &[],
                )))
                .expect(1)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            put(dir.path(), SRAM_FILE, b"S1");
            put(dir.path(), "auto.state", b"A");
            let store = store();
            held(&store, "nestopia", b"S0", &[("auto", b"A")]);
            let game = game(dir.path(), "nestopia", Some(7));
            let session = Session {
                hardcore: true,
                core_version: None,
            };
            let result =
                sync_game(&client(&server), &store, "dev", &game, Some(true), session).await;
            assert_eq!(result.unwrap(), Synced::Sram(SramOutcome::Uploaded));
            let requests = server.received_requests().await.unwrap();
            let push = requests
                .iter()
                .find(|r| r.method.as_str() == "POST")
                .unwrap();
            let body = String::from_utf8_lossy(&push.body);
            assert!(body.contains("\"is_hardcore\":true"), "{body}");
            assert!(!body.contains("\"auto\""), "{body}");
            assert!(!body.contains(&h(b"A")), "{body}");
        }

        #[test]
        fn the_channel_file_is_remembered_from_a_games_detail() {
            let store = store();
            remember_channel_file(&store, &rom_detail(Some(7)));
            let file = channel_file(&store.lock().unwrap(), 5);
            assert_eq!(
                file,
                Some(ChannelFile {
                    id: 7,
                    name: Some("Zelda.nes".into())
                })
            );
            let core = crate::cores::choices_for_platform("nes").next().unwrap();
            let saves = saves_for(&psx_detail(), core, "games/5".into(), None, file);
            assert_eq!(saves.channel_file_id, Some(7));
            assert_eq!(saves.channel_file_name.as_deref(), Some("Zelda.nes"));
            remember_channel_file(&store, &rom_detail(None));
            assert_eq!(channel_file(&store.lock().unwrap(), 5), None);
        }
    }
}
