mod slot_names;

use crate::romm::client::{Client, Error};
use crate::romm::snapshots::{
    Channel, Manifest, ManifestSave, Part, Pushed, Snapshot, SnapshotSave,
};
use crate::saves::{card_game, is_card, is_zip, owns, GameSaves, STATE_SLOTS};
use crate::store::{ChannelRecord, Store};
use std::collections::BTreeMap;
use std::sync::Mutex;
use tr::tr;

/// How RomM converts a cut card for one of RomP's card cores. From sigil's layout rows
/// (`src/save_layout.c`), which RomM resolves `core` against in `adapters/services/sigil_restore.py`.
struct CardLayout {
    romp_core: &'static str,
    /// The layout id RomM takes as `core`.
    core: &'static str,
    /// Where, under a save root, that layout keeps the card a merge goes into (`container_path`).
    /// `{stem}` is the channel file's stem (see `channel_stem`). Unset, pcsx2's options give the
    /// card every game shares, which is the same card format as RomP's own.
    container_path: &'static str,
    /// The extension of the single file a conversion answers with when it is the card.
    extension: &'static str,
    /// Options for a conversion with no card here: RomM refuses to convert into a card every game
    /// shares (`SharedContainerRequired`), and these make the layout's card this game's own.
    /// PlayStation's layouts keep a per-game `{stem}.srm` by default.
    own_card: &'static [(&'static str, &'static str)],
}

const PCSX2_OWN_CARD: &[(&str, &str)] = &[("pcsx2_shared_memory_cards", "disabled")];

const CARD_LAYOUTS: [CardLayout; 4] = [
    CardLayout {
        romp_core: "mednafen_psx_hw",
        core: "mednafen_psx_hw",
        container_path: "{stem}.srm",
        extension: "srm",
        own_card: &[],
    },
    CardLayout {
        romp_core: "swanstation",
        core: "swanstation",
        container_path: "{stem}.srm",
        extension: "srm",
        own_card: &[],
    },
    CardLayout {
        romp_core: "pcsx2",
        core: "pcsx2",
        container_path: "Mcd001.ps2",
        extension: "ps2",
        own_card: PCSX2_OWN_CARD,
    },
    CardLayout {
        romp_core: "armsx2",
        core: "pcsx2",
        container_path: "Mcd001.ps2",
        extension: "ps2",
        own_card: PCSX2_OWN_CARD,
    },
];

/// The `{stem}` RomM's layouts name a game's files by: sigil's `sigil_content_stem`
/// (`src/save_unit.c`) of the channel file's name, which RomM passes as the content path
/// (`_content_path` in `handler/snapshots/restore.py`). That is the name after any `#`, `/` or `\`,
/// less its last extension unless the name starts with the dot: `Crash (USA).cue` gives
/// `Crash (USA)`, so the card is `Crash (USA).srm`. Without the name, the file RomP started.
fn channel_stem(game: &GameSaves) -> String {
    let Some(name) = game.channel_file_name.as_deref() else {
        return game.state_base.clone();
    };
    let name = name.rsplit('#').next().unwrap_or(name);
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[..dot].to_string(),
        _ => name.to_string(),
    }
}

/// `SAVE_SLOT_MAX_LENGTH` in RomM's `backend/models/assets.py`; the server refuses longer labels.
const LABEL_MAX_CHARS: usize = 255;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Item {
    Save,
    State(String),
}

#[derive(Debug, Default, PartialEq)]
pub struct Decision {
    pub take: Vec<Item>,
    pub push: Vec<Item>,
    pub conflicts: Vec<Item>,
}

/// One side's content: the save's hash and each of RomP's slots' hashes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Content {
    pub save: Option<String>,
    pub states: BTreeMap<String, String>,
}

fn all_items() -> Vec<Item> {
    std::iter::once(Item::Save)
        .chain(STATE_SLOTS.iter().map(|s| Item::State(s.to_string())))
        .collect()
}

fn value<'a>(content: &'a Content, item: &Item) -> Option<&'a str> {
    match item {
        Item::Save => content.save.as_deref(),
        Item::State(slot) => content.states.get(slot).map(String::as_str),
    }
}

/// Three-way, so an item moves only from the side that changed it since the held snapshot.
/// `held_remote` and `held_local` differ only in the save (clock-only saves).
pub fn decide(
    held_remote: &Content,
    held_local: &Content,
    here: &Content,
    current: &Content,
) -> Decision {
    let mut out = Decision::default();
    for item in all_items() {
        let (mine, theirs) = (value(here, &item), value(current, &item));
        if mine == theirs {
            continue;
        }
        // A save is never sent or taken as a removal: a missing one comes back, a new one goes up.
        if item == Item::Save {
            match (mine, theirs) {
                (None, _) => {
                    out.take.push(item);
                    continue;
                }
                (_, None) => {
                    out.push.push(item);
                    continue;
                }
                _ => {}
            }
        }
        let changed_here = mine != value(held_local, &item);
        let changed_there = theirs != value(held_remote, &item);
        match (changed_here, changed_there) {
            (false, false) => {}
            (false, true) => out.take.push(item),
            (true, false) => out.push.push(item),
            (true, true) => out.conflicts.push(item),
        }
    }
    out
}

/// On first sync a shared manual slot may already hold another player's progress.
/// Only the automatic resume point defaults to this computer's copy.
pub fn decide_adoption(here: &Content, current: &Content) -> Decision {
    let mut out = Decision::default();
    for item in all_items() {
        match (&item, value(here, &item), value(current, &item)) {
            (_, mine, theirs) if mine == theirs => {}
            (_, None, Some(_)) => out.take.push(item),
            (_, Some(_), None) => out.push.push(item),
            (Item::State(slot), _, _) if slot == "auto" => out.push.push(item),
            _ => out.conflicts.push(item),
        }
    }
    out
}

// Local files and sync records stay one-based. Only snapshot keys use RomM's numbering.
const SHARED_SLOTS: [&str; STATE_SLOTS.len()] = ["auto", "0", "1", "2", "3", "4"];

fn shared_slot(local: &str) -> &str {
    STATE_SLOTS
        .iter()
        .position(|&s| s == local)
        .map_or(local, |i| SHARED_SLOTS[i])
}

fn remote_state<'a>(
    snapshot: &'a Snapshot,
    core: &str,
    local: &str,
) -> Option<&'a crate::romm::snapshots::SnapshotState> {
    let bank = snapshot.states.get(core)?;
    // Save history can still contain slots written by earlier RomP releases.
    bank.get(shared_slot(local)).or_else(|| bank.get(local))
}

/// The bank to send for RomP's core: `current`'s slots with RomP's own (`STATE_SLOTS`) replaced by `here`.
pub fn merged_bank(
    current: &BTreeMap<String, String>,
    here: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut bank: BTreeMap<String, String> = current
        .iter()
        .filter(|(slot, _)| {
            !STATE_SLOTS.contains(&slot.as_str()) && !SHARED_SLOTS.contains(&slot.as_str())
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    for slot in STATE_SLOTS {
        if let Some(hash) = here.get(slot) {
            bank.insert(shared_slot(slot).to_string(), hash.clone());
        }
    }
    bank
}

fn cut(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

pub fn channel_label(variant: Option<&str>) -> String {
    cut(variant.unwrap_or("default"), LABEL_MAX_CHARS)
}

pub fn own_line_label(label: &str, save_emulator: &str) -> String {
    let suffix = format!(" (RomP {save_emulator})");
    let room = LABEL_MAX_CHARS.saturating_sub(suffix.chars().count());
    format!("{}{suffix}", cut(label, room))
}

/// Own channels only, matched on label without case; the oldest wins, and the first among equals.
pub fn pick_channel<'a>(channels: &'a [Channel], label: &str) -> Option<&'a Channel> {
    let wanted = label.to_lowercase();
    channels
        .iter()
        .filter(|c| c.is_own && c.label.to_lowercase() == wanted)
        .reduce(|best, c| {
            if c.created_at < best.created_at {
                c
            } else {
                best
            }
        })
}

enum SaveKind<'a> {
    Native,
    MemoryCard,
    NeutralGba { hash: &'a str },
}

fn is_neutral(save: &SnapshotSave) -> bool {
    save.format
        .as_deref()
        .is_some_and(|f| f.eq_ignore_ascii_case("neutral"))
}

/// Decide from the stored save, since a state-only push can carry another client's save.
fn save_kind<'a>(save: &'a SnapshotSave, game: &GameSaves, hardcore: bool) -> Option<SaveKind<'a>> {
    let card = card_game(&game.platform_slug, &game.save_file);
    if is_neutral(save) && !card {
        // Sigil's sync_gba.c stores SINGLE as the chip bytes. A clock makes it MULTI.
        let hash = save.content_hash.as_deref()?;
        return (!hardcore
            && game.platform_slug == "gba"
            && game.emulator == "mgba"
            && game.save_emulator == "mgba"
            && game.save_file == crate::saves::SRAM_FILE
            && !game.patched
            && save.shape.as_deref() == Some("SINGLE")
            && save.emulator.as_deref() == Some("libretro")
            && save.core.as_deref() == Some("mgba")
            && hash.len() == 32
            && hash.bytes().all(|b| b.is_ascii_hexdigit()))
        .then_some(SaveKind::NeutralGba { hash });
    }
    let tag = save.emulator.as_deref().or(save.core.as_deref());
    if tag.is_some() && !owns(&game.save_emulator, tag) {
        return None;
    }
    Some(if card {
        SaveKind::MemoryCard
    } else {
        SaveKind::Native
    })
}

fn can_read(snapshot: &Snapshot, game: &GameSaves, hardcore: bool) -> bool {
    snapshot
        .save
        .as_ref()
        .is_none_or(|save| save_kind(save, game, hardcore || snapshot.is_hardcore).is_some())
}

fn hardcore(channel: &Channel) -> bool {
    channel.is_hardcore || channel.current.as_ref().is_some_and(|s| s.is_hardcore)
}

fn shares_save(channel: &Channel, game: &GameSaves, session_hardcore: bool) -> bool {
    channel
        .current
        .as_ref()
        .is_none_or(|s| can_read(s, game, channel.is_hardcore || session_hardcore))
}

pub fn content_of(snapshot: Option<&Snapshot>, core: &str) -> Content {
    let Some(snapshot) = snapshot else {
        return Content::default();
    };
    let states = STATE_SLOTS
        .into_iter()
        .filter_map(|slot| {
            let state = remote_state(snapshot, core, slot)?;
            Some((
                slot.to_string(),
                state.content_hash.clone().unwrap_or_default(),
            ))
        })
        .collect();
    Content {
        save: snapshot.save.as_ref().and_then(|s| s.content_hash.clone()),
        states,
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Session<'a> {
    pub hardcore: bool,
    pub core_version: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChannelConflict {
    pub snapshot_id: Option<i64>,
    pub local: Option<Box<Content>>,
    pub renames: Option<Box<slot_names::Renames>>,
    pub hardcore: bool,
    pub server_at: Option<String>,
    pub local_at: Option<String>,
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    InSync,
    Uploaded,
    Downloaded,
    Conflict(ChannelConflict),
    Unreadable,
    /// The old sync's save conflict, asked with the old prompt before the channel is touched.
    OldConflict(crate::saves::SramConflict),
    /// RomM knows no file by `channel_file_id`, as when it was kept from another server.
    UnknownFile,
}

/// RomM refuses a part whose bytes do not hash to the manifest's value (`_store_part` in
/// `handler/snapshots/write.py`), and its `compute_content_hash` counts bytes as a zip only when
/// the archive starts at the first byte. An emulator state can end with a zip after data of its
/// own, which `saves::content_hash` would hash as a zip.
fn romm_hash(bytes: &[u8]) -> String {
    if is_zip(bytes) {
        crate::saves::content_hash(bytes)
    } else {
        crate::saves::md5_hex(bytes)
    }
}

/// A version 4 UUID, which RomM takes as the id of a channel the first push makes.
fn new_channel_id() -> String {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).expect("system random numbers");
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

/// The channel a game syncs through: one RomM lists, or a new one the first push makes.
struct Target {
    id: String,
    label: String,
    current: Option<Snapshot>,
}

fn sync_label(channels: &[Channel], game: &GameSaves) -> String {
    let first = channel_label(game.variant.as_deref());
    let own_line = own_line_label(&first, &game.save_emulator);
    // Once RomP has its own line it stays there, even if the first channel's save is ours again.
    if pick_channel(channels, &own_line).is_some()
        || pick_channel(channels, &first).is_some_and(|c| !shares_save(c, game, false))
    {
        own_line
    } else {
        first
    }
}

pub fn compatible_channel(channel: &Channel, game: &GameSaves) -> bool {
    channel.is_own && !hardcore(channel) && shares_save(channel, game, false)
}

pub fn selected_channel<'a>(listed: &'a [Channel], game: &GameSaves) -> Option<&'a Channel> {
    match &game.playthrough {
        Some(id) => listed
            .iter()
            .find(|c| c.id == *id && compatible_channel(c, game)),
        None => pick_channel(listed, &sync_label(listed, game)),
    }
}

async fn find_channel(
    client: &Client,
    store: &Mutex<Store>,
    device_id: &str,
    game: &GameSaves,
    file_id: i64,
    session: Session<'_>,
) -> Result<Target, Error> {
    let channels = client.channels(file_id, device_id).await?;
    let unavailable = || Error::Decode(tr!("This playthrough is no longer available on RomM."));
    Ok(match selected_channel(&channels, game) {
        Some(c) => {
            // A dedicated line wins by label even if another emulator has since used it.
            if !shares_save(c, game, session.hardcore) {
                return Err(unavailable());
            }
            Target {
                id: c.id.clone(),
                label: c.label.clone(),
                current: c.current.clone(),
            }
        }
        None if game.playthrough.is_some() => return Err(unavailable()),
        None => Target {
            id: unpushed_channel(store, game, &channels).unwrap_or_else(new_channel_id),
            label: sync_label(&channels, game),
            current: None,
        },
    })
}

/// The id a sync that had nothing to push recorded, so the next sync does not take the channel
/// for another and adopt it again. One RomM lists is never taken: it may be another emulator's.
fn unpushed_channel(store: &Mutex<Store>, game: &GameSaves, listed: &[Channel]) -> Option<String> {
    let record = store.lock().unwrap().channel_record(
        game.rom_id,
        game.record_variant(),
        &game.save_emulator,
    )?;
    (record.held_snapshot_id.is_none() && !listed.iter().any(|c| c.id == record.channel_id))
        .then_some(record.channel_id)
}

/// RomP's save and state files for a game as they are now.
struct Local {
    save: Option<Vec<u8>>,
    states: BTreeMap<String, Vec<u8>>,
}

impl Local {
    fn read(game: &GameSaves) -> Result<Local, Error> {
        // A file that is there but can't be read must not look absent, or RomM's would replace it.
        let present = |read: std::io::Result<Vec<u8>>| match read {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(Error::Decode(format!(
                "could not read {}'s saves: {e}",
                game.title
            ))),
        };
        let save = present(crate::saves::read_save(game))?;
        let dir = game.states_dir();
        let mut states = BTreeMap::new();
        for slot in STATE_SLOTS {
            if let Some(bytes) = present(std::fs::read(dir.join(format!("{slot}.state"))))? {
                states.insert(slot.to_string(), bytes);
            }
        }
        Ok(Local { save, states })
    }

    fn content(&self) -> Content {
        Content {
            save: self.save.as_deref().map(romm_hash),
            states: self
                .states
                .iter()
                .map(|(slot, bytes)| (slot.clone(), romm_hash(bytes)))
                .collect(),
        }
    }
}

fn load_record(store: &Mutex<Store>, game: &GameSaves, channel_id: &str) -> ChannelRecord {
    let mut store = store.lock().unwrap();
    let (rom_id, variant, emulator) = (game.rom_id, game.record_variant(), &game.save_emulator);
    match store.channel_record(rom_id, variant, emulator) {
        Some(record) if record.channel_id == channel_id => record,
        found => {
            // What was held on another channel says nothing about this one.
            if found.is_some() {
                store.delete_channel_record(rom_id, variant, emulator);
            }
            ChannelRecord {
                channel_id: channel_id.to_string(),
                ..ChannelRecord::default()
            }
        }
    }
}

fn save_record(store: &Mutex<Store>, game: &GameSaves, record: &ChannelRecord) {
    store.lock().unwrap().set_channel_record(
        game.rom_id,
        game.record_variant(),
        &game.save_emulator,
        record,
    );
}

fn held_contents(record: &ChannelRecord, core: &str) -> (Content, Content) {
    let states = record.states.get(core).cloned().unwrap_or_default();
    let remote = Content {
        save: record.held_save_hash.clone(),
        states: states.clone(),
    };
    let local = Content {
        save: record.local_save_hash.clone(),
        states,
    };
    (remote, local)
}

fn set_slot(record: &mut ChannelRecord, core: &str, slot: &str, hash: Option<String>) {
    let bank = record.states.entry(core.to_string()).or_default();
    match hash {
        Some(hash) => bank.insert(slot.to_string(), hash),
        None => bank.remove(slot),
    };
    if bank.is_empty() {
        record.states.remove(core);
    }
}

fn conflict(
    game: &GameSaves,
    current: Option<&Snapshot>,
    here: &Content,
    items: &[Item],
    hardcore: bool,
) -> Outcome {
    let dir = game.states_dir();
    let local_at = items
        .iter()
        .filter_map(|item| match item {
            Item::Save => crate::saves::file_iso_mtime(&game.sram_path()),
            Item::State(slot) => crate::saves::file_iso_mtime(&dir.join(format!("{slot}.state"))),
        })
        .max();
    Outcome::Conflict(ChannelConflict {
        snapshot_id: current.map(|s| s.id),
        local: Some(Box::new(here.clone())),
        renames: None,
        hardcore,
        server_at: current.map(|c| c.created_at.clone()),
        local_at,
    })
}

enum Taken {
    Done,
    /// The save RomM has is not one RomP's emulator can use, so nothing more happens this sync.
    Unreadable,
}

/// Each item is recorded as soon as it is in place, so a take cut short resumes where it
/// stopped instead of reading what it already brought down as a change made here.
async fn take(
    client: &Client,
    store: &Mutex<Store>,
    device_id: &str,
    game: &GameSaves,
    current: &Snapshot,
    items: &[Item],
    record: &mut ChannelRecord,
) -> Result<Taken, Error> {
    let io_err = |e: std::io::Error| Error::Decode(format!("could not write a save state: {e}"));
    let core = game.emulator.as_str();
    let dir = game.states_dir();
    for item in items {
        match item {
            Item::Save => {
                let Some(save) = &current.save else { continue };
                let bytes = match save_kind(save, game, current.is_hardcore) {
                    None => return Ok(Taken::Unreadable),
                    Some(SaveKind::MemoryCard) => {
                        let Some(card) = card_from_romm(client, device_id, game, save).await?
                        else {
                            tracing::warn!(
                                rom_id = game.rom_id,
                                save = save.id,
                                "Unreadable memory card"
                            );
                            return Ok(Taken::Unreadable);
                        };
                        card
                    }
                    Some(SaveKind::Native) => client.download_path(&save.download_path).await?,
                    Some(SaveKind::NeutralGba { hash }) => {
                        let bytes = client.download_path(&save.download_path).await?;
                        if !matches!(bytes.len(), 512 | 8192 | 32768 | 65536 | 131072)
                            || is_zip(&bytes)
                            || !hash.eq_ignore_ascii_case(&crate::saves::md5_hex(&bytes))
                        {
                            tracing::warn!(save = save.id, "Unexpected neutral GBA save");
                            return Ok(Taken::Unreadable);
                        }
                        bytes
                    }
                };
                if !matches!(
                    crate::saves::install_download(game, &bytes)?,
                    crate::saves::SramOutcome::Downloaded { .. }
                ) {
                    return Ok(Taken::Unreadable);
                }
                // Record this with the save, even if a later slot download fails.
                if !current.is_hardcore && record.held_save_hash != save.content_hash {
                    mark_carried_auto(store, game, current, record);
                }
                record.held_save_hash = save.content_hash.clone();
                record.local_save_hash = crate::saves::read_save(game)
                    .ok()
                    .map(|bytes| romm_hash(&bytes));
            }
            // A hardcore snapshot holds no states, which says nothing about the ones here.
            Item::State(_) if current.is_hardcore => continue,
            Item::State(slot) => {
                let file = format!("{slot}.state");
                let picture = dir.join(format!("{slot}.png"));
                let remote = remote_state(current, core, slot);
                let hash = match remote {
                    Some(state) => {
                        let bytes = client.download_path(&state.download_path).await?;
                        let png = match &state.screenshot {
                            Some(shot) => client.download_path(&shot.download_path).await.ok(),
                            None => None,
                        };
                        crate::saves::backup(&dir, &file).map_err(io_err)?;
                        crate::saves::replace_file(&dir.join(&file), &bytes).map_err(io_err)?;
                        match png {
                            Some(png) => {
                                crate::saves::replace_file(&picture, &png).map_err(io_err)?;
                            }
                            None => remove(&picture).map_err(io_err)?,
                        }
                        Some(state.content_hash.clone().unwrap_or_default())
                    }
                    None => {
                        crate::saves::backup(&dir, &file).map_err(io_err)?;
                        remove(&dir.join(&file)).map_err(io_err)?;
                        remove(&picture).map_err(io_err)?;
                        None
                    }
                };
                set_slot(record, core, slot, hash);
            }
        }
        save_record(store, game, record);
    }
    Ok(Taken::Done)
}

/// RomM's save for a card game as a card RomP's emulator reads, or None when RomM refused or
/// sent anything else: a cut card is this game's saves alone, which no emulator reads, and must
/// never land on the card here.
async fn card_from_romm(
    client: &Client,
    device_id: &str,
    game: &GameSaves,
    save: &SnapshotSave,
) -> Result<Option<Vec<u8>>, Error> {
    let slug = game.platform_slug.as_str();
    if !is_neutral(save) {
        let bytes = client.download_path(&save.download_path).await?;
        return Ok(is_card(slug, &bytes).then_some(bytes));
    }
    let Some(layout) = CARD_LAYOUTS.iter().find(|l| l.romp_core == game.emulator) else {
        return Ok(None);
    };
    let (core, path) = (
        layout.core,
        layout.container_path.replace("{stem}", &channel_stem(game)),
    );
    let here = crate::saves::read_save(game)
        .ok()
        // A card never formatted holds nothing to keep, and RomM can't read one to merge into.
        .filter(|bytes| is_card(slug, bytes) && !bytes.iter().all(|&b| b == 0xFF));
    let reply = match here {
        Some(card) => {
            client
                .merge_save_into_card(save.id, core, &path, card, device_id)
                .await
        }
        None => {
            // Only a single file named as the card is the card; several come zipped. RomM names
            // it after the channel file (`{stem}.ps2`, `{stem}.srm`) where RomP's is its own name
            // (`<file>.ps2`, ARMSX2's `Mcd001.ps2`, `game.srm`); it is the same card format, so it
            // goes in under RomP's name.
            let extension = format!(".{}", layout.extension);
            client
                .download_save_converted(save.id, device_id, core, layout.own_card)
                .await
                .map(|(bytes, named)| match named {
                    Some(named) if named.to_ascii_lowercase().ends_with(&extension) => bytes,
                    _ => Vec::new(),
                })
        }
    };
    match reply {
        Ok(bytes) => Ok(is_card(slug, &bytes).then_some(bytes)),
        Err(Error::Status(_) | Error::Conflict) => Ok(None),
        Err(e) => Err(e),
    }
}

fn remove(path: &std::path::Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Brings the record to what RomM holds for every item not about to be pushed: an item equal on
/// both sides, whatever the record said, is then held as it is.
fn settle(
    record: &mut ChannelRecord,
    game: &GameSaves,
    current: &Content,
    here: &Content,
    push: &[Item],
    hardcore: bool,
) {
    let core = game.emulator.as_str();
    if !push.contains(&Item::Save) {
        record.held_save_hash = current.save.clone();
        record.local_save_hash = here.save.clone();
    }
    if hardcore {
        return;
    }
    for slot in STATE_SLOTS {
        if !push.contains(&Item::State(slot.to_string())) {
            set_slot(record, core, slot, current.states.get(slot).cloned());
        }
    }
}

fn state_part(core: &str, slot: &str) -> String {
    format!("state:{core}:{}", shared_slot(slot))
}

/// The parts that carry one item from here, or none for a slot removed here.
fn parts_for(game: &GameSaves, local: &Local, item: &Item) -> Vec<Part> {
    match item {
        Item::Save => local
            .save
            .iter()
            .map(|bytes| Part {
                name: "save".into(),
                file_name: game.remote_sram_name(),
                bytes: bytes.clone(),
            })
            .collect(),
        Item::State(slot) => {
            let Some(bytes) = local.states.get(slot) else {
                return Vec::new();
            };
            let dir = game.states_dir();
            let name = state_part(&game.emulator, slot);
            let written = crate::saves::written_ms(&dir.join(format!("{slot}.state")));
            let mut parts = vec![Part {
                name: name.clone(),
                file_name: crate::state_names::state_name(
                    &game.state_base,
                    game.variant.as_deref(),
                    slot,
                    written,
                ),
                bytes: bytes.clone(),
            }];
            let picture = format!("{slot}.png");
            if let Ok(png) = std::fs::read(dir.join(&picture)) {
                parts.push(Part {
                    name: format!("{name}:screenshot"),
                    file_name: picture,
                    bytes: png,
                });
            }
            parts
        }
    }
}

/// The item a part RomM says it lacks stands for, when it is one of RomP's.
fn item_of_part(game: &GameSaves, name: &str) -> Option<Item> {
    if name == "save" {
        return Some(Item::Save);
    }
    let slot = name.strip_prefix(&format!("state:{}:", game.emulator))?;
    let index = SHARED_SLOTS.iter().position(|&s| s == slot)?;
    Some(Item::State(STATE_SLOTS[index].to_string()))
}

fn manifest(
    game: &GameSaves,
    session: Session<'_>,
    file_id: i64,
    target: &Target,
    local: &Local,
    push: &[Item],
) -> Manifest {
    let core = game.emulator.as_str();
    // Left out, RomM carries the current's save, which keeps its copy when the save here differs
    // only in a clock it saw as the same save.
    let save = local
        .save
        .as_deref()
        .filter(|_| push.contains(&Item::Save))
        .map(|bytes| ManifestSave {
            hash: romm_hash(bytes),
            shape: if is_zip(bytes) { "MULTI" } else { "SINGLE" },
            format: "native",
        });
    let mut states = BTreeMap::new();
    if !session.hardcore {
        let current_bank: BTreeMap<String, String> = target
            .current
            .as_ref()
            .and_then(|c| c.states.get(core))
            .map(|bank| {
                bank.iter()
                    .map(|(slot, s)| (slot.clone(), s.content_hash.clone().unwrap_or_default()))
                    .collect()
            })
            .unwrap_or_default();
        // Only RomP's core is listed: RomM carries every other core as it is.
        states.insert(
            core.to_string(),
            merged_bank(&current_bank, &local.content().states),
        );
    }
    Manifest {
        rom_file_id: file_id,
        channel_id: target.id.clone(),
        label: target.label.clone(),
        expected_current_id: Some(target.current.as_ref().map(|c| c.id)),
        parent_snapshot_id: None,
        save,
        states,
        is_hardcore: session.hardcore,
        approve_hardcore_downgrade: false,
        emulator: Some(game.save_emulator.clone()),
        core: Some(core.to_string()),
        core_version: session.core_version.map(String::from),
    }
}

enum Pushing {
    /// What RomM holds now, and whether the push made it.
    Done(Box<Snapshot>, bool),
    Branched,
    HardcoreRefused,
}

async fn push(
    client: &Client,
    device_id: &str,
    game: &GameSaves,
    manifest: &Manifest,
    local: &Local,
    items: &[Item],
) -> Result<Pushing, Error> {
    let mut parts: Vec<Part> = items
        .iter()
        .flat_map(|i| parts_for(game, local, i))
        .collect();
    let mut asked_again = false;
    loop {
        match client
            .push_snapshot(device_id, manifest, parts.clone())
            .await?
        {
            Pushed::Created(s) => return Ok(Pushing::Done(Box::new(s), true)),
            Pushed::Unchanged(s) => return Ok(Pushing::Done(Box::new(s), false)),
            Pushed::Branched { .. } => return Ok(Pushing::Branched),
            Pushed::HardcoreRefused => return Ok(Pushing::HardcoreRefused),
            Pushed::Missing(names) if !asked_again => {
                asked_again = true;
                for name in &names {
                    if parts.iter().any(|p| &p.name == name) {
                        continue;
                    }
                    let found = item_of_part(game, name)
                        .map(|item| parts_for(game, local, &item))
                        .unwrap_or_default();
                    if found.is_empty() {
                        return Err(Error::Decode(format!(
                            "RomM lacks {name}, which is not here"
                        )));
                    }
                    parts.extend(found);
                }
            }
            Pushed::Missing(names) => {
                return Err(Error::Decode(format!(
                    "RomM still lacks {}",
                    names.join(", ")
                )));
            }
        }
    }
}

/// What RomM now holds after a push; the save here is recorded as it is, which may differ from
/// RomM's when RomM kept its own copy as the same save.
fn record_pushed(record: &mut ChannelRecord, game: &GameSaves, snapshot: &Snapshot, local: &Local) {
    record.held_snapshot_id = Some(snapshot.id);
    record.held_save_hash = snapshot.save.as_ref().and_then(|s| s.content_hash.clone());
    record.local_save_hash = local.content().save;
    if !snapshot.is_hardcore {
        let core = game.emulator.as_str();
        record.states.remove(core);
        let states = content_of(Some(snapshot), core).states;
        if !states.is_empty() {
            record.states.insert(core.to_string(), states);
        }
    }
}

/// What RomM holds now, as the three-way comparison sees it.
fn theirs_of(current: Option<&Snapshot>, record: &ChannelRecord, core: &str) -> Content {
    let mut theirs = content_of(current, core);
    if current.is_some_and(|c| c.is_hardcore) {
        // RomM drops states from a hardcore snapshot; that is not RomP's slots changing there.
        theirs.states = record.states.get(core).cloned().unwrap_or_default();
    }
    theirs
}

fn stale_auto_key(game: &GameSaves) -> String {
    format!(
        "stale_auto:{}:{}:{}",
        game.rom_id,
        game.emulator,
        game.record_variant()
    )
}

// Identify this copy without reading a potentially large state on the UI thread.
// A new automatic state written at shutdown can be resumed again, even offline.
fn auto_stamp(game: &GameSaves) -> Option<String> {
    let path = game.states_dir().join(crate::saves::AUTO_STATE);
    let meta = std::fs::metadata(path).ok()?;
    let time = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    Some(format!("{}:{}", time.as_nanos(), meta.len()))
}

// A save-only push carries the previous auto state forward. Skip it only
// when the server and the local file still match the state we last held.
fn mark_carried_auto(
    store: &Mutex<Store>,
    game: &GameSaves,
    current: &Snapshot,
    record: &ChannelRecord,
) {
    let Some(hash) = remote_state(current, &game.emulator, "auto")
        .and_then(|state| state.content_hash.as_ref())
        .filter(|hash| !hash.is_empty())
    else {
        return;
    };
    if record
        .states
        .get(&game.emulator)
        .and_then(|bank| bank.get("auto"))
        != Some(hash)
    {
        return;
    }
    let Some(stamp) = auto_stamp(game) else {
        return;
    };
    if std::fs::read(game.states_dir().join(crate::saves::AUTO_STATE))
        .is_ok_and(|bytes| romm_hash(&bytes) == *hash)
    {
        store.lock().unwrap().set(&stale_auto_key(game), &stamp);
    }
}

pub fn can_resume(store: &Mutex<Store>, game: &GameSaves) -> bool {
    let Some(stamp) = auto_stamp(game) else {
        return false;
    };
    let key = stale_auto_key(game);
    let store = store.lock().unwrap();
    match store.get(&key) {
        Some(stale) if stale == stamp => false,
        Some(_) => {
            store.remove(&key);
            true
        }
        None => true,
    }
}

/// Takes `decision.take` from `current`, then holds it and records what is now held, leaving
/// `decision.push` for the push to record. None when RomM's save is not one RomP can use.
async fn bring_down(
    client: &Client,
    store: &Mutex<Store>,
    device_id: &str,
    game: &GameSaves,
    current: &Snapshot,
    decision: &Decision,
    record: &mut ChannelRecord,
) -> Result<Option<Local>, Error> {
    let theirs = theirs_of(Some(current), record, &game.emulator);
    let took = !decision.take.is_empty();
    if took
        && matches!(
            take(
                client,
                store,
                device_id,
                game,
                current,
                &decision.take,
                record
            )
            .await?,
            Taken::Unreadable
        )
    {
        return Ok(None);
    }
    let local = Local::read(game)?;
    let here = local.content();
    let before = record.clone();
    settle(
        record,
        game,
        &theirs,
        &here,
        &decision.push,
        current.is_hardcore,
    );
    let moved = record.held_snapshot_id != Some(current.id);
    if took || (moved && decision.push.is_empty()) {
        client.hold_snapshot(current.id, device_id).await?;
        record.held_snapshot_id = Some(current.id);
    }
    if *record != before {
        save_record(store, game, record);
    }
    Ok(Some(local))
}

fn channel_file_id(game: &GameSaves) -> Result<i64, Error> {
    game.channel_file_id.ok_or_else(|| {
        Error::Decode(format!(
            "RomM did not say which file of {} its saves sync with",
            game.title
        ))
    })
}

/// The channel listing's answer for a file RomM does not have. It is also its answer for an
/// unknown device, which a fresh detail tells apart by naming the same file. A push's 404 is not
/// read this way: it also means a pruned parent or a missing channel, and its reply is not kept.
fn unknown_file(e: &Error) -> bool {
    matches!(e, Error::Status(404))
}

/// What one sync or answer works on.
struct Run<'a> {
    client: &'a Client,
    store: &'a Mutex<Store>,
    device_id: &'a str,
    game: &'a GameSaves,
    session: Session<'a>,
    file_id: i64,
}

pub async fn sync_channel(
    client: &Client,
    store: &Mutex<Store>,
    device_id: &str,
    game: &GameSaves,
    session: Session<'_>,
) -> Result<Outcome, Error> {
    let run = Run {
        client,
        store,
        device_id,
        game,
        session,
        file_id: channel_file_id(game)?,
    };
    // Before the channel is read, as an upload on the old routes can move its current.
    let mut old_synced = false;
    if !adopted(store, game) {
        if let Some(conflict) = old_sync(&run).await? {
            return Ok(Outcome::OldConflict(conflict));
        }
        old_synced = true;
    }
    let mut read_again = false;
    loop {
        let target = match find_channel(client, store, device_id, game, run.file_id, session).await
        {
            Err(e) if unknown_file(&e) => return Ok(Outcome::UnknownFile),
            found => found?,
        };
        let record = load_record(store, game, &target.id);
        if !record.adopted && !old_synced {
            // The record was for another channel, so this one has not been adopted yet.
            if let Some(conflict) = old_sync(&run).await? {
                return Ok(Outcome::OldConflict(conflict));
            }
            old_synced = true;
            continue;
        }
        match sync_target(&run, target, record, None).await? {
            Some(outcome) => return Ok(outcome),
            // The channel moved between reading and pushing; RomM kept the push as a branch.
            None if !read_again => read_again = true,
            None => return Err(Error::Conflict),
        }
    }
}

fn adopted(store: &Mutex<Store>, game: &GameSaves) -> bool {
    store
        .lock()
        .unwrap()
        .channel_record(game.rom_id, game.record_variant(), &game.save_emulator)
        .is_some_and(|r| r.adopted)
}

/// The old routes' sync, once, so what an older RomP put on RomM is here before adoption. The
/// save conflict it finds, if any, is asked with the old prompt before anything else happens.
async fn old_sync(run: &Run<'_>) -> Result<Option<crate::saves::SramConflict>, Error> {
    if run.game.playthrough.is_some() || run.game.patched {
        // These save folders originate on snapshot servers and have no legacy slots to adopt.
        return Ok(None);
    }
    let Run {
        client,
        store,
        device_id,
        game,
        session,
        ..
    } = *run;
    let last = store
        .lock()
        .unwrap()
        .in_game_save_record(game.rom_id, game.record_variant());
    let sram = crate::saves::sync_sram(client, device_id, game, last.as_ref()).await?;
    crate::saves::remember_outcome(store, game, &sram);
    if let crate::saves::SramOutcome::Conflict(conflict) = sram {
        return Ok(Some(conflict));
    }
    if session.core_version.is_some() {
        crate::saves::sync_states(client, store, game, Some(device_id)).await?;
    }
    Ok(None)
}

/// The decision for a sync: the three-way comparison once the channel is adopted, before that
/// the adoption's, which has no held record to compare with.
fn decision_for(
    game: &GameSaves,
    target: &Target,
    record: &ChannelRecord,
    here: &Content,
) -> Decision {
    let core = game.emulator.as_str();
    let decision = if record.adopted {
        let (held_remote, held_local) = held_contents(record, core);
        let theirs = theirs_of(target.current.as_ref(), record, core);
        decide(&held_remote, &held_local, here, &theirs)
    } else {
        decide_adoption(here, &content_of(target.current.as_ref(), core))
    };
    tracing::info!(
        rom_id = game.rom_id,
        channel = %target.id,
        current = ?target.current.as_ref().map(|c| c.id),
        adopted = record.adopted,
        ?decision,
        "channel sync"
    );
    decision
}

/// Marks the channel adopted once a sync or answer on it has gone through.
fn adopt(store: &Mutex<Store>, game: &GameSaves, record: &mut ChannelRecord, outcome: &Outcome) {
    if record.adopted
        || !matches!(
            outcome,
            Outcome::InSync | Outcome::Uploaded | Outcome::Downloaded
        )
    {
        return;
    }
    record.adopted = true;
    save_record(store, game, record);
}

/// One sync against the channel as read; None when the push landed as a branch.
async fn sync_target(
    run: &Run<'_>,
    mut target: Target,
    mut record: ChannelRecord,
    answer: Option<(&slot_names::Renames, crate::saves::Keep)>,
) -> Result<Option<Outcome>, Error> {
    let game = run.game;
    let mut here = Local::read(game)?.content();
    let replacements =
        match slot_names::migrate(run, &mut target, &here, &mut record, answer).await? {
            slot_names::Migration::Ask(question) => return Ok(Some(Outcome::Conflict(question))),
            slot_names::Migration::Continue(items) => items,
        };
    let target = &target;
    if !replacements.is_empty() {
        let current = target.current.as_ref().ok_or(Error::Conflict)?;
        take(
            run.client,
            run.store,
            run.device_id,
            game,
            current,
            &replacements,
            &mut record,
        )
        .await?;
        here = Local::read(game)?.content();
    }
    let decision = decision_for(game, target, &record, &here);
    if !decision.conflicts.is_empty() {
        return Ok(Some(conflict(
            game,
            target.current.as_ref(),
            &here,
            &decision.conflicts,
            false,
        )));
    }
    let mut outcome = carry_out(run, target, decision, &mut record, false).await?;
    if !replacements.is_empty() && matches!(outcome, Some(Outcome::InSync)) {
        outcome = Some(Outcome::Downloaded);
    }
    if let Some(outcome) = &outcome {
        adopt(run.store, game, &mut record, outcome);
    }
    Ok(outcome)
}

/// Takes `decision.take` from the current, then pushes `decision.push` onto it; None when the
/// push landed as a branch.
async fn carry_out(
    run: &Run<'_>,
    target: &Target,
    mut decision: Decision,
    record: &mut ChannelRecord,
    approve_hardcore_downgrade: bool,
) -> Result<Option<Outcome>, Error> {
    let Run {
        client,
        store,
        device_id,
        game,
        session,
        file_id,
    } = *run;
    let current = target.current.as_ref();
    // A hardcore snapshot holds no states, so a hardcore session sends only the save. A slot left
    // out is settled to RomM's, which is still the held one: a slot is pushed only when RomM did
    // not change it.
    if session.hardcore {
        decision.push.retain(|item| *item == Item::Save);
    }
    // RomM refuses a push that is not hardcore onto a hardcore current even with no save in it,
    // which would ask the player about states alone. They stay here unrecorded until the save
    // goes up with them; a hardcore current holds no states to lose them to.
    if current.is_some_and(|c| c.is_hardcore)
        && !session.hardcore
        && !approve_hardcore_downgrade
        && !decision.push.contains(&Item::Save)
    {
        decision.push.clear();
    }
    let push_items = &decision.push;
    let took = !decision.take.is_empty();
    let local = match current {
        Some(current) => {
            match bring_down(client, store, device_id, game, current, &decision, record).await? {
                Some(local) => local,
                None => return Ok(Some(Outcome::Unreadable)),
            }
        }
        None => Local::read(game)?,
    };
    if push_items.is_empty() {
        return Ok(Some(if took {
            Outcome::Downloaded
        } else {
            Outcome::InSync
        }));
    }
    let mut manifest = manifest(game, session, file_id, target, &local, push_items);
    manifest.approve_hardcore_downgrade = approve_hardcore_downgrade;
    // RomM finds by hash what an older RomP uploaded, so the adoption sends only what it asks for.
    let sent: &[Item] = if record.adopted { push_items } else { &[] };
    match push(client, device_id, game, &manifest, &local, sent).await? {
        Pushing::Done(snapshot, created) => {
            record_pushed(record, game, &snapshot, &local);
            save_record(store, game, record);
            Ok(Some(match (created, took) {
                (true, _) => Outcome::Uploaded,
                (false, true) => Outcome::Downloaded,
                (false, false) => Outcome::InSync,
            }))
        }
        Pushing::Branched => Ok(None),
        Pushing::HardcoreRefused => Ok(Some(conflict(
            game,
            current,
            &local.content(),
            push_items,
            true,
        ))),
    }
}

/// Whichever side the player keeps for the items both sides changed, the other stays on RomM;
/// items only one side changed merge as in a sync.
pub async fn resolve_channel(
    client: &Client,
    store: &Mutex<Store>,
    device_id: &str,
    game: &GameSaves,
    session: Session<'_>,
    conflict: &ChannelConflict,
    keep: crate::saves::Keep,
) -> Result<Outcome, Error> {
    let run = Run {
        client,
        store,
        device_id,
        game,
        session,
        file_id: channel_file_id(game)?,
    };
    let target = match find_channel(client, store, device_id, game, run.file_id, session).await {
        Err(e) if unknown_file(&e) => return Ok(Outcome::UnknownFile),
        found => found?,
    };
    // A follow-up question about an offline edit must not decide a newer
    // conflict, or discard our sync record if the channel disappeared.
    if conflict.snapshot_id.is_some()
        && conflict.snapshot_id != target.current.as_ref().map(|s| s.id)
    {
        return Err(Error::Conflict);
    }
    let mut record = load_record(store, game, &target.id);
    if let Some(renames) = conflict.renames.as_deref() {
        return sync_target(&run, target, record, Some((renames, keep)))
            .await?
            .ok_or(Error::Conflict);
    }
    // An older client may have written a new slot while the question was open.
    if target
        .current
        .as_ref()
        .is_some_and(|s| slot_names::has_legacy(s, &game.emulator))
    {
        return sync_target(&run, target, record, None)
            .await?
            .ok_or(Error::Conflict);
    }
    let local = Local::read(game)?;
    let here = local.content();
    if conflict
        .local
        .as_deref()
        .is_some_and(|asked| asked != &here)
    {
        return Err(Error::Conflict);
    }
    let decision = decision_for(game, &target, &record, &here);
    let joined = |mut a: Vec<Item>, b: Vec<Item>| {
        a.extend(b);
        a.sort();
        a
    };
    match keep {
        crate::saves::Keep::Local => {
            let keep_here = Decision {
                take: decision.take,
                push: joined(decision.push, decision.conflicts),
                conflicts: Vec::new(),
            };
            match carry_out(&run, &target, keep_here, &mut record, conflict.hardcore).await? {
                Some(outcome) => {
                    adopt(store, game, &mut record, &outcome);
                    Ok(outcome)
                }
                // The channel moved again; what is here is on RomM as a branch, and the next
                // sync asks again about the newer current.
                None => Err(Error::Conflict),
            }
        }
        crate::saves::Keep::Server => {
            // A hardcore snapshot holds no states, so a hardcore session sends only the save.
            let everything: Vec<Item> = all_items()
                .into_iter()
                .filter(|item| !session.hardcore || *item == Item::Save)
                .collect();
            let mut manifest = manifest(game, session, run.file_id, &target, &local, &everything);
            let held = record.held_snapshot_id;
            // A refused downgrade means this device held the current, so expecting the held one
            // would be refused again; expecting none makes RomM keep the push as a branch.
            let expected = if conflict.hardcore { None } else { held };
            if let Some(snapshot) = push_branch(
                client,
                device_id,
                game,
                &mut manifest,
                &local,
                expected,
                held,
            )
            .await
            {
                record_pushed(&mut record, game, &snapshot, &local);
                record.adopted = true;
                save_record(store, game, &record);
                return Ok(Outcome::Uploaded);
            }
            // An empty channel has nothing to take; the next sync pushes what is here.
            if target.current.is_none() {
                return Ok(Outcome::InSync);
            }
            let mut keep_theirs = Decision {
                take: joined(decision.take, decision.conflicts),
                push: decision.push,
                conflicts: Vec::new(),
            };
            if conflict.hardcore {
                // The refused push was of what changed here, so the save in it is the one the
                // player chose RomM's over; anything else in it would be refused again.
                if keep_theirs.push.contains(&Item::Save) {
                    keep_theirs.take = joined(keep_theirs.take, vec![Item::Save]);
                }
                keep_theirs.push.clear();
            }
            let took = !keep_theirs.take.is_empty();
            let outcome = match carry_out(&run, &target, keep_theirs, &mut record, false).await? {
                Some(Outcome::Uploaded | Outcome::InSync) if took => Outcome::Downloaded,
                None if took => Outcome::Downloaded,
                Some(outcome) => outcome,
                // The channel moved again; the change made only here stays here for the next sync.
                None => return Err(Error::Conflict),
            };
            adopt(store, game, &mut record, &outcome);
            Ok(outcome)
        }
    }
}

/// Stores what is here on RomM as a branch beside the current, so taking RomM's save loses
/// nothing here. A failure only costs that copy, as the take backs up every file it replaces.
/// The snapshot when nothing was in the way and the push became the current.
async fn push_branch(
    client: &Client,
    device_id: &str,
    game: &GameSaves,
    manifest: &mut Manifest,
    local: &Local,
    expected: Option<i64>,
    parent: Option<i64>,
) -> Option<Box<Snapshot>> {
    manifest.expected_current_id = Some(expected);
    manifest.parent_snapshot_id = Some(parent);
    let mut pushed = push(client, device_id, game, manifest, local, &[]).await;
    if (expected, parent) != (None, None) && matches!(pushed, Err(Error::Status(404))) {
        // RomM pruned the held snapshot; a branch with no parent still keeps what is here.
        manifest.expected_current_id = Some(None);
        manifest.parent_snapshot_id = Some(None);
        pushed = push(client, device_id, game, manifest, local, &[]).await;
    }
    match pushed {
        Ok(Pushing::Done(snapshot, _)) => Some(snapshot),
        Ok(Pushing::Branched) => None,
        Ok(Pushing::HardcoreRefused) => {
            tracing::warn!(
                rom_id = game.rom_id,
                "RomM refused to keep this device's save as a branch"
            );
            None
        }
        Err(e) => {
            tracing::warn!(
                rom_id = game.rom_id,
                error = %e,
                "could not keep this device's save as a branch on RomM"
            );
            None
        }
    }
}

/// One snapshot as the History section on a game's page lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryRow {
    pub id: i64,
    /// The channel the list was read from, which a restore checks it still syncs with.
    pub channel_id: String,
    /// RomM's `created_at` as it came.
    pub when: String,
    pub device: String,
    pub current: bool,
    pub pinned: bool,
    /// A branch: a save RomM kept beside the line the channel took.
    pub unused: bool,
    pub restorable: bool,
}

fn can_restore(snapshot: &Snapshot, game: &GameSaves) -> bool {
    !snapshot.is_hardcore && can_read(snapshot, game, false)
}

/// A game's save history, in RomM's order, which is newest first. A restore is never a hardcore
/// push and never approves a downgrade, so a hardcore snapshot is not offered (it holds no
/// states, and brought back without hardcore it would clear every state here), nor is anything
/// while the current is hardcore (RomM refuses the downgrade).
pub fn history_rows(
    game: &GameSaves,
    snapshots: &[Snapshot],
    current: Option<&Snapshot>,
    channel_id: &str,
    device_id: &str,
) -> Vec<HistoryRow> {
    let current_id = current.map(|c| c.id);
    let hardcore_current = current.is_some_and(|c| c.is_hardcore);
    snapshots
        .iter()
        .map(|s| HistoryRow {
            id: s.id,
            channel_id: channel_id.to_string(),
            when: s.created_at.clone(),
            device: match &s.device {
                Some(d) if d.id.as_deref() == Some(device_id) => tr!("This computer"),
                Some(d) => d.name.clone().unwrap_or_default(),
                None => String::new(),
            },
            current: Some(s.id) == current_id,
            pinned: s.is_pinned,
            unused: s.kind == "branch",
            restorable: Some(s.id) != current_id && !hardcore_current && can_restore(s, game),
        })
        .collect()
}

/// Why a restore did not go ahead, each said to the player in its own sentence.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Refusal {
    HardcoreSession,
    /// Another device pushed between the sync and the restore, or during it.
    Moved,
    /// The list was read from a channel this game no longer syncs with.
    OtherChannel,
    /// The channel's current is hardcore, which RomM keeps from being replaced without it.
    HardcoreCurrent,
    /// RomM no longer holds all of the chosen snapshot.
    Incomplete,
}

#[derive(Debug)]
pub enum RestoreError {
    Refused(Refusal),
    Failed(Error),
    /// RomM made the snapshot current, but bringing it here failed.
    NotTaken(Error),
}

impl From<Error> for RestoreError {
    fn from(e: Error) -> Self {
        RestoreError::Failed(e)
    }
}

/// Makes `snapshot_id` the channel's current, then takes it as a sync takes a change made on
/// RomM, so every file it replaces is backed up first. Only a device that a sync leaves in step
/// with RomM goes back: anything else comes back as that sync's outcome or error, with nothing
/// here replaced. `channel_id` is the channel the snapshot was listed from.
pub async fn restore(
    client: &Client,
    store: &Mutex<Store>,
    device_id: &str,
    game: &GameSaves,
    session: Session<'_>,
    channel_id: &str,
    snapshot_id: i64,
) -> Result<Outcome, RestoreError> {
    if session.hardcore {
        return Err(RestoreError::Refused(Refusal::HardcoreSession));
    }
    match sync_channel(client, store, device_id, game, session).await? {
        Outcome::InSync | Outcome::Uploaded | Outcome::Downloaded => {}
        outcome => return Ok(outcome),
    }
    let file_id = channel_file_id(game)?;
    let target = find_channel(client, store, device_id, game, file_id, session).await?;
    let mut record = load_record(store, game, &target.id);
    // RomM moved on since the sync, so going back now would pass over a save this device never saw.
    let Some(current) = target
        .current
        .as_ref()
        .filter(|c| record.adopted && record.held_snapshot_id == Some(c.id))
    else {
        return Err(RestoreError::Refused(Refusal::Moved));
    };
    if target.id != channel_id {
        return Err(RestoreError::Refused(Refusal::OtherChannel));
    }
    // A restore changes the server first. Check the chosen save against the
    // emulator in use now, without telling RomM that we hold the snapshot.
    let chosen = client.snapshot(snapshot_id).await?;
    if chosen.id != snapshot_id || chosen.channel_id.as_deref() != Some(channel_id) {
        return Err(RestoreError::Refused(Refusal::OtherChannel));
    }
    if current.is_hardcore {
        return Err(RestoreError::Refused(Refusal::HardcoreCurrent));
    }
    if !can_restore(&chosen, game) {
        return Ok(Outcome::Unreadable);
    }
    let manifest = Manifest {
        rom_file_id: file_id,
        channel_id: target.id.clone(),
        label: target.label.clone(),
        expected_current_id: Some(Some(current.id)),
        parent_snapshot_id: Some(Some(snapshot_id)),
        emulator: Some(game.save_emulator.clone()),
        core: Some(game.emulator.clone()),
        core_version: session.core_version.map(String::from),
        ..Manifest::default()
    };
    // Sent with no parts: RomM holds all of the snapshot already, and nothing from here belongs in it.
    let restored = match client
        .push_snapshot(device_id, &manifest, Vec::new())
        .await?
    {
        Pushed::Created(s) | Pushed::Unchanged(s) => s,
        Pushed::Branched { .. } => return Err(RestoreError::Refused(Refusal::Moved)),
        Pushed::HardcoreRefused => return Err(RestoreError::Refused(Refusal::HardcoreCurrent)),
        Pushed::Missing(names) => {
            tracing::warn!(
                rom_id = game.rom_id,
                snapshot_id,
                "RomM lacks {} of the snapshot to go back to",
                names.join(", ")
            );
            return Err(RestoreError::Refused(Refusal::Incomplete));
        }
    };
    let target = Target {
        current: Some(restored.clone()),
        ..target
    };
    let here = Local::read(game)?.content();
    if slot_names::has_legacy(&restored, &game.emulator) {
        let plan = slot_names::Renames::plan(&restored, &game.emulator, &here, &record);
        if let Some(question) = plan.question(&restored) {
            return Ok(Outcome::Conflict(question));
        }
    }
    let decision = decision_for(game, &target, &record, &here);
    if !decision.conflicts.is_empty() {
        return Ok(conflict(
            game,
            Some(&restored),
            &here,
            &decision.conflicts,
            false,
        ));
    }
    let took = !decision.take.is_empty();
    match bring_down(
        client,
        store,
        device_id,
        game,
        &restored,
        &decision,
        &mut record,
    )
    .await
    .map_err(RestoreError::NotTaken)?
    {
        None => Ok(Outcome::Unreadable),
        Some(_) if took => Ok(Outcome::Downloaded),
        Some(_) => Ok(Outcome::InSync),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::romm::snapshots::{SnapshotSave, SnapshotState};

    fn c(save: Option<&str>, states: &[(&str, &str)]) -> Content {
        Content {
            save: save.map(String::from),
            states: states
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }

    fn st(slot: &str) -> Item {
        Item::State(slot.to_string())
    }

    fn d(take: Vec<Item>, push: Vec<Item>, conflicts: Vec<Item>) -> Decision {
        Decision {
            take,
            push,
            conflicts,
        }
    }

    #[test]
    fn decide_table() {
        let base = c(Some("s0"), &[("auto", "a0"), ("slot-1", "b0")]);
        let rows: Vec<(&str, Content, Content, Content, Content, Decision)> = vec![
            (
                "nothing differs",
                base.clone(),
                base.clone(),
                base.clone(),
                base.clone(),
                d(vec![], vec![], vec![]),
            ),
            (
                "only romm changed save",
                base.clone(),
                base.clone(),
                base.clone(),
                c(Some("s1"), &[("auto", "a0"), ("slot-1", "b0")]),
                d(vec![Item::Save], vec![], vec![]),
            ),
            (
                "only here changed slot-1",
                base.clone(),
                base.clone(),
                c(Some("s0"), &[("auto", "a0"), ("slot-1", "b1")]),
                base.clone(),
                d(vec![], vec![st("slot-1")], vec![]),
            ),
            (
                "save here, auto on romm",
                base.clone(),
                base.clone(),
                c(Some("s1"), &[("auto", "a0"), ("slot-1", "b0")]),
                c(Some("s0"), &[("auto", "a1"), ("slot-1", "b0")]),
                d(vec![st("auto")], vec![Item::Save], vec![]),
            ),
            (
                "both changed differently",
                base.clone(),
                base.clone(),
                c(Some("s1"), &[("auto", "a0"), ("slot-1", "b0")]),
                c(Some("s2"), &[("auto", "a0"), ("slot-1", "b0")]),
                d(vec![], vec![], vec![Item::Save]),
            ),
            (
                "both changed the same",
                base.clone(),
                base.clone(),
                c(Some("s1"), &[("auto", "a0"), ("slot-1", "b0")]),
                c(Some("s1"), &[("auto", "a0"), ("slot-1", "b0")]),
                d(vec![], vec![], vec![]),
            ),
            (
                "slot gone from romm",
                base.clone(),
                base.clone(),
                base.clone(),
                c(Some("s0"), &[("auto", "a0")]),
                d(vec![st("slot-1")], vec![], vec![]),
            ),
            (
                "slot gone here",
                base.clone(),
                base.clone(),
                c(Some("s0"), &[("auto", "a0")]),
                base.clone(),
                d(vec![], vec![st("slot-1")], vec![]),
            ),
            (
                "clock-only save: here equals held local, held remote differs",
                c(Some("r"), &[]),
                c(Some("l"), &[]),
                c(Some("l"), &[]),
                c(Some("r"), &[]),
                d(vec![], vec![], vec![]),
            ),
            (
                "slots come out in slot order, save first",
                c(Some("s0"), &[]),
                c(Some("s0"), &[]),
                c(Some("s1"), &[("slot-2", "x"), ("auto", "y")]),
                c(Some("s0"), &[]),
                d(vec![], vec![Item::Save, st("auto"), st("slot-2")], vec![]),
            ),
            (
                "save missing here comes back",
                c(Some("s0"), &[]),
                c(Some("s0"), &[]),
                c(None, &[]),
                c(Some("s0"), &[]),
                d(vec![Item::Save], vec![], vec![]),
            ),
            (
                "save missing here and changed on romm comes back",
                c(Some("s0"), &[]),
                c(Some("s0"), &[]),
                c(None, &[]),
                c(Some("s1"), &[]),
                d(vec![Item::Save], vec![], vec![]),
            ),
            (
                "save missing on both is nothing",
                c(Some("s0"), &[]),
                c(Some("s0"), &[]),
                c(None, &[]),
                c(None, &[]),
                d(vec![], vec![], vec![]),
            ),
            (
                "save missing on romm is pushed, not a conflict",
                c(Some("s0"), &[]),
                c(Some("s0"), &[]),
                c(Some("s1"), &[]),
                c(None, &[]),
                d(vec![], vec![Item::Save], vec![]),
            ),
            (
                "save missing on romm and unchanged here is pushed",
                c(Some("s0"), &[]),
                c(Some("s0"), &[]),
                c(Some("s0"), &[]),
                c(None, &[]),
                d(vec![], vec![Item::Save], vec![]),
            ),
            (
                "equal content with a stale held remote is nothing",
                c(Some("s0"), &[("auto", "a0")]),
                c(Some("s0"), &[("auto", "a0")]),
                c(Some("s0"), &[("auto", "a1")]),
                c(Some("s0"), &[("auto", "a1")]),
                d(vec![], vec![], vec![]),
            ),
            (
                "equal content when only romm moved is nothing",
                c(Some("s0"), &[("auto", "a0")]),
                c(Some("s0"), &[("auto", "a1")]),
                c(Some("s0"), &[("auto", "a1")]),
                c(Some("s0"), &[("auto", "a1")]),
                d(vec![], vec![], vec![]),
            ),
            (
                "state conflict",
                c(None, &[("auto", "a0")]),
                c(None, &[("auto", "a0")]),
                c(None, &[("auto", "a1")]),
                c(None, &[("auto", "a2")]),
                d(vec![], vec![], vec![st("auto")]),
            ),
            (
                "slot removed here and changed on romm conflicts",
                c(None, &[("auto", "a0")]),
                c(None, &[("auto", "a0")]),
                c(None, &[]),
                c(None, &[("auto", "a1")]),
                d(vec![], vec![], vec![st("auto")]),
            ),
            (
                "slot new and equal on both sides is nothing",
                c(None, &[]),
                c(None, &[]),
                c(None, &[("auto", "a1")]),
                c(None, &[("auto", "a1")]),
                d(vec![], vec![], vec![]),
            ),
            (
                "held remote save differs from held local and save changed here pushes",
                c(Some("r"), &[]),
                c(Some("l"), &[]),
                c(Some("l2"), &[]),
                c(Some("r"), &[]),
                d(vec![], vec![Item::Save], vec![]),
            ),
        ];
        for (name, hr, hl, here, cur, want) in rows {
            assert_eq!(decide(&hr, &hl, &here, &cur), want, "{name}");
        }
    }

    #[test]
    fn adoption_table() {
        let rows = vec![
            (
                "differing save conflicts",
                c(Some("a"), &[]),
                c(Some("b"), &[]),
                d(vec![], vec![], vec![Item::Save]),
            ),
            (
                "differing manual state conflicts",
                c(None, &[("slot-1", "x")]),
                c(None, &[("slot-1", "y")]),
                d(vec![], vec![], vec![st("slot-1")]),
            ),
            (
                "differing automatic state pushes",
                c(Some("a"), &[("auto", "x")]),
                c(Some("a"), &[("auto", "y")]),
                d(vec![], vec![st("auto")], vec![]),
            ),
            (
                "equal is nothing",
                c(Some("a"), &[("auto", "x")]),
                c(Some("a"), &[("auto", "x")]),
                d(vec![], vec![], vec![]),
            ),
            (
                "current empty pushes everything here",
                c(Some("a"), &[("auto", "x")]),
                c(None, &[]),
                d(vec![], vec![Item::Save, st("auto")], vec![]),
            ),
            (
                "save only on romm takes",
                c(None, &[]),
                c(Some("a"), &[]),
                d(vec![Item::Save], vec![], vec![]),
            ),
            (
                "slot only on romm takes",
                c(None, &[]),
                c(None, &[("slot-2", "q")]),
                d(vec![st("slot-2")], vec![], vec![]),
            ),
            (
                "slot only here pushes",
                c(None, &[("slot-3", "q")]),
                c(None, &[]),
                d(vec![], vec![st("slot-3")], vec![]),
            ),
        ];
        for (name, here, cur, want) in rows {
            assert_eq!(decide_adoption(&here, &cur), want, "{name}");
        }
    }

    #[test]
    fn merged_bank_keeps_slots_that_are_not_ours() {
        let map = |p: &[(&str, &str)]| -> BTreeMap<String, String> {
            p.iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect()
        };
        let got = merged_bank(
            &map(&[("8", "a"), ("auto", "b"), ("slot-1", "c"), ("1", "d")]),
            &map(&[("auto", "x")]),
        );
        assert_eq!(got, map(&[("8", "a"), ("auto", "x")]));
    }

    fn channel(id: &str, label: &str, own: bool, at: &str) -> Channel {
        Channel {
            id: id.into(),
            label: label.into(),
            is_own: own,
            is_hardcore: false,
            rom_file_id: None,
            created_at: at.into(),
            current: None,
        }
    }

    #[test]
    fn pick_channel_table() {
        let chans = vec![
            channel("theirs", "default", false, "2020-01-01T00:00:00Z"),
            channel("new", "Default", true, "2024-01-01T00:00:00Z"),
            channel("old", "default", true, "2023-01-01T00:00:00Z"),
            channel("other", "other", true, "2019-01-01T00:00:00Z"),
        ];
        let id = |c: Option<&Channel>| c.map(|c| c.id.clone());
        assert_eq!(id(pick_channel(&chans, "default")), Some("old".into()));
        assert_eq!(id(pick_channel(&chans[..1], "default")), None);
        assert_eq!(
            id(pick_channel(&chans[1..2], "DEFAULT")),
            Some("new".into())
        );
        let tie = vec![
            channel("first", "x", true, "2023-01-01T00:00:00Z"),
            channel("second", "x", true, "2023-01-01T00:00:00Z"),
        ];
        assert_eq!(id(pick_channel(&tie, "x")), Some("first".into()));
    }

    #[test]
    fn labels() {
        assert_eq!(channel_label(None), "default");
        assert_eq!(channel_label(Some("hard")), "hard");
        assert_eq!(own_line_label("default", "mgba"), "default (RomP mgba)");
        let long = "é".repeat(300);
        assert_eq!(channel_label(Some(&long)).chars().count(), LABEL_MAX_CHARS);
        let own = own_line_label(&long, "mgba");
        assert_eq!(own.chars().count(), LABEL_MAX_CHARS);
        assert!(own.ends_with(" (RomP mgba)"));
    }

    fn listed_snap(
        id: i64,
        kind: &str,
        device: Option<(&str, Option<&str>)>,
        pinned: bool,
    ) -> Snapshot {
        Snapshot {
            id,
            kind: kind.into(),
            parent_snapshot_id: None,
            channel_id: Some("c1".into()),
            device: device.map(|(id, name)| crate::romm::snapshots::DeviceRef {
                id: Some(id.into()),
                name: name.map(String::from),
                client: None,
                is_own: true,
            }),
            is_hardcore: false,
            is_pinned: pinned,
            created_at: format!("2026-12-0{id}T10:00:00+00:00"),
            save: None,
            states: BTreeMap::new(),
        }
    }

    fn row(id: i64, when: &str, device: &str) -> HistoryRow {
        HistoryRow {
            id,
            channel_id: "c1".into(),
            when: when.into(),
            device: device.into(),
            current: false,
            pinned: false,
            unused: false,
            restorable: true,
        }
    }

    #[test]
    fn history_rows_table() {
        let game = super::sync_tests::game(std::path::Path::new("."));
        let mut hardcore = listed_snap(1, "channel", None, false);
        hardcore.is_hardcore = true;
        let snapshots = [
            listed_snap(5, "channel", Some(("dev", Some("Mac"))), false),
            listed_snap(4, "channel", Some(("tv", Some("Living room PC"))), false),
            listed_snap(3, "channel", Some(("web", None)), true),
            listed_snap(2, "branch", None, false),
            hardcore,
        ];
        let rows = history_rows(&game, &snapshots, Some(&snapshots[0]), "c1", "dev");
        assert_eq!(
            rows,
            [
                HistoryRow {
                    current: true,
                    restorable: false,
                    ..row(5, "2026-12-05T10:00:00+00:00", "This computer")
                },
                row(4, "2026-12-04T10:00:00+00:00", "Living room PC"),
                HistoryRow {
                    pinned: true,
                    ..row(3, "2026-12-03T10:00:00+00:00", "")
                },
                HistoryRow {
                    unused: true,
                    ..row(2, "2026-12-02T10:00:00+00:00", "")
                },
                // A hardcore snapshot holds no states; brought back without hardcore it would
                // clear every state here.
                HistoryRow {
                    restorable: false,
                    ..row(1, "2026-12-01T10:00:00+00:00", "")
                },
            ]
        );
        let none = history_rows(&game, &snapshots, None, "c1", "dev");
        assert!(none.iter().all(|r| !r.current));
        assert_eq!(none.iter().filter(|r| r.restorable).count(), 4);
    }

    #[test]
    fn nothing_is_restorable_under_a_hardcore_current() {
        let game = super::sync_tests::game(std::path::Path::new("."));
        let mut current = listed_snap(5, "channel", None, false);
        current.is_hardcore = true;
        let snapshots = [current.clone(), listed_snap(4, "channel", None, false)];
        let rows = history_rows(&game, &snapshots, Some(&current), "c1", "dev");
        assert!(rows.iter().all(|r| !r.restorable), "{rows:?}");
        assert!(rows[0].current);
    }

    fn snap(emulator: Option<&str>, core: Option<&str>, format: Option<&str>) -> Snapshot {
        Snapshot {
            id: 1,
            kind: "channel".into(),
            parent_snapshot_id: None,
            channel_id: None,
            device: None,
            is_hardcore: false,
            is_pinned: false,
            created_at: "2024-01-01T00:00:00Z".into(),
            save: Some(SnapshotSave {
                id: 2,
                content_hash: Some("h".into()),
                shape: None,
                format: format.map(String::from),
                emulator: emulator.map(String::from),
                core: core.map(String::from),
                download_path: String::new(),
            }),
            states: BTreeMap::new(),
        }
    }

    #[test]
    fn save_compatibility_uses_the_emulator_then_the_core() {
        let game = super::sync_tests::game(std::path::Path::new("."));
        for (emulator, core, format, readable) in [
            (Some("nestopia"), None, None, true),
            (Some("snes9x"), Some("nestopia"), None, false),
            (None, Some("snes9x"), None, false),
            (None, Some("nestopia"), None, true),
            (None, None, None, true),
            (Some("nestopia"), None, Some("neutral"), false),
        ] {
            let snapshot = snap(emulator, core, format);
            assert_eq!(can_read(&snapshot, &game, false), readable, "{snapshot:?}");
        }
        let card = GameSaves {
            platform_slug: "psx".into(),
            emulator: "swanstation".into(),
            save_emulator: "swanstation".into(),
            ..game
        };
        let snapshot = snap(Some("mednafen_psx_hw"), None, Some("neutral"));
        assert!(can_read(&snapshot, &card, false));
    }

    #[test]
    fn content_of_takes_only_our_slots_of_the_core() {
        let mut s = snap(None, None, None);
        let state = |h: Option<&str>| SnapshotState {
            file_name: String::new(),
            id: 1,
            content_hash: h.map(String::from),
            download_path: String::new(),
            screenshot: None,
        };
        s.states.insert(
            "mgba".into(),
            BTreeMap::from([
                ("auto".into(), state(Some("a"))),
                ("slot-2".into(), state(None)),
                ("0".into(), state(Some("z"))),
            ]),
        );
        s.states.insert(
            "other".into(),
            BTreeMap::from([("auto".into(), state(Some("q")))]),
        );
        let got = content_of(Some(&s), "mgba");
        assert_eq!(
            got,
            c(Some("h"), &[("auto", "a"), ("slot-1", "z"), ("slot-2", "")])
        );
        assert_eq!(content_of(None, "mgba"), Content::default());
    }
}

#[cfg(test)]
mod sync_tests {
    use super::*;
    use crate::romm::client::tests::base_of;
    use crate::saves::{md5_hex, SRAM_FILE};
    use crate::store::ChannelRecord;
    use serde_json::{json, Value};
    use std::path::Path;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const CORE: &str = "nestopia";
    const AT: &str = "2026-12-07T10:00:00+00:00";

    pub(super) fn game(dir: &Path) -> GameSaves {
        GameSaves {
            rom_id: 5,
            dir: dir.to_path_buf(),
            title: "Zelda".into(),
            emulator: CORE.into(),
            save_file: SRAM_FILE.into(),
            save_emulator: CORE.into(),
            patched: false,
            playthrough: None,
            variant: None,
            states_core: None,
            state_base: "Zelda".into(),
            channel_file_id: Some(7),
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

    fn read(dir: &Path, name: &str) -> Option<Vec<u8>> {
        std::fs::read(dir.join(name)).ok()
    }

    /// Every file under the game's backup folder, by name, with its bytes.
    fn backups(dir: &Path) -> Vec<(String, Vec<u8>)> {
        let mut found = Vec::new();
        for stamp in std::fs::read_dir(dir.join("backup"))
            .into_iter()
            .flatten()
            .flatten()
        {
            for file in std::fs::read_dir(stamp.path()).unwrap().flatten() {
                found.push((
                    file.file_name().to_string_lossy().into_owned(),
                    std::fs::read(file.path()).unwrap(),
                ));
            }
        }
        found.sort();
        found
    }

    /// A snapshot whose save and states are fetched from `/api/dl/<hash>`.
    fn snap(id: i64, save: Option<&[u8]>, states: &[(&str, &[u8])]) -> Value {
        let state = |(i, (slot, bytes)): (usize, &(&str, &[u8]))| {
            (
                slot.to_string(),
                json!({"id": 100 + i, "content_hash": h(bytes),
                       "download_path": format!("/api/dl/{}", h(bytes)), "screenshot": null}),
            )
        };
        let bank: serde_json::Map<String, Value> = states.iter().enumerate().map(state).collect();
        json!({
            "id": id, "kind": "channel", "parent_snapshot_id": null,
            "channel_id": "c1", "device": null, "is_hardcore": false, "is_pinned": false,
            "created_at": AT,
            "save": save.map(|b| json!({"id": 50, "content_hash": h(b), "shape": "SINGLE",
                "format": "native", "emulator": CORE, "core": CORE,
                "download_path": format!("/api/dl/{}", h(b))})),
            "states": if bank.is_empty() { json!({}) } else { json!({CORE: bank}) },
        })
    }

    fn channel(id: &str, label: &str, current: Option<Value>) -> Value {
        json!({"id": id, "label": label, "is_own": true, "is_hardcore": false,
               "rom_file_id": 7, "created_at": AT, "current": current})
    }

    async fn listed(server: &MockServer, channels: Value) {
        Mock::given(method("GET"))
            .and(path("/api/channels"))
            .and(query_param("rom_file_id", "7"))
            .and(query_param("device_id", "dev"))
            .respond_with(ResponseTemplate::new(200).set_body_json(channels))
            .mount(server)
            .await;
    }

    async fn serves(server: &MockServer, bytes: &[u8], times: u64) {
        Mock::given(method("GET"))
            .and(path(format!("/api/dl/{}", h(bytes))))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes.to_vec()))
            .expect(times)
            .mount(server)
            .await;
    }

    async fn holds(server: &MockServer, id: i64, times: u64) {
        Mock::given(method("GET"))
            .and(path(format!("/api/snapshots/{id}")))
            .and(query_param("hold", "true"))
            .and(query_param("device_id", "dev"))
            .respond_with(ResponseTemplate::new(200).set_body_json(snap(id, None, &[])))
            .expect(times)
            .mount(server)
            .await;
    }

    /// RomM's routes from before channels, holding `saves` for the in-game save and no states.
    async fn old_routes(server: &MockServer, saves: Value) {
        Mock::given(method("GET"))
            .and(path("/api/saves"))
            .and(query_param("device_id", "dev"))
            .respond_with(ResponseTemplate::new(200).set_body_json(saves))
            .mount(server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/states"))
            .and(query_param("rom_id", "5"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .mount(server)
            .await;
    }

    /// A save an older RomP left on RomM's old routes.
    fn old_save(id: i64, bytes: &[u8]) -> Value {
        json!({"id": id, "rom_id": 5, "file_name": "Zelda.srm", "slot": "autosave",
               "updated_at": AT, "content_hash": h(bytes), "emulator": CORE})
    }

    async fn old_uploads(server: &MockServer, status: u16, times: u64) {
        Mock::given(method("POST"))
            .and(path("/api/saves"))
            .respond_with(ResponseTemplate::new(status).set_body_json(old_save(21, b"")))
            .expect(times)
            .mount(server)
            .await;
    }

    async fn requests_to(server: &MockServer, at: &str) -> usize {
        server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.url.path() == at)
            .count()
    }

    async fn push_answers(server: &MockServer, status: u16, body: Value) {
        Mock::given(method("POST"))
            .and(path("/api/snapshots"))
            .and(query_param("device_id", "dev"))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .mount(server)
            .await;
    }

    /// Answers the first push only, ahead of any other push mock.
    async fn first_push_answers(server: &MockServer, status: u16, body: Value) {
        Mock::given(method("POST"))
            .and(path("/api/snapshots"))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(server)
            .await;
    }

    async fn no_push(server: &MockServer) {
        Mock::given(method("POST"))
            .and(path("/api/snapshots"))
            .respond_with(ResponseTemplate::new(500))
            .expect(0)
            .mount(server)
            .await;
    }

    struct Push {
        manifest: Value,
        parts: Vec<String>,
    }

    async fn pushes(server: &MockServer) -> Vec<Push> {
        server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.method.as_str() == "POST" && r.url.path() == "/api/snapshots")
            .map(|r| {
                let body = String::from_utf8_lossy(&r.body).into_owned();
                let start = body.find("name=\"manifest\"").unwrap();
                let json_start = start + body[start..].find("\r\n\r\n").unwrap() + 4;
                let json_end = json_start + body[json_start..].find("\r\n--").unwrap();
                let parts = body
                    .split("form-data; name=\"")
                    .skip(1)
                    .map(|rest| rest[..rest.find('"').unwrap()].to_string())
                    .filter(|name| name != "manifest")
                    .collect();
                Push {
                    manifest: serde_json::from_str(&body[json_start..json_end]).unwrap(),
                    parts,
                }
            })
            .collect()
    }

    fn record(store: &Mutex<Store>) -> Option<ChannelRecord> {
        store.lock().unwrap().channel_record(5, "", CORE)
    }

    fn held(
        store: &Mutex<Store>,
        channel: &str,
        snapshot: i64,
        save: Option<&[u8]>,
        states: &[(&str, &[u8])],
    ) {
        let record = ChannelRecord {
            channel_id: channel.into(),
            held_snapshot_id: Some(snapshot),
            held_save_hash: save.map(h),
            local_save_hash: save.map(h),
            states: BTreeMap::from([(
                CORE.to_string(),
                states.iter().map(|(s, b)| (s.to_string(), h(b))).collect(),
            )]),
            adopted: true,
        };
        store
            .lock()
            .unwrap()
            .set_channel_record(5, "", CORE, &record);
    }

    fn slots(record: &ChannelRecord) -> BTreeMap<String, String> {
        record.states.get(CORE).cloned().unwrap_or_default()
    }

    fn is_uuid(id: &str) -> bool {
        id.len() == 36
            && id.char_indices().all(|(i, c)| {
                if [8, 13, 18, 23].contains(&i) {
                    c == '-'
                } else {
                    c.is_ascii_hexdigit()
                }
            })
    }

    async fn sync(server: &MockServer, store: &Mutex<Store>, dir: &Path) -> Result<Outcome, Error> {
        sync_with(server, store, dir, Session::default()).await
    }

    async fn sync_with(
        server: &MockServer,
        store: &Mutex<Store>,
        dir: &Path,
        session: Session<'_>,
    ) -> Result<Outcome, Error> {
        sync_channel(&client(server), store, "dev", &game(dir), session).await
    }

    #[tokio::test]
    async fn a_game_without_a_channel_file_does_not_sync() {
        let server = MockServer::start().await;
        let dir = tempfile::tempdir().unwrap();
        let game = GameSaves {
            channel_file_id: None,
            ..game(dir.path())
        };
        let result =
            sync_channel(&client(&server), &store(), "dev", &game, Session::default()).await;
        assert!(matches!(result, Err(Error::Decode(_))), "{result:?}");
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    fn gba_game(dir: &Path) -> GameSaves {
        GameSaves {
            platform_slug: "gba".into(),
            emulator: "mgba".into(),
            save_emulator: "mgba".into(),
            playthrough: Some("c1".into()),
            variant: Some("channel-c1".into()),
            ..game(dir)
        }
    }

    fn argosy_gba(bytes: &[u8]) -> Value {
        let mut current = snap(8, Some(bytes), &[]);
        current["parent_snapshot_id"] = json!(7);
        current["save"]["format"] = json!("neutral");
        current["save"]["emulator"] = json!("libretro");
        current["save"]["core"] = json!("mgba");
        current
    }

    fn held_gba(store: &Mutex<Store>, game: &GameSaves, bytes: &[u8]) -> ChannelRecord {
        put(&game.dir, SRAM_FILE, bytes);
        let previous = ChannelRecord {
            channel_id: "c1".into(),
            held_snapshot_id: Some(7),
            held_save_hash: Some(h(bytes)),
            local_save_hash: Some(h(bytes)),
            adopted: true,
            ..ChannelRecord::default()
        };
        save_record(store, game, &previous);
        previous
    }

    #[test]
    fn argosy_gba_keeps_the_named_playthrough_available() {
        let game = gba_game(Path::new("."));
        let named =
            |s| serde_json::from_value::<Channel>(channel("c1", "First run", Some(s))).unwrap();
        let mut run = named(argosy_gba(&[8; 512]));
        assert!(compatible_channel(&run, &game));
        let mut other = game.clone();
        for platform in ["gb", "gbc"] {
            other.platform_slug = platform.into();
            assert!(!compatible_channel(&run, &other));
        }
        other.platform_slug = "gba".into();
        other.patched = true;
        assert!(!compatible_channel(&run, &other));
        for (field, value) in [
            ("core", json!("vba_next")),
            ("emulator", json!("mgba_standalone")),
            ("shape", json!("MULTI")),
            ("shape", Value::Null),
            ("content_hash", Value::Null),
        ] {
            let mut other = argosy_gba(&[8; 512]);
            other["save"][field] = value;
            assert!(!compatible_channel(&named(other), &game), "{field}");
        }
        run.is_own = false;
        assert!(!compatible_channel(&run, &game));
    }

    #[test]
    fn argosy_gba_follows_the_default_unless_protected_or_already_separate() {
        let mut game = gba_game(Path::new("."));
        let mut first: Channel =
            serde_json::from_value(channel("c1", "default", Some(argosy_gba(&[8; 512])))).unwrap();
        let own: Channel =
            serde_json::from_value(channel("own", "default (RomP mgba)", None)).unwrap();
        game.variant = None;
        game.playthrough = None;
        assert_eq!(
            selected_channel(std::slice::from_ref(&first), &game),
            Some(&first)
        );
        for (channel, current) in [(false, false), (true, false), (false, true), (true, true)] {
            first.is_hardcore = channel;
            first.current.as_mut().unwrap().is_hardcore = current;
            let both = [first.clone(), own.clone()];
            assert_eq!(selected_channel(&both, &game), Some(&own));
            if channel || current {
                assert_eq!(selected_channel(&both[..1], &game), None);
                assert!(!compatible_channel(&first, &game));
            }
        }
    }

    #[tokio::test]
    async fn argosy_gba_retries_a_bad_download_without_advancing_or_pushing() {
        let server = MockServer::start().await;
        let mut current = argosy_gba(&[8; 512]);
        current["save"]["content_hash"] = json!(h(&[9; 512]));
        listed(&server, json!([channel("c1", "First run", Some(current))])).await;
        serves(&server, &[8; 512], 2).await;
        holds(&server, 8, 0).await;
        no_push(&server).await;
        let dir = tempfile::tempdir().unwrap();
        let game = gba_game(dir.path());
        let store = store();
        let before = [7; 512];
        let previous = held_gba(&store, &game, &before);
        let client = client(&server);
        let sync = || sync_channel(&client, &store, "dev", &game, Session::default());
        for _ in 0..2 {
            assert_eq!(sync().await.unwrap(), Outcome::Unreadable);
            assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), before);
            assert_eq!(load_record(&store, &game, "c1"), previous);
            assert!(backups(dir.path()).is_empty());
        }
        put(dir.path(), SRAM_FILE, &[10; 512]);
        assert!(matches!(sync().await.unwrap(), Outcome::Conflict(_)));
        assert_eq!(load_record(&store, &game, "c1"), previous);
    }

    #[tokio::test]
    async fn an_unreadable_gba_save_does_not_adopt_the_default_channel() {
        let mut zipped = vec![8; 512];
        zipped[..4].copy_from_slice(b"PK\x03\x04");
        for bytes in [vec![8; 1024], zipped] {
            let server = MockServer::start().await;
            old_routes(&server, json!([])).await;
            let current = argosy_gba(&bytes);
            listed(&server, json!([channel("c1", "default", Some(current))])).await;
            serves(&server, &bytes, 1).await;
            holds(&server, 8, 0).await;
            no_push(&server).await;
            let dir = tempfile::tempdir().unwrap();
            let game = GameSaves {
                playthrough: None,
                variant: None,
                ..gba_game(dir.path())
            };
            let store = store();
            assert_eq!(
                sync_channel(&client(&server), &store, "dev", &game, Session::default())
                    .await
                    .unwrap(),
                Outcome::Unreadable
            );
            assert!(read(dir.path(), SRAM_FILE).is_none());
            assert!(store
                .lock()
                .unwrap()
                .channel_record(5, "", "mgba")
                .is_none());
        }
    }

    #[tokio::test]
    async fn only_an_auto_state_carried_over_from_before_a_new_save_skips_resume() {
        for carried in [true, false] {
            let server = MockServer::start().await;
            let dir = tempfile::tempdir().unwrap();
            let game = gba_game(dir.path());
            let store = store();
            let mut record = held_gba(&store, &game, &[7; 512]);
            put(dir.path(), "auto.state", b"old");
            set_slot(&mut record, "mgba", "auto", Some(h(b"old")));
            save_record(&store, &game, &record);
            assert!(can_resume(&store, &game));

            let auto = if carried { b"old" } else { b"new" };
            let mut current = argosy_gba(&[8; 512]);
            current["states"] = json!({"mgba": {"auto": {
                "id": 100, "content_hash": h(auto), "download_path": format!("/api/dl/{}", h(auto))
            }}});
            listed(&server, json!([channel("c1", "First run", Some(current))])).await;
            serves(&server, &[8; 512], 1).await;
            serves(&server, auto, u64::from(!carried)).await;
            holds(&server, 8, 1).await;
            no_push(&server).await;
            let client = client(&server);
            let sync = || sync_channel(&client, &store, "dev", &game, Session::default());
            assert_eq!(sync().await.unwrap(), Outcome::Downloaded);
            assert_eq!(sync().await.unwrap(), Outcome::InSync);
            assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), [8; 512]);
            assert_eq!(read(dir.path(), "auto.state").unwrap(), auto);
            assert_eq!(can_resume(&store, &game), !carried);
            put(dir.path(), "auto.state", b"next session");
            assert!(can_resume(&store, &game));
        }
    }

    #[tokio::test]
    async fn a_failed_slot_download_keeps_the_old_auto_state_out_of_resume() {
        let server = MockServer::start().await;
        let dir = tempfile::tempdir().unwrap();
        let game = gba_game(dir.path());
        let store = store();
        let mut record = held_gba(&store, &game, &[7; 512]);
        put(dir.path(), "auto.state", b"old");
        set_slot(&mut record, "mgba", "auto", Some(h(b"old")));
        save_record(&store, &game, &record);

        let mut current = argosy_gba(&[8; 512]);
        current["states"] = json!({"mgba": {
            "auto": {"id": 100, "content_hash": h(b"old"), "download_path": "/api/old"},
            "0": {"id": 101, "content_hash": h(b"slot"), "download_path": format!("/api/dl/{}", h(b"slot"))}
        }});
        listed(&server, json!([channel("c1", "First run", Some(current))])).await;
        serves(&server, &[8; 512], 1).await;
        holds(&server, 8, 1).await;
        no_push(&server).await;
        let client = client(&server);
        let sync = || sync_channel(&client, &store, "dev", &game, Session::default());
        assert!(matches!(sync().await, Err(Error::Status(404))));
        assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), [8; 512]);
        assert!(!can_resume(&store, &game));
        serves(&server, b"slot", 1).await;
        assert_eq!(sync().await.unwrap(), Outcome::Downloaded);
        assert_eq!(read(dir.path(), "auto.state").unwrap(), b"old");
        assert!(!can_resume(&store, &game));
    }

    #[tokio::test]
    async fn argosy_gba_syncs_progress_on_the_same_playthrough() {
        let server = MockServer::start().await;
        let before = vec![7; 131_072];
        let after = vec![8; 131_072];
        let edited = vec![9; 131_072];
        let state = b"Argosy state";
        let mut current = argosy_gba(&after);
        current["states"] = json!({"mgba": {"0": {
            "id": 100, "core_version": "0.10.4", "content_hash": h(state),
            "download_path": format!("/api/dl/{}", h(state))
        }}});
        listed(
            &server,
            json!([channel("c1", "First run", Some(current.clone()))]),
        )
        .await;
        serves(&server, &after, 1).await;
        serves(&server, state, 1).await;
        holds(&server, 8, 1).await;
        let dir = tempfile::tempdir().unwrap();
        let game = gba_game(dir.path());
        let store = store();
        held_gba(&store, &game, &before);
        let client = client(&server);
        let session = Session {
            hardcore: false,
            core_version: Some("0.10.5"),
        };
        let protected = Session {
            hardcore: true,
            ..session
        };
        assert!(sync_channel(&client, &store, "dev", &game, protected)
            .await
            .is_err());
        assert_eq!(load_record(&store, &game, "c1").held_snapshot_id, Some(7));
        let sync = || sync_channel(&client, &store, "dev", &game, session);
        assert_eq!(sync().await.unwrap(), Outcome::Downloaded);
        assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), after);
        assert_eq!(read(&game.states_dir(), "slot-1.state").unwrap(), state);
        assert_eq!(backups(dir.path()), [(SRAM_FILE.into(), before)]);
        assert_eq!(load_record(&store, &game, "c1").held_snapshot_id, Some(8));
        assert_eq!(sync().await.unwrap(), Outcome::InSync);
        assert!(pushes(&server).await.is_empty());

        put(dir.path(), SRAM_FILE, &edited);
        let mut next = snap(9, Some(&edited), &[]);
        next["parent_snapshot_id"] = json!(8);
        next["save"]["emulator"] = json!("mgba");
        next["save"]["core"] = json!("mgba");
        next["states"] = current["states"].clone();
        push_answers(&server, 201, next).await;
        assert_eq!(sync().await.unwrap(), Outcome::Uploaded);
        let sent = pushes(&server).await;
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].parts, ["save"]);
        assert_eq!(sent[0].manifest["channel_id"], "c1");
        assert_eq!(sent[0].manifest["expected_current_id"], 8);
        assert_eq!(sent[0].manifest["save"]["hash"], h(&edited));
        assert_eq!(sent[0].manifest["states"]["mgba"]["0"], h(state));
    }

    #[tokio::test]
    async fn a_named_playthrough_writes_only_its_selected_channel() {
        let server = MockServer::start().await;
        listed(
            &server,
            json!([
                channel("other", "default", None),
                channel("c1", "First run", None)
            ]),
        )
        .await;
        push_answers(&server, 201, snap(10, Some(b"P"), &[])).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"P");
        let game = GameSaves {
            playthrough: Some("c1".into()),
            variant: Some("channel-c1".into()),
            ..game(dir.path())
        };
        let store = store();
        let result = sync_channel(&client(&server), &store, "dev", &game, Session::default())
            .await
            .unwrap();
        assert_eq!(result, Outcome::Uploaded);
        let sent = pushes(&server).await;
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].manifest["channel_id"], "c1");
        assert_eq!(sent[0].manifest["label"], "First run");
        assert!(record(&store).is_none());
        assert!(store
            .lock()
            .unwrap()
            .channel_record(5, "channel-c1", CORE)
            .is_some());
    }

    #[tokio::test]
    async fn a_removed_playthrough_does_not_fall_back_to_default() {
        let server = MockServer::start().await;
        listed(&server, json!([channel("other", "default", None)])).await;
        let dir = tempfile::tempdir().unwrap();
        let game = GameSaves {
            playthrough: Some("removed".into()),
            ..game(dir.path())
        };
        assert!(
            sync_channel(&client(&server), &store(), "dev", &game, Session::default())
                .await
                .is_err()
        );
        assert!(pushes(&server).await.is_empty());
    }

    #[tokio::test]
    async fn a_first_push_creates_the_channel() {
        let server = MockServer::start().await;
        old_routes(&server, json!([old_save(20, b"S")])).await;
        listed(&server, json!([])).await;
        first_push_answers(
            &server,
            400,
            json!({"missing": ["save", "state:nestopia:auto"]}),
        )
        .await;
        push_answers(&server, 201, snap(10, Some(b"S"), &[("auto", b"A")])).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S");
        put(dir.path(), "auto.state", b"A");
        let store = store();
        assert_eq!(
            sync(&server, &store, dir.path()).await.unwrap(),
            Outcome::Uploaded
        );
        let pushes = pushes(&server).await;
        assert_eq!(pushes.len(), 2);
        assert!(pushes[0].parts.is_empty());
        assert_eq!(pushes[1].manifest, pushes[0].manifest);
        let m = &pushes[1].manifest;
        let id = m["channel_id"].as_str().unwrap();
        assert!(is_uuid(id), "{id}");
        assert_eq!(m["label"], "default");
        assert_eq!(m["rom_file_id"], 7);
        assert!(m.get("expected_current_id").is_some_and(Value::is_null));
        assert_eq!(
            m["save"],
            json!({"hash": h(b"S"), "shape": "SINGLE", "format": "native"})
        );
        assert_eq!(m["states"], json!({CORE: {"auto": h(b"A")}}));
        assert_eq!(m["emulator"], CORE);
        assert_eq!(m["core"], CORE);
        assert_eq!(m["is_hardcore"], false);
        assert_eq!(pushes[1].parts, ["save", "state:nestopia:auto"]);
        let record = record(&store).unwrap();
        assert_eq!(record.channel_id, id);
        assert!(record.adopted);
        assert_eq!(record.held_snapshot_id, Some(10));
        assert_eq!(record.held_save_hash, Some(h(b"S")));
        assert_eq!(record.local_save_hash, Some(h(b"S")));
        assert_eq!(slots(&record), BTreeMap::from([("auto".into(), h(b"A"))]));
    }

    #[tokio::test]
    async fn nothing_changed_makes_no_push() {
        let server = MockServer::start().await;
        let current = snap(3, Some(b"S"), &[("auto", b"A")]);
        listed(&server, json!([channel("c1", "default", Some(current))])).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S");
        put(dir.path(), "auto.state", b"A");
        let store = store();
        held(&store, "c1", 3, Some(b"S"), &[("auto", b"A")]);
        let before = record(&store);
        assert_eq!(
            sync(&server, &store, dir.path()).await.unwrap(),
            Outcome::InSync
        );
        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].url.path(), "/api/channels");
        assert_eq!(record(&store), before);
    }

    #[tokio::test]
    async fn a_change_on_romm_comes_down_with_a_backup() {
        let server = MockServer::start().await;
        let mut current = snap(4, Some(b"S1"), &[("1", b"B1")]);
        current["states"][CORE]["1"]["screenshot"] =
            json!({"id": 9, "download_path": "/api/dl/shot"});
        listed(&server, json!([channel("c1", "default", Some(current))])).await;
        serves(&server, b"S1", 1).await;
        serves(&server, b"B1", 1).await;
        Mock::given(method("GET"))
            .and(path("/api/dl/shot"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(b"P1".to_vec()))
            .mount(&server)
            .await;
        holds(&server, 4, 1).await;
        no_push(&server).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S0");
        put(dir.path(), "slot-2.state", b"B0");
        put(dir.path(), "slot-2.png", b"P0");
        let store = store();
        held(&store, "c1", 3, Some(b"S0"), &[("slot-2", b"B0")]);
        assert_eq!(
            sync(&server, &store, dir.path()).await.unwrap(),
            Outcome::Downloaded
        );
        assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), b"S1");
        assert_eq!(read(dir.path(), "slot-2.state").unwrap(), b"B1");
        assert_eq!(read(dir.path(), "slot-2.png").unwrap(), b"P1");
        assert_eq!(
            backups(dir.path()),
            [
                (SRAM_FILE.to_string(), b"S0".to_vec()),
                ("slot-2.state".to_string(), b"B0".to_vec())
            ]
        );
        let record = record(&store).unwrap();
        assert_eq!(record.held_snapshot_id, Some(4));
        assert_eq!(record.held_save_hash, Some(h(b"S1")));
        assert_eq!(record.local_save_hash, Some(h(b"S1")));
        assert_eq!(
            slots(&record),
            BTreeMap::from([("slot-2".into(), h(b"B1"))])
        );
    }

    #[tokio::test]
    async fn a_slot_gone_from_romm_is_removed_here_after_a_backup() {
        let server = MockServer::start().await;
        let current = snap(4, Some(b"S"), &[]);
        listed(&server, json!([channel("c1", "default", Some(current))])).await;
        holds(&server, 4, 1).await;
        no_push(&server).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S");
        put(dir.path(), "slot-3.state", b"C0");
        put(dir.path(), "slot-3.png", b"P0");
        let store = store();
        held(&store, "c1", 3, Some(b"S"), &[("slot-3", b"C0")]);
        assert_eq!(
            sync(&server, &store, dir.path()).await.unwrap(),
            Outcome::Downloaded
        );
        assert_eq!(read(dir.path(), "slot-3.state"), None);
        assert_eq!(read(dir.path(), "slot-3.png"), None);
        assert_eq!(
            backups(dir.path()),
            [("slot-3.state".to_string(), b"C0".to_vec())]
        );
        let record = record(&store).unwrap();
        assert_eq!(record.held_snapshot_id, Some(4));
        assert!(slots(&record).is_empty());
    }

    #[tokio::test]
    async fn a_change_here_goes_up_on_the_current() {
        let server = MockServer::start().await;
        let current = snap(5, Some(b"S0"), &[("auto", b"A0")]);
        listed(&server, json!([channel("c1", "default", Some(current))])).await;
        push_answers(&server, 201, snap(6, Some(b"S1"), &[("auto", b"A0")])).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S1");
        put(dir.path(), "auto.state", b"A0");
        let store = store();
        held(&store, "c1", 3, Some(b"S0"), &[("auto", b"A0")]);
        assert_eq!(
            sync(&server, &store, dir.path()).await.unwrap(),
            Outcome::Uploaded
        );
        let pushes = pushes(&server).await;
        assert_eq!(pushes.len(), 1);
        assert_eq!(pushes[0].manifest["expected_current_id"], 5);
        assert_eq!(pushes[0].manifest["channel_id"], "c1");
        assert_eq!(pushes[0].parts, ["save"]);
        assert_eq!(record(&store).unwrap().held_snapshot_id, Some(6));
    }

    #[tokio::test]
    async fn changes_to_different_items_merge() {
        let server = MockServer::start().await;
        let current = snap(4, Some(b"S0"), &[("auto", b"A1")]);
        listed(&server, json!([channel("c1", "default", Some(current))])).await;
        serves(&server, b"A1", 1).await;
        holds(&server, 4, 1).await;
        push_answers(&server, 201, snap(5, Some(b"S1"), &[("auto", b"A1")])).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S1");
        put(dir.path(), "auto.state", b"A0");
        let store = store();
        held(&store, "c1", 3, Some(b"S0"), &[("auto", b"A0")]);
        assert_eq!(
            sync(&server, &store, dir.path()).await.unwrap(),
            Outcome::Uploaded
        );
        assert_eq!(read(dir.path(), "auto.state").unwrap(), b"A1");
        assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), b"S1");
        let pushes = pushes(&server).await;
        assert_eq!(pushes.len(), 1);
        assert_eq!(pushes[0].parts, ["save"]);
        assert_eq!(pushes[0].manifest["expected_current_id"], 4);
        assert_eq!(
            pushes[0].manifest["states"],
            json!({CORE: {"auto": h(b"A1")}})
        );
        let record = record(&store).unwrap();
        assert_eq!(record.held_snapshot_id, Some(5));
        assert_eq!(record.held_save_hash, Some(h(b"S1")));
        assert_eq!(slots(&record), BTreeMap::from([("auto".into(), h(b"A1"))]));
    }

    #[tokio::test]
    async fn the_same_item_changed_twice_asks_and_pushes_nothing() {
        let server = MockServer::start().await;
        let current = snap(4, Some(b"S2"), &[]);
        listed(&server, json!([channel("c1", "default", Some(current))])).await;
        serves(&server, b"S2", 0).await;
        no_push(&server).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S1");
        let store = store();
        held(&store, "c1", 3, Some(b"S0"), &[]);
        let before = record(&store);
        let Outcome::Conflict(conflict) = sync(&server, &store, dir.path()).await.unwrap() else {
            panic!("expected a conflict");
        };
        assert!(!conflict.hardcore);
        assert_eq!(conflict.server_at.as_deref(), Some(AT));
        assert!(conflict.local_at.is_some());
        assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), b"S1");
        assert_eq!(record(&store), before);
    }

    #[tokio::test]
    async fn old_and_identical_slots_are_renamed_in_one_snapshot_without_uploading_files() {
        let server = MockServer::start().await;
        let old = snap(
            4,
            Some(b"S"),
            &[("slot-1", b"A"), ("slot-5", b"B"), ("4", b"B"), ("8", b"W")],
        );
        listed(&server, json!([channel("c1", "default", Some(old))])).await;
        push_answers(
            &server,
            201,
            snap(5, Some(b"S"), &[("0", b"A"), ("4", b"B"), ("8", b"W")]),
        )
        .await;
        holds(&server, 5, 1).await;
        let dir = tempfile::tempdir().unwrap();
        let store = store();
        put(dir.path(), SRAM_FILE, b"S");
        put(dir.path(), "slot-1.state", b"A");
        put(dir.path(), "slot-5.state", b"B");
        held(
            &store,
            "c1",
            4,
            Some(b"S"),
            &[("slot-1", b"A"), ("slot-5", b"B")],
        );
        sync(&server, &store, dir.path()).await.unwrap();
        let sent = pushes(&server).await;
        assert_eq!(sent.len(), 1);
        assert!(sent[0].parts.is_empty());
        assert_eq!(sent[0].manifest["expected_current_id"], 4);
        assert!(sent[0].manifest.get("save").is_none());
        assert_eq!(
            sent[0].manifest["states"],
            json!({CORE:{"0":h(b"A"),"4":h(b"B"),"8":h(b"W")}})
        );
        assert_eq!(record(&store).unwrap().held_snapshot_id, Some(5));
        assert!(backups(dir.path()).is_empty());
    }

    async fn answer_slot(
        server: &MockServer,
        store: &Mutex<Store>,
        dir: &Path,
        question: &ChannelConflict,
        keep: crate::saves::Keep,
    ) -> Result<Outcome, Error> {
        resolve_channel(
            &client(server),
            store,
            "dev",
            &game(dir),
            Session::default(),
            question,
            keep,
        )
        .await
    }

    #[tokio::test]
    async fn either_choice_keeps_both_states_and_their_pictures() {
        use crate::saves::Keep;
        for keep in [Keep::Local, Keep::Server] {
            let server = MockServer::start().await;
            let mut old = snap(4, None, &[("slot-1", b"A"), ("0", b"B")]);
            old["states"][CORE]["slot-1"]["file_name"] =
                json!("Zelda [2026-11-06_01-02-03-456].state0");
            listed(&server, json!([channel("c1", "default", Some(old))])).await;
            let (first, second) = if keep == Keep::Local {
                (b"A", b"B")
            } else {
                (b"B", b"A")
            };
            let mut new = snap(5, None, &[("0", first), ("1", second)]);
            for (key, bytes) in [("0", first), ("1", second)] {
                let pic = [b'P', bytes[0]];
                new["states"][CORE][key]["screenshot"] =
                    json!({"id":7,"download_path":format!("/api/dl/{}",h(&pic))});
                let downloads = u64::from(key == "1" || keep == Keep::Server);
                serves(&server, bytes, downloads).await;
                serves(&server, &pic, downloads).await;
            }
            push_answers(&server, 201, new).await;
            holds(&server, 5, 1).await;
            let dir = tempfile::tempdir().unwrap();
            let store = store();
            put(dir.path(), "slot-1.state", b"A");
            put(dir.path(), "slot-1.png", b"PA");
            held(&store, "c1", 4, None, &[("slot-1", b"A")]);
            let Outcome::Conflict(question) = sync(&server, &store, dir.path()).await.unwrap()
            else {
                panic!("expected a slot choice")
            };
            let pair = question.renames.as_ref().unwrap().next().unwrap();
            assert_eq!((pair.number, pair.free), (1, 1));
            assert_eq!(
                question.local_at.as_deref(),
                Some("2026-11-06T01:02:03+00:00")
            );
            assert!(pushes(&server).await.is_empty());
            assert_eq!(
                answer_slot(&server, &store, dir.path(), &question, keep)
                    .await
                    .unwrap(),
                Outcome::Downloaded
            );
            let sent = pushes(&server).await;
            assert_eq!(sent.len(), 1);
            assert!(sent[0].parts.is_empty());
            assert_eq!(
                sent[0].manifest["states"],
                json!({CORE:{"0":h(first),"1":h(second)}})
            );
            for (slot, bytes) in [(1, first), (2, second)] {
                assert_eq!(
                    read(dir.path(), &format!("slot-{slot}.state")).unwrap(),
                    bytes
                );
                assert_eq!(
                    read(dir.path(), &format!("slot-{slot}.png")).unwrap(),
                    [b'P', bytes[0]]
                );
            }
        }
    }

    #[tokio::test]
    async fn several_collisions_reserve_distinct_slots_and_a_stale_answer_moves_nothing() {
        use crate::saves::Keep;
        let server = MockServer::start().await;
        let current = snap(
            4,
            None,
            &[
                ("slot-1", b"A"),
                ("0", b"B"),
                ("slot-2", b"C"),
                ("1", b"D"),
                ("slot-3", b"E"),
                ("5", b"F"),
            ],
        );
        listed(
            &server,
            json!([channel("c1", "default", Some(current.clone()))]),
        )
        .await;
        let store = store();
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), "slot-4.state", b"local");
        held(&store, "c1", 4, None, &[("slot-5", b"deleted")]);
        let Outcome::Conflict(first) = sync(&server, &store, dir.path()).await.unwrap() else {
            panic!()
        };
        assert_eq!(first.renames.as_ref().unwrap().next().unwrap().free, 6);
        let Outcome::Conflict(second) =
            answer_slot(&server, &store, dir.path(), &first, Keep::Local)
                .await
                .unwrap()
        else {
            panic!()
        };
        assert_eq!(second.renames.as_ref().unwrap().next().unwrap().free, 7);
        assert!(pushes(&server).await.is_empty());
        put(dir.path(), "slot-2.state", b"new edit");
        assert!(matches!(
            answer_slot(&server, &store, dir.path(), &second, Keep::Server).await,
            Err(Error::Conflict)
        ));
        assert!(pushes(&server).await.is_empty());
        let next = MockServer::start().await;
        let mut newer = current;
        newer["id"] = json!(6);
        listed(&next, json!([channel("c1", "default", Some(newer))])).await;
        assert!(matches!(
            answer_slot(&next, &store, dir.path(), &second, Keep::Server).await,
            Err(Error::Conflict)
        ));
        assert!(pushes(&next).await.is_empty());
        assert_eq!(read(dir.path(), "slot-4.state").unwrap(), b"local");
    }

    #[tokio::test]
    async fn a_full_bank_keeps_both_answers_in_one_snapshot() {
        use crate::saves::Keep;
        let server = MockServer::start().await;
        let old = snap(
            4,
            None,
            &[
                ("slot-1", b"A"),
                ("0", b"B"),
                ("slot-2", b"C"),
                ("1", b"D"),
                ("2", b"E"),
                ("3", b"F"),
                ("4", b"G"),
            ],
        );
        listed(&server, json!([channel("c1", "default", Some(old))])).await;
        let new = snap(
            5,
            None,
            &[
                ("0", b"A"),
                ("1", b"D"),
                ("2", b"E"),
                ("3", b"F"),
                ("4", b"G"),
                ("5", b"B"),
                ("6", b"C"),
            ],
        );
        push_answers(&server, 201, new).await;
        holds(&server, 5, 1).await;
        serves(&server, b"D", 1).await;
        let dir = tempfile::tempdir().unwrap();
        let store = store();
        let local: &[(&str, &[u8])] = &[
            ("slot-1", b"A"),
            ("slot-2", b"C"),
            ("slot-3", b"E"),
            ("slot-4", b"F"),
            ("slot-5", b"G"),
        ];
        for (slot, bytes) in local {
            put(dir.path(), &format!("{slot}.state"), bytes);
        }
        held(&store, "c1", 4, None, local);
        let Outcome::Conflict(first) = sync(&server, &store, dir.path()).await.unwrap() else {
            panic!()
        };
        let Outcome::Conflict(second) =
            answer_slot(&server, &store, dir.path(), &first, Keep::Local)
                .await
                .unwrap()
        else {
            panic!()
        };
        assert!(pushes(&server).await.is_empty());
        assert_eq!(
            answer_slot(&server, &store, dir.path(), &second, Keep::Server)
                .await
                .unwrap(),
            Outcome::Downloaded
        );
        let sent = pushes(&server).await;
        assert_eq!(sent.len(), 1);
        assert!(sent[0].parts.is_empty());
        assert_eq!(
            sent[0].manifest["states"],
            json!({CORE:{"0":h(b"A"),"1":h(b"D"),"2":h(b"E"),"3":h(b"F"),"4":h(b"G"),"5":h(b"B"),"6":h(b"C")}})
        );
        assert_eq!(read(dir.path(), "slot-2.state").unwrap(), b"D");
        assert!(read(dir.path(), "slot-6.state").is_none());
    }

    #[tokio::test]
    async fn a_slot_choice_does_not_silently_upload_a_third_offline_copy() {
        let server = MockServer::start().await;
        let old = snap(4, None, &[("slot-1", b"A"), ("0", b"B")]);
        listed(&server, json!([channel("c1", "default", Some(old))])).await;
        push_answers(&server, 201, snap(5, None, &[("0", b"A"), ("1", b"B")])).await;
        serves(&server, b"B", 0).await;
        let store = store();
        let dir = tempfile::tempdir().unwrap();
        held(&store, "c1", 3, None, &[("slot-1", b"A")]);
        put(dir.path(), "slot-1.state", b"offline");
        let Outcome::Conflict(question) = sync(&server, &store, dir.path()).await.unwrap() else {
            panic!("expected a slot choice")
        };
        let result = answer_slot(
            &server,
            &store,
            dir.path(),
            &question,
            crate::saves::Keep::Local,
        )
        .await;
        assert!(
            matches!(&result, Ok(Outcome::Conflict(c)) if c.renames.is_none()),
            "{result:?}"
        );
        assert_eq!(pushes(&server).await.len(), 1);
        assert_eq!(read(dir.path(), "slot-1.state").unwrap(), b"offline");
    }

    #[tokio::test]
    async fn a_state_changed_while_the_question_was_open_needs_a_fresh_choice() {
        let server = MockServer::start().await;
        let old = snap(4, None, &[("0", b"B")]);
        listed(&server, json!([channel("c1", "default", Some(old))])).await;
        let store = store();
        let dir = tempfile::tempdir().unwrap();
        held(&store, "c1", 3, None, &[("slot-1", b"A")]);
        put(dir.path(), "slot-1.state", b"offline");
        let Outcome::Conflict(question) = sync(&server, &store, dir.path()).await.unwrap() else {
            panic!("expected a conflict")
        };
        let next = MockServer::start().await;
        let newer = snap(5, None, &[("0", b"C")]);
        listed(&next, json!([channel("c1", "default", Some(newer))])).await;
        for keep in [crate::saves::Keep::Local, crate::saves::Keep::Server] {
            assert!(matches!(
                answer_slot(&next, &store, dir.path(), &question, keep).await,
                Err(Error::Conflict)
            ));
        }
        assert!(requests_after_listing(&next).await.is_empty());
        put(dir.path(), "slot-1.state", b"second edit");
        let result = answer_slot(
            &server,
            &store,
            dir.path(),
            &question,
            crate::saves::Keep::Server,
        )
        .await;
        assert!(matches!(result, Err(Error::Conflict)));
        assert!(requests_after_listing(&server).await.is_empty());
        assert_eq!(read(dir.path(), "slot-1.state").unwrap(), b"second edit");
        assert_eq!(record(&store).unwrap().held_snapshot_id, Some(3));
    }

    #[tokio::test]
    async fn a_slot_choice_survives_a_failed_download_after_the_rename() {
        let server = MockServer::start().await;
        let old = snap(4, None, &[("slot-1", b"A"), ("0", b"B")]);
        listed(&server, json!([channel("c1", "default", Some(old))])).await;
        let new = snap(5, None, &[("0", b"A"), ("1", b"B")]);
        push_answers(&server, 201, new.clone()).await;
        let store = store();
        let dir = tempfile::tempdir().unwrap();
        held(&store, "c1", 3, None, &[("slot-1", b"A")]);
        let Outcome::Conflict(question) = sync(&server, &store, dir.path()).await.unwrap() else {
            panic!("expected a slot choice")
        };
        let result = answer_slot(
            &server,
            &store,
            dir.path(),
            &question,
            crate::saves::Keep::Local,
        )
        .await;
        assert!(matches!(result, Err(Error::Status(404))));
        let retry = MockServer::start().await;
        listed(&retry, json!([channel("c1", "default", Some(new))])).await;
        serves(&retry, b"A", 1).await;
        serves(&retry, b"B", 1).await;
        holds(&retry, 5, 1).await;
        no_push(&retry).await;
        assert_eq!(
            sync(&retry, &store, dir.path()).await.unwrap(),
            Outcome::Downloaded
        );
        assert!(pushes(&retry).await.is_empty());
        assert_eq!(read(dir.path(), "slot-1.state").unwrap(), b"A");
        assert_eq!(read(dir.path(), "slot-2.state").unwrap(), b"B");
    }

    #[tokio::test]
    async fn an_incomplete_rename_response_does_not_remove_local_states() {
        let server = MockServer::start().await;
        let current = snap(3, None, &[("slot-1", b"A")]);
        listed(&server, json!([channel("c1", "default", Some(current))])).await;
        push_answers(&server, 201, snap(4, None, &[])).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), "slot-1.state", b"A");
        let store = store();
        held(&store, "c1", 3, None, &[("slot-1", b"A")]);
        assert!(matches!(
            sync(&server, &store, dir.path()).await,
            Err(Error::Conflict)
        ));
        assert_eq!(read(dir.path(), "slot-1.state").unwrap(), b"A");
        assert_eq!(record(&store).unwrap().held_snapshot_id, Some(3));
    }

    #[tokio::test]
    async fn a_slot_outside_romps_range_survives_a_push() {
        let server = MockServer::start().await;
        let current = snap(4, Some(b"S"), &[("8", b"W"), ("auto", b"A")]);
        listed(&server, json!([channel("c1", "default", Some(current))])).await;
        push_answers(
            &server,
            201,
            snap(5, Some(b"S"), &[("8", b"W"), ("auto", b"A"), ("0", b"N")]),
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S");
        put(dir.path(), "auto.state", b"A");
        put(dir.path(), "slot-1.state", b"N");
        let store = store();
        held(&store, "c1", 4, Some(b"S"), &[("auto", b"A")]);
        assert_eq!(
            sync(&server, &store, dir.path()).await.unwrap(),
            Outcome::Uploaded
        );
        let pushes = pushes(&server).await;
        assert_eq!(
            pushes[0].manifest["states"],
            json!({CORE: {"8": h(b"W"), "auto": h(b"A"), "0": h(b"N")}})
        );
        assert_eq!(pushes[0].parts, ["state:nestopia:0"]);
        assert!(pushes[0].manifest.get("save").is_none());
    }

    #[tokio::test]
    async fn missing_content_is_sent_on_the_second_try() {
        let server = MockServer::start().await;
        let current = snap(4, Some(b"S"), &[("4", b"A")]);
        listed(&server, json!([channel("c1", "default", Some(current))])).await;
        first_push_answers(&server, 400, json!({"missing": ["state:nestopia:4"]})).await;
        push_answers(
            &server,
            201,
            snap(5, Some(b"S"), &[("4", b"A"), ("0", b"N")]),
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S");
        put(dir.path(), "slot-5.state", b"A");
        put(dir.path(), "slot-5.png", b"PA");
        put(dir.path(), "slot-1.state", b"N");
        let store = store();
        held(&store, "c1", 4, Some(b"S"), &[("slot-5", b"A")]);
        assert_eq!(
            sync(&server, &store, dir.path()).await.unwrap(),
            Outcome::Uploaded
        );
        let pushes = pushes(&server).await;
        assert_eq!(pushes.len(), 2);
        assert_eq!(pushes[0].parts, ["state:nestopia:0"]);
        assert_eq!(
            pushes[1].parts,
            [
                "state:nestopia:0",
                "state:nestopia:4",
                "state:nestopia:4:screenshot"
            ]
        );
        assert_eq!(pushes[1].manifest, pushes[0].manifest);
        assert_eq!(record(&store).unwrap().held_snapshot_id, Some(5));
    }

    #[tokio::test]
    async fn a_dropped_connection_after_a_take_does_not_look_like_a_local_change() {
        let server = MockServer::start().await;
        let current = snap(4, Some(b"S1"), &[("auto", b"A")]);
        listed(&server, json!([channel("c1", "default", Some(current))])).await;
        serves(&server, b"S1", 1).await;
        holds(&server, 4, 1).await;
        first_push_answers(&server, 503, json!({})).await;
        push_answers(
            &server,
            201,
            snap(5, Some(b"S1"), &[("auto", b"A"), ("0", b"N")]),
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S0");
        put(dir.path(), "auto.state", b"A");
        put(dir.path(), "slot-1.state", b"N");
        let store = store();
        held(&store, "c1", 3, Some(b"S0"), &[("auto", b"A")]);
        let first = sync(&server, &store, dir.path()).await;
        assert!(matches!(first, Err(Error::Status(503))), "{first:?}");
        assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), b"S1");
        let after_take = record(&store).unwrap();
        assert_eq!(after_take.held_snapshot_id, Some(4));
        assert_eq!(after_take.held_save_hash, Some(h(b"S1")));
        assert_eq!(after_take.local_save_hash, Some(h(b"S1")));
        assert_eq!(
            sync(&server, &store, dir.path()).await.unwrap(),
            Outcome::Uploaded
        );
        let pushes = pushes(&server).await;
        assert_eq!(pushes.len(), 2);
        assert_eq!(pushes[1].parts, ["state:nestopia:0"]);
        assert!(pushes[1].manifest.get("save").is_none());
        assert_eq!(pushes[1].manifest["expected_current_id"], 4);
        assert_eq!(record(&store).unwrap().held_snapshot_id, Some(5));
    }

    #[tokio::test]
    async fn a_failed_state_download_leaves_the_record_behind() {
        let server = MockServer::start().await;
        let current = snap(4, None, &[("auto", b"A1"), ("0", b"B1")]);
        listed(&server, json!([channel("c1", "default", Some(current))])).await;
        serves(&server, b"A1", 1).await;
        Mock::given(method("GET"))
            .and(path(format!("/api/dl/{}", h(b"B1"))))
            .respond_with(ResponseTemplate::new(500))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&server)
            .await;
        serves(&server, b"B1", 1).await;
        holds(&server, 4, 1).await;
        no_push(&server).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), "auto.state", b"A0");
        put(dir.path(), "slot-1.state", b"B0");
        let store = store();
        held(&store, "c1", 3, None, &[("auto", b"A0"), ("slot-1", b"B0")]);
        let first = sync(&server, &store, dir.path()).await;
        assert!(matches!(first, Err(Error::Status(500))), "{first:?}");
        assert_eq!(read(dir.path(), "auto.state").unwrap(), b"A1");
        assert_eq!(read(dir.path(), "slot-1.state").unwrap(), b"B0");
        assert_eq!(
            backups(dir.path()),
            [("auto.state".to_string(), b"A0".to_vec())]
        );
        let halfway = record(&store).unwrap();
        assert_eq!(halfway.held_snapshot_id, Some(3));
        assert_eq!(
            slots(&halfway),
            BTreeMap::from([("auto".into(), h(b"A1")), ("slot-1".into(), h(b"B0"))])
        );
        assert_eq!(
            sync(&server, &store, dir.path()).await.unwrap(),
            Outcome::Downloaded
        );
        assert_eq!(read(dir.path(), "slot-1.state").unwrap(), b"B1");
        let done = record(&store).unwrap();
        assert_eq!(done.held_snapshot_id, Some(4));
        assert_eq!(
            slots(&done),
            BTreeMap::from([("auto".into(), h(b"A1")), ("slot-1".into(), h(b"B1"))])
        );
    }

    #[tokio::test]
    async fn a_channel_deleted_on_romm_is_made_again() {
        let server = MockServer::start().await;
        old_routes(&server, json!([old_save(20, b"S")])).await;
        listed(&server, json!([])).await;
        first_push_answers(
            &server,
            400,
            json!({"missing": ["save", "state:nestopia:auto"]}),
        )
        .await;
        push_answers(&server, 201, snap(9, Some(b"S"), &[("auto", b"A")])).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S");
        put(dir.path(), "auto.state", b"A");
        let store = store();
        held(&store, "gone", 3, Some(b"S0"), &[("auto", b"A0")]);
        assert_eq!(
            sync(&server, &store, dir.path()).await.unwrap(),
            Outcome::Uploaded
        );
        assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), b"S");
        assert_eq!(read(dir.path(), "auto.state").unwrap(), b"A");
        assert!(backups(dir.path()).is_empty());
        let pushes = pushes(&server).await;
        let m = &pushes[0].manifest;
        let id = m["channel_id"].as_str().unwrap();
        assert!(is_uuid(id) && id != "gone", "{id}");
        assert!(m["expected_current_id"].is_null());
        assert!(pushes[0].parts.is_empty());
        assert_eq!(pushes[1].parts, ["save", "state:nestopia:auto"]);
        let record = record(&store).unwrap();
        assert_eq!(record.channel_id, id);
        assert!(record.adopted);
        assert_eq!(record.held_snapshot_id, Some(9));
        assert_eq!(requests_to(&server, "/api/saves").await, 1);
    }

    #[tokio::test]
    async fn another_emulators_save_sends_romp_to_its_own_channel() {
        let server = MockServer::start().await;
        let mut current = snap(4, Some(b"F"), &[]);
        current["save"]["emulator"] = json!("fceumm");
        current["save"]["core"] = json!("fceumm");
        old_routes(&server, json!([old_save(20, b"S")])).await;
        listed(&server, json!([channel("c1", "default", Some(current))])).await;
        serves(&server, b"F", 0).await;
        push_answers(&server, 201, snap(6, Some(b"S"), &[])).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S");
        let store = store();
        held(&store, "c1", 3, Some(b"S"), &[]);
        assert_eq!(
            sync(&server, &store, dir.path()).await.unwrap(),
            Outcome::Uploaded
        );
        assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), b"S");
        let pushes = pushes(&server).await;
        let m = &pushes[0].manifest;
        assert_eq!(m["label"], "default (RomP nestopia)");
        assert_ne!(m["channel_id"], "c1");
        assert!(m["expected_current_id"].is_null());
        let record = record(&store).unwrap();
        assert_eq!(record.channel_id, m["channel_id"].as_str().unwrap());
        assert_eq!(record.held_snapshot_id, Some(6));
    }

    #[tokio::test]
    async fn a_dedicated_channel_cannot_bypass_save_compatibility() {
        let server = MockServer::start().await;
        let current = argosy_gba(&[8; 512]);
        listed(
            &server,
            json!([channel("c2", "default (RomP nestopia)", Some(current))]),
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        let store = store();
        held(&store, "c2", 7, None, &[]);
        assert!(matches!(
            sync(&server, &store, dir.path()).await,
            Err(Error::Decode(_))
        ));
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
        assert_eq!(record(&store).unwrap().held_snapshot_id, Some(7));
    }

    #[tokio::test]
    async fn romp_stays_on_its_own_channel() {
        let server = MockServer::start().await;
        let first = snap(4, Some(b"F"), &[]);
        let own = snap(6, Some(b"S"), &[]);
        listed(
            &server,
            json!([
                channel("c1", "default", Some(first)),
                channel("c2", "default (RomP nestopia)", Some(own))
            ]),
        )
        .await;
        no_push(&server).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S");
        let store = store();
        held(&store, "c2", 6, Some(b"S"), &[]);
        assert_eq!(
            sync(&server, &store, dir.path()).await.unwrap(),
            Outcome::InSync
        );
        assert_eq!(record(&store).unwrap().channel_id, "c2");
    }

    #[tokio::test]
    async fn a_clock_only_difference_is_not_uploaded_again() {
        let server = MockServer::start().await;
        let current = snap(3, Some(b"S0"), &[]);
        listed(&server, json!([channel("c1", "default", Some(current))])).await;
        push_answers(&server, 200, snap(3, Some(b"S0"), &[])).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S1");
        let store = store();
        held(&store, "c1", 3, Some(b"S0"), &[]);
        assert_eq!(
            sync(&server, &store, dir.path()).await.unwrap(),
            Outcome::InSync
        );
        let record_now = record(&store).unwrap();
        assert_eq!(record_now.held_save_hash, Some(h(b"S0")));
        assert_eq!(record_now.local_save_hash, Some(h(b"S1")));
        assert_eq!(
            sync(&server, &store, dir.path()).await.unwrap(),
            Outcome::InSync
        );
        assert_eq!(pushes(&server).await.len(), 1);
        assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), b"S1");
    }

    #[tokio::test]
    async fn a_moved_channel_is_read_again_once() {
        let server = MockServer::start().await;
        let current = snap(4, Some(b"S0"), &[]);
        listed(&server, json!([channel("c1", "default", Some(current))])).await;
        first_push_answers(
            &server,
            409,
            json!({"branch": snap(7, Some(b"S1"), &[]), "current": snap(4, Some(b"S0"), &[]), "reason": "moved"}),
        )
        .await;
        push_answers(&server, 201, snap(8, Some(b"S1"), &[])).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S1");
        let store = store();
        held(&store, "c1", 4, Some(b"S0"), &[]);
        assert_eq!(
            sync(&server, &store, dir.path()).await.unwrap(),
            Outcome::Uploaded
        );
        let listings = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.url.path() == "/api/channels")
            .count();
        assert_eq!(listings, 2);
        assert_eq!(pushes(&server).await.len(), 2);
        assert_eq!(record(&store).unwrap().held_snapshot_id, Some(8));
    }

    #[tokio::test]
    async fn a_hardcore_push_carries_no_states() {
        let server = MockServer::start().await;
        let current = snap(3, Some(b"S0"), &[("auto", b"A0")]);
        listed(&server, json!([channel("c1", "default", Some(current))])).await;
        let mut answer = snap(4, Some(b"S1"), &[]);
        answer["is_hardcore"] = json!(true);
        push_answers(&server, 201, answer).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S1");
        put(dir.path(), "auto.state", b"A1");
        let store = store();
        held(&store, "c1", 3, Some(b"S0"), &[("auto", b"A0")]);
        let session = Session {
            hardcore: true,
            core_version: Some("1.2"),
        };
        assert_eq!(
            sync_with(&server, &store, dir.path(), session)
                .await
                .unwrap(),
            Outcome::Uploaded
        );
        let pushes = pushes(&server).await;
        let m = &pushes[0].manifest;
        assert_eq!(m["is_hardcore"], true);
        assert_eq!(m["core_version"], "1.2");
        assert!(m.get("states").is_none());
        assert_eq!(pushes[0].parts, ["save"]);
        assert_eq!(read(dir.path(), "auto.state").unwrap(), b"A1");
        let record = record(&store).unwrap();
        assert_eq!(record.held_snapshot_id, Some(4));
        assert_eq!(slots(&record), BTreeMap::from([("auto".into(), h(b"A0"))]));
    }

    #[tokio::test]
    async fn a_hardcore_current_replaces_the_save_only() {
        let server = MockServer::start().await;
        let mut current = snap(4, Some(b"S1"), &[]);
        current["is_hardcore"] = json!(true);
        listed(&server, json!([channel("c1", "default", Some(current))])).await;
        serves(&server, b"S1", 1).await;
        holds(&server, 4, 1).await;
        no_push(&server).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S0");
        put(dir.path(), "auto.state", b"A0");
        let store = store();
        held(&store, "c1", 3, Some(b"S0"), &[("auto", b"A0")]);
        assert_eq!(
            sync(&server, &store, dir.path()).await.unwrap(),
            Outcome::Downloaded
        );
        assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), b"S1");
        assert_eq!(read(dir.path(), "auto.state").unwrap(), b"A0");
        let record = record(&store).unwrap();
        assert_eq!(record.held_snapshot_id, Some(4));
        assert_eq!(slots(&record), BTreeMap::from([("auto".into(), h(b"A0"))]));
    }

    #[tokio::test]
    async fn a_refused_hardcore_downgrade_asks() {
        let server = MockServer::start().await;
        let mut current = snap(3, Some(b"S0"), &[]);
        current["is_hardcore"] = json!(true);
        listed(&server, json!([channel("c1", "default", Some(current))])).await;
        push_answers(&server, 409, json!({"hardcore_downgrade": true})).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S1");
        let store = store();
        held(&store, "c1", 3, Some(b"S0"), &[]);
        let before = record(&store);
        let Outcome::Conflict(conflict) = sync(&server, &store, dir.path()).await.unwrap() else {
            panic!("expected a conflict");
        };
        assert!(conflict.hardcore);
        assert_eq!(conflict.server_at.as_deref(), Some(AT));
        assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), b"S1");
        assert_eq!(record(&store), before);
    }

    async fn resolve(
        server: &MockServer,
        store: &Mutex<Store>,
        dir: &Path,
        hardcore: bool,
        keep: crate::saves::Keep,
    ) -> Result<Outcome, Error> {
        let conflict = ChannelConflict {
            snapshot_id: None,
            local: None,
            renames: None,
            hardcore,
            server_at: Some(AT.into()),
            local_at: None,
        };
        let game = game(dir);
        resolve_channel(
            &client(server),
            store,
            "dev",
            &game,
            Session::default(),
            &conflict,
            keep,
        )
        .await
    }

    /// Every request after the channel listing, as method and path.
    async fn requests_after_listing(server: &MockServer) -> Vec<String> {
        server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.url.path() != "/api/channels")
            .map(|r| format!("{} {}", r.method, r.url.path()))
            .collect()
    }

    #[tokio::test]
    async fn keeping_this_computers_pushes_onto_the_current() {
        let server = MockServer::start().await;
        let current = snap(4, Some(b"S2"), &[("8", b"W"), ("auto", b"A2")]);
        listed(&server, json!([channel("c1", "default", Some(current))])).await;
        serves(&server, b"S2", 0).await;
        serves(&server, b"A2", 0).await;
        push_answers(
            &server,
            201,
            snap(5, Some(b"S1"), &[("8", b"W"), ("auto", b"A1")]),
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S1");
        put(dir.path(), "auto.state", b"A1");
        let store = store();
        held(&store, "c1", 3, Some(b"S0"), &[("auto", b"A0")]);
        assert_eq!(
            resolve(
                &server,
                &store,
                dir.path(),
                false,
                crate::saves::Keep::Local
            )
            .await
            .unwrap(),
            Outcome::Uploaded
        );
        let pushes = pushes(&server).await;
        assert_eq!(pushes.len(), 1);
        let m = &pushes[0].manifest;
        assert_eq!(m["channel_id"], "c1");
        assert_eq!(m["expected_current_id"], 4);
        assert!(m.get("parent_snapshot_id").is_none());
        assert_eq!(m["approve_hardcore_downgrade"], false);
        assert_eq!(m["save"]["hash"], h(b"S1"));
        assert_eq!(m["states"], json!({CORE: {"8": h(b"W"), "auto": h(b"A1")}}));
        assert_eq!(pushes[0].parts, ["save", "state:nestopia:auto"]);
        assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), b"S1");
        assert_eq!(read(dir.path(), "auto.state").unwrap(), b"A1");
        assert!(backups(dir.path()).is_empty());
        let record = record(&store).unwrap();
        assert_eq!(record.held_snapshot_id, Some(5));
        assert_eq!(record.held_save_hash, Some(h(b"S1")));
        assert_eq!(record.local_save_hash, Some(h(b"S1")));
        assert_eq!(slots(&record), BTreeMap::from([("auto".into(), h(b"A1"))]));
    }

    #[tokio::test]
    async fn keeping_the_servers_first_stores_ours_as_a_branch() {
        let server = MockServer::start().await;
        let current = snap(4, Some(b"S2"), &[("auto", b"A2")]);
        listed(
            &server,
            json!([channel("c1", "default", Some(current.clone()))]),
        )
        .await;
        push_answers(
            &server,
            409,
            json!({"branch": snap(7, Some(b"S1"), &[("auto", b"A1")]), "current": current, "reason": "moved"}),
        )
        .await;
        serves(&server, b"S2", 1).await;
        serves(&server, b"A2", 1).await;
        holds(&server, 4, 1).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S1");
        put(dir.path(), "auto.state", b"A1");
        let store = store();
        held(&store, "c1", 3, Some(b"S0"), &[("auto", b"A0")]);
        assert_eq!(
            resolve(
                &server,
                &store,
                dir.path(),
                false,
                crate::saves::Keep::Server
            )
            .await
            .unwrap(),
            Outcome::Downloaded
        );
        assert_eq!(
            requests_after_listing(&server).await,
            [
                "POST /api/snapshots".to_string(),
                format!("GET /api/dl/{}", h(b"S2")),
                format!("GET /api/dl/{}", h(b"A2")),
                "GET /api/snapshots/4".to_string(),
            ]
        );
        let pushes = pushes(&server).await;
        let m = &pushes[0].manifest;
        assert_eq!(m["expected_current_id"], 3);
        assert_eq!(m["parent_snapshot_id"], 3);
        assert_eq!(m["save"]["hash"], h(b"S1"));
        assert_eq!(m["states"], json!({CORE: {"auto": h(b"A1")}}));
        assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), b"S2");
        assert_eq!(read(dir.path(), "auto.state").unwrap(), b"A2");
        assert_eq!(
            backups(dir.path()),
            [
                ("auto.state".to_string(), b"A1".to_vec()),
                (SRAM_FILE.to_string(), b"S1".to_vec())
            ]
        );
        let record = record(&store).unwrap();
        assert_eq!(record.held_snapshot_id, Some(4));
        assert_eq!(record.held_save_hash, Some(h(b"S2")));
        assert_eq!(record.local_save_hash, Some(h(b"S2")));
        assert_eq!(slots(&record), BTreeMap::from([("auto".into(), h(b"A2"))]));
    }

    #[tokio::test]
    async fn a_pruned_held_snapshot_still_gets_a_branch() {
        let server = MockServer::start().await;
        let current = snap(4, Some(b"S2"), &[]);
        listed(
            &server,
            json!([channel("c1", "default", Some(current.clone()))]),
        )
        .await;
        first_push_answers(&server, 404, json!({"detail": "parent snapshot not found"})).await;
        push_answers(
            &server,
            409,
            json!({"branch": snap(7, Some(b"S1"), &[]), "current": current, "reason": "moved"}),
        )
        .await;
        serves(&server, b"S2", 1).await;
        holds(&server, 4, 1).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S1");
        let store = store();
        held(&store, "c1", 3, Some(b"S0"), &[]);
        assert_eq!(
            resolve(
                &server,
                &store,
                dir.path(),
                false,
                crate::saves::Keep::Server
            )
            .await
            .unwrap(),
            Outcome::Downloaded
        );
        let pushes = pushes(&server).await;
        assert_eq!(pushes.len(), 2);
        assert_eq!(pushes[0].manifest["expected_current_id"], 3);
        let second = &pushes[1].manifest;
        assert!(second
            .get("expected_current_id")
            .is_some_and(Value::is_null));
        assert!(second.get("parent_snapshot_id").is_some_and(Value::is_null));
        assert_eq!(second["save"]["hash"], h(b"S1"));
        assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), b"S2");
        assert_eq!(
            backups(dir.path()),
            [(SRAM_FILE.to_string(), b"S1".to_vec())]
        );
        assert_eq!(record(&store).unwrap().held_snapshot_id, Some(4));
    }

    #[tokio::test]
    async fn a_failed_branch_push_does_not_stop_the_download() {
        let server = MockServer::start().await;
        let current = snap(4, Some(b"S2"), &[("0", b"B2")]);
        listed(&server, json!([channel("c1", "default", Some(current))])).await;
        push_answers(&server, 500, json!({})).await;
        serves(&server, b"S2", 1).await;
        serves(&server, b"B2", 1).await;
        holds(&server, 4, 1).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S1");
        put(dir.path(), "slot-1.state", b"B1");
        let store = store();
        held(&store, "c1", 3, Some(b"S0"), &[("slot-1", b"B0")]);
        assert_eq!(
            resolve(
                &server,
                &store,
                dir.path(),
                false,
                crate::saves::Keep::Server
            )
            .await
            .unwrap(),
            Outcome::Downloaded
        );
        assert_eq!(pushes(&server).await.len(), 1);
        assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), b"S2");
        assert_eq!(read(dir.path(), "slot-1.state").unwrap(), b"B2");
        assert_eq!(
            backups(dir.path()),
            [
                (SRAM_FILE.to_string(), b"S1".to_vec()),
                ("slot-1.state".to_string(), b"B1".to_vec())
            ]
        );
        let record = record(&store).unwrap();
        assert_eq!(record.held_snapshot_id, Some(4));
        assert_eq!(record.held_save_hash, Some(h(b"S2")));
        assert_eq!(
            slots(&record),
            BTreeMap::from([("slot-1".into(), h(b"B2"))])
        );
    }

    #[tokio::test]
    async fn keeping_ours_over_a_hardcore_save_approves_it() {
        let server = MockServer::start().await;
        let mut current = snap(4, Some(b"S2"), &[]);
        current["is_hardcore"] = json!(true);
        listed(&server, json!([channel("c1", "default", Some(current))])).await;
        serves(&server, b"S2", 0).await;
        push_answers(&server, 201, snap(5, Some(b"S1"), &[])).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S1");
        let store = store();
        held(&store, "c1", 3, Some(b"S0"), &[]);
        assert_eq!(
            resolve(&server, &store, dir.path(), true, crate::saves::Keep::Local)
                .await
                .unwrap(),
            Outcome::Uploaded
        );
        let pushes = pushes(&server).await;
        assert_eq!(pushes.len(), 1);
        let m = &pushes[0].manifest;
        assert_eq!(m["approve_hardcore_downgrade"], true);
        assert_eq!(m["is_hardcore"], false);
        assert_eq!(m["expected_current_id"], 4);
        assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), b"S1");
        assert_eq!(record(&store).unwrap().held_snapshot_id, Some(5));
    }

    #[tokio::test]
    async fn keeping_this_computers_still_takes_what_only_romm_changed() {
        let server = MockServer::start().await;
        let current = snap(4, Some(b"S2"), &[("1", b"B2")]);
        listed(&server, json!([channel("c1", "default", Some(current))])).await;
        serves(&server, b"S2", 0).await;
        serves(&server, b"B2", 1).await;
        holds(&server, 4, 1).await;
        push_answers(&server, 201, snap(5, Some(b"S1"), &[("1", b"B2")])).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S1");
        put(dir.path(), "slot-2.state", b"B0");
        let store = store();
        held(&store, "c1", 3, Some(b"S0"), &[("slot-2", b"B0")]);
        assert_eq!(
            resolve(
                &server,
                &store,
                dir.path(),
                false,
                crate::saves::Keep::Local
            )
            .await
            .unwrap(),
            Outcome::Uploaded
        );
        assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), b"S1");
        assert_eq!(read(dir.path(), "slot-2.state").unwrap(), b"B2");
        assert_eq!(
            backups(dir.path()),
            [("slot-2.state".to_string(), b"B0".to_vec())]
        );
        let pushes = pushes(&server).await;
        assert_eq!(pushes.len(), 1);
        let m = &pushes[0].manifest;
        assert_eq!(m["expected_current_id"], 4);
        assert_eq!(m["save"]["hash"], h(b"S1"));
        assert_eq!(m["states"], json!({CORE: {"1": h(b"B2")}}));
        assert_eq!(pushes[0].parts, ["save"]);
        let record = record(&store).unwrap();
        assert_eq!(record.held_snapshot_id, Some(5));
        assert_eq!(
            slots(&record),
            BTreeMap::from([("slot-2".into(), h(b"B2"))])
        );
    }

    #[tokio::test]
    async fn keeping_the_servers_still_sends_what_only_this_computer_changed() {
        let server = MockServer::start().await;
        let current = snap(4, Some(b"S2"), &[]);
        listed(
            &server,
            json!([channel("c1", "default", Some(current.clone()))]),
        )
        .await;
        first_push_answers(
            &server,
            409,
            json!({"branch": snap(7, Some(b"S1"), &[("2", b"C1")]), "current": current, "reason": "moved"}),
        )
        .await;
        push_answers(&server, 201, snap(5, Some(b"S2"), &[("2", b"C1")])).await;
        serves(&server, b"S2", 1).await;
        holds(&server, 4, 1).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S1");
        put(dir.path(), "slot-3.state", b"C1");
        let store = store();
        held(&store, "c1", 3, Some(b"S0"), &[]);
        assert_eq!(
            resolve(
                &server,
                &store,
                dir.path(),
                false,
                crate::saves::Keep::Server
            )
            .await
            .unwrap(),
            Outcome::Downloaded
        );
        assert_eq!(
            requests_after_listing(&server).await,
            [
                "POST /api/snapshots".to_string(),
                format!("GET /api/dl/{}", h(b"S2")),
                "GET /api/snapshots/4".to_string(),
                "POST /api/snapshots".to_string(),
            ]
        );
        assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), b"S2");
        assert_eq!(read(dir.path(), "slot-3.state").unwrap(), b"C1");
        assert_eq!(
            backups(dir.path()),
            [(SRAM_FILE.to_string(), b"S1".to_vec())]
        );
        let pushes = pushes(&server).await;
        assert_eq!(pushes.len(), 2);
        assert_eq!(pushes[0].manifest["parent_snapshot_id"], 3);
        let m = &pushes[1].manifest;
        assert_eq!(m["expected_current_id"], 4);
        assert!(m.get("parent_snapshot_id").is_none());
        assert!(m.get("save").is_none());
        assert_eq!(m["states"], json!({CORE: {"2": h(b"C1")}}));
        assert_eq!(pushes[1].parts, ["state:nestopia:2"]);
        let record = record(&store).unwrap();
        assert_eq!(record.held_snapshot_id, Some(5));
        assert_eq!(record.held_save_hash, Some(h(b"S2")));
        assert_eq!(
            slots(&record),
            BTreeMap::from([("slot-3".into(), h(b"C1"))])
        );
    }

    #[tokio::test]
    async fn keeping_the_servers_over_a_hardcore_refusal_takes_it() {
        let server = MockServer::start().await;
        let mut current = snap(4, Some(b"S0"), &[]);
        current["is_hardcore"] = json!(true);
        listed(
            &server,
            json!([channel("c1", "default", Some(current.clone()))]),
        )
        .await;
        first_push_answers(&server, 409, json!({"hardcore_downgrade": true})).await;
        push_answers(
            &server,
            409,
            json!({"branch": snap(7, Some(b"S1"), &[]), "current": current, "reason": "moved"}),
        )
        .await;
        serves(&server, b"S0", 1).await;
        holds(&server, 4, 1).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S1");
        let store = store();
        held(&store, "c1", 4, Some(b"S0"), &[]);
        let Outcome::Conflict(conflict) = sync(&server, &store, dir.path()).await.unwrap() else {
            panic!("expected a conflict");
        };
        assert!(conflict.hardcore);
        assert_eq!(
            resolve_channel(
                &client(&server),
                &store,
                "dev",
                &game(dir.path()),
                Session::default(),
                &conflict,
                crate::saves::Keep::Server,
            )
            .await
            .unwrap(),
            Outcome::Downloaded
        );
        let sent = pushes(&server).await;
        assert_eq!(sent.len(), 2);
        let m = &sent[1].manifest;
        assert!(m.get("expected_current_id").is_some_and(Value::is_null));
        assert_eq!(m["parent_snapshot_id"], 4);
        assert_eq!(m["save"]["hash"], h(b"S1"));
        assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), b"S0");
        assert_eq!(
            backups(dir.path()),
            [(SRAM_FILE.to_string(), b"S1".to_vec())]
        );
        assert_eq!(record(&store).unwrap().held_snapshot_id, Some(4));
        assert_eq!(
            sync(&server, &store, dir.path()).await.unwrap(),
            Outcome::InSync
        );
        assert_eq!(pushes(&server).await.len(), 2);
    }

    #[tokio::test]
    async fn a_state_changed_under_a_hardcore_current_is_not_pushed() {
        let server = MockServer::start().await;
        let mut current = snap(4, Some(b"S0"), &[]);
        current["is_hardcore"] = json!(true);
        listed(&server, json!([channel("c1", "default", Some(current))])).await;
        no_push(&server).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S0");
        put(dir.path(), "slot-1.state", b"B1");
        let store = store();
        held(&store, "c1", 4, Some(b"S0"), &[("slot-1", b"B0")]);
        let before = record(&store);
        assert_eq!(
            sync(&server, &store, dir.path()).await.unwrap(),
            Outcome::InSync
        );
        assert_eq!(read(dir.path(), "slot-1.state").unwrap(), b"B1");
        assert!(backups(dir.path()).is_empty());
        assert_eq!(record(&store), before);
    }

    #[tokio::test]
    async fn adoption_runs_the_old_sync_once() {
        let server = MockServer::start().await;
        old_routes(&server, json!([old_save(20, b"S")])).await;
        let current = snap(3, Some(b"S"), &[]);
        listed(&server, json!([channel("c1", "default", Some(current))])).await;
        holds(&server, 3, 1).await;
        no_push(&server).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S");
        let store = store();
        let session = Session {
            hardcore: false,
            core_version: Some("1.2"),
        };
        assert_eq!(
            sync_with(&server, &store, dir.path(), session)
                .await
                .unwrap(),
            Outcome::InSync
        );
        let first: Vec<String> = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .map(|r| r.url.path().to_string())
            .collect();
        assert_eq!(
            first[..3],
            ["/api/saves", "/api/states", "/api/channels"].map(String::from)
        );
        let record_now = record(&store).unwrap();
        assert!(record_now.adopted);
        assert_eq!(record_now.held_snapshot_id, Some(3));
        assert_eq!(
            sync_with(&server, &store, dir.path(), session)
                .await
                .unwrap(),
            Outcome::InSync
        );
        assert_eq!(requests_to(&server, "/api/saves").await, 1);
        assert_eq!(requests_to(&server, "/api/states").await, 1);
        assert_eq!(requests_to(&server, "/api/channels").await, 2);
    }

    #[tokio::test]
    async fn a_game_with_nothing_anywhere_keeps_its_channel_id() {
        let server = MockServer::start().await;
        old_routes(&server, json!([])).await;
        listed(&server, json!([])).await;
        no_push(&server).await;
        let dir = tempfile::tempdir().unwrap();
        let store = store();
        assert_eq!(
            sync(&server, &store, dir.path()).await.unwrap(),
            Outcome::InSync
        );
        let first = record(&store).unwrap();
        assert!(first.adopted);
        assert_eq!(
            sync(&server, &store, dir.path()).await.unwrap(),
            Outcome::InSync
        );
        assert_eq!(record(&store).unwrap().channel_id, first.channel_id);
        assert_eq!(requests_to(&server, "/api/saves").await, 1);
        assert_eq!(requests_to(&server, "/api/channels").await, 2);
    }

    #[tokio::test]
    async fn an_unheld_channel_id_another_emulator_now_uses_is_not_reused() {
        let server = MockServer::start().await;
        let theirs = json!({
            "id": 9, "kind": "channel", "parent_snapshot_id": null, "channel_id": "c1",
            "device": null, "is_hardcore": false, "is_pinned": false, "created_at": AT,
            "save": {"id": 50, "content_hash": h(b"T"), "shape": "SINGLE", "format": "native",
                     "emulator": "fceumm", "core": "fceumm",
                     "download_path": format!("/api/dl/{}", h(b"T"))},
            "states": {},
        });
        listed(&server, json!([channel("c1", "default", Some(theirs))])).await;
        no_push(&server).await;
        let dir = tempfile::tempdir().unwrap();
        let store = store();
        store.lock().unwrap().set_channel_record(
            5,
            "",
            CORE,
            &ChannelRecord {
                channel_id: "c1".into(),
                adopted: true,
                ..ChannelRecord::default()
            },
        );
        let target = find_channel(
            &client(&server),
            &store,
            "dev",
            &game(dir.path()),
            7,
            Session::default(),
        )
        .await
        .unwrap();
        assert_ne!(target.id, "c1");
        assert!(is_uuid(&target.id), "{}", target.id);
    }

    #[tokio::test]
    async fn an_old_conflict_waits() {
        let server = MockServer::start().await;
        old_routes(&server, json!([old_save(20, b"S0")])).await;
        old_uploads(&server, 409, 1).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S1");
        let store = store();
        store
            .lock()
            .unwrap()
            .set_in_game_save_record(5, "", &h(b"S0"), 0);
        let Outcome::OldConflict(conflict) = sync(&server, &store, dir.path()).await.unwrap()
        else {
            panic!("expected the old sync's conflict");
        };
        assert_eq!(conflict.save_id, Some(20));
        assert_eq!(conflict.server_updated_at.as_deref(), Some(AT));
        assert_eq!(requests_to(&server, "/api/channels").await, 0);
        assert_eq!(requests_to(&server, "/api/snapshots").await, 0);
        assert_eq!(record(&store), None);
        assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), b"S1");
        assert!(backups(dir.path()).is_empty());
    }

    #[tokio::test]
    async fn adoption_pushes_an_auto_state_that_differs_without_asking() {
        let server = MockServer::start().await;
        old_routes(&server, json!([old_save(20, b"S")])).await;
        let current = snap(4, Some(b"S"), &[("auto", b"A0")]);
        listed(&server, json!([channel("c1", "default", Some(current))])).await;
        serves(&server, b"A0", 0).await;
        push_answers(&server, 201, snap(5, Some(b"S"), &[("auto", b"A1")])).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S");
        put(dir.path(), "auto.state", b"A1");
        let store = store();
        assert_eq!(
            sync(&server, &store, dir.path()).await.unwrap(),
            Outcome::Uploaded
        );
        let pushes = pushes(&server).await;
        assert_eq!(pushes.len(), 1);
        let m = &pushes[0].manifest;
        assert_eq!(m["channel_id"], "c1");
        assert_eq!(m["expected_current_id"], 4);
        assert!(m.get("save").is_none());
        assert_eq!(m["states"], json!({CORE: {"auto": h(b"A1")}}));
        assert_eq!(read(dir.path(), "auto.state").unwrap(), b"A1");
        assert!(backups(dir.path()).is_empty());
        let record = record(&store).unwrap();
        assert!(record.adopted);
        assert_eq!(record.held_snapshot_id, Some(5));
        assert_eq!(slots(&record), BTreeMap::from([("auto".into(), h(b"A1"))]));
    }

    #[tokio::test]
    async fn adoption_asks_when_the_save_differs() {
        let server = MockServer::start().await;
        old_routes(&server, json!([old_save(20, b"S1")])).await;
        old_uploads(&server, 500, 0).await;
        let current = snap(4, Some(b"S2"), &[]);
        listed(&server, json!([channel("c1", "default", Some(current))])).await;
        serves(&server, b"S2", 0).await;
        no_push(&server).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S1");
        let store = store();
        for _ in 0..2 {
            let Outcome::Conflict(conflict) = sync(&server, &store, dir.path()).await.unwrap()
            else {
                panic!("expected a conflict");
            };
            assert!(!conflict.hardcore);
            assert_eq!(conflict.server_at.as_deref(), Some(AT));
            assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), b"S1");
            assert!(backups(dir.path()).is_empty());
            assert!(!record(&store).is_some_and(|r| r.adopted));
        }
    }

    #[tokio::test]
    async fn answering_the_adoptions_conflict_adopts() {
        let server = MockServer::start().await;
        old_routes(&server, json!([old_save(20, b"S1")])).await;
        old_uploads(&server, 500, 0).await;
        let current = snap(4, Some(b"S2"), &[]);
        listed(
            &server,
            json!([channel("c1", "default", Some(current.clone()))]),
        )
        .await;
        push_answers(
            &server,
            409,
            json!({"branch": snap(7, Some(b"S1"), &[]), "current": current, "reason": "moved"}),
        )
        .await;
        serves(&server, b"S2", 1).await;
        holds(&server, 4, 1).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S1");
        let store = store();
        assert!(matches!(
            sync(&server, &store, dir.path()).await.unwrap(),
            Outcome::Conflict(_)
        ));
        assert_eq!(
            resolve(
                &server,
                &store,
                dir.path(),
                false,
                crate::saves::Keep::Server
            )
            .await
            .unwrap(),
            Outcome::Downloaded
        );
        let sent = pushes(&server).await;
        assert_eq!(sent.len(), 1);
        let m = &sent[0].manifest;
        assert!(m.get("expected_current_id").is_some_and(Value::is_null));
        assert!(m.get("parent_snapshot_id").is_some_and(Value::is_null));
        assert_eq!(m["save"]["hash"], h(b"S1"));
        assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), b"S2");
        assert_eq!(
            backups(dir.path()),
            [(SRAM_FILE.to_string(), b"S1".to_vec())]
        );
        let record_now = record(&store).unwrap();
        assert!(record_now.adopted);
        assert_eq!(record_now.held_snapshot_id, Some(4));
        assert_eq!(
            sync(&server, &store, dir.path()).await.unwrap(),
            Outcome::InSync
        );
        assert_eq!(requests_to(&server, "/api/saves").await, 1);
    }

    #[tokio::test]
    async fn adoption_uploads_nothing_romm_already_has() {
        let server = MockServer::start().await;
        old_routes(&server, json!([old_save(20, b"S")])).await;
        listed(&server, json!([])).await;
        push_answers(&server, 201, snap(6, Some(b"S"), &[("0", b"N")])).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S");
        put(dir.path(), "slot-1.state", b"N");
        put(dir.path(), "slot-1.png", b"P");
        let store = store();
        assert_eq!(
            sync(&server, &store, dir.path()).await.unwrap(),
            Outcome::Uploaded
        );
        let pushes = pushes(&server).await;
        assert_eq!(pushes.len(), 1);
        assert!(pushes[0].parts.is_empty());
        let m = &pushes[0].manifest;
        assert_eq!(m["save"]["hash"], h(b"S"));
        assert_eq!(m["states"], json!({CORE: {"0": h(b"N")}}));
        let record = record(&store).unwrap();
        assert!(record.adopted);
        assert_eq!(record.held_snapshot_id, Some(6));
    }

    async fn restore_to(
        server: &MockServer,
        store: &Mutex<Store>,
        dir: &Path,
        snapshot_id: i64,
    ) -> Result<Outcome, RestoreError> {
        restore(
            &client(server),
            store,
            "dev",
            &game(dir),
            Session::default(),
            "c1",
            snapshot_id,
        )
        .await
    }

    async fn preview(server: &MockServer, snapshot: Value) {
        Mock::given(method("GET"))
            .and(path("/api/snapshots/3"))
            .and(wiremock::matchers::query_param_is_missing("hold"))
            .respond_with(ResponseTemplate::new(200).set_body_json(snapshot))
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn incompatible_history_stays_visible_but_cannot_replace_the_current_save() {
        let server = MockServer::start().await;
        let dir = tempfile::tempdir().unwrap();
        let game = gba_game(dir.path());
        let store = store();
        let before = held_gba(&store, &game, &[7; 512]);
        let mut current = argosy_gba(&[7; 512]);
        current["id"] = json!(7);
        current["parent_snapshot_id"] = json!(6);
        listed(
            &server,
            json!([channel("c1", "First run", Some(current.clone()))]),
        )
        .await;
        let mut old = argosy_gba(&[3; 512]);
        old["id"] = json!(3);
        old["save"]["emulator"] = json!("retroarch");
        preview(&server, old.clone()).await;
        no_push(&server).await;
        let mut compatible = argosy_gba(&[5; 512]);
        compatible["id"] = json!(5);
        let snapshots: Vec<Snapshot> =
            serde_json::from_value(json!([current, compatible, old])).unwrap();
        let rows = history_rows(&game, &snapshots, Some(&snapshots[0]), "c1", "dev");
        assert_eq!(rows.len(), 3);
        assert!(rows[1].restorable);
        assert!(!rows[2].restorable);

        // A stale dialog or a different core must not get past the same check.
        let result = restore(
            &client(&server),
            &store,
            "dev",
            &game,
            Session::default(),
            "c1",
            3,
        )
        .await
        .unwrap();
        assert_eq!(result, Outcome::Unreadable);
        assert_eq!(load_record(&store, &game, "c1"), before);
        assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), [7; 512]);
        assert!(backups(dir.path()).is_empty());
    }

    /// A device in sync with current 5: save S1 and auto A1 here and on RomM.
    async fn in_sync_at_five(server: &MockServer) -> (tempfile::TempDir, Mutex<Store>) {
        preview(server, snap(3, Some(b"S0"), &[])).await;
        let current = snap(5, Some(b"S1"), &[("auto", b"A1")]);
        listed(server, json!([channel("c1", "default", Some(current))])).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S1");
        put(dir.path(), "auto.state", b"A1");
        let store = store();
        held(&store, "c1", 5, Some(b"S1"), &[("auto", b"A1")]);
        (dir, store)
    }

    fn untouched(dir: &Path) {
        assert_eq!(read(dir, SRAM_FILE).unwrap(), b"S1");
        assert_eq!(read(dir, "auto.state").unwrap(), b"A1");
        assert!(backups(dir).is_empty());
    }

    #[tokio::test]
    async fn restore_pushes_the_old_snapshot_as_the_new_current() {
        let server = MockServer::start().await;
        let (dir, store) = in_sync_at_five(&server).await;
        push_answers(&server, 201, snap(6, Some(b"S0"), &[("auto", b"A0")])).await;
        serves(&server, b"S0", 1).await;
        serves(&server, b"A0", 1).await;
        holds(&server, 6, 1).await;
        assert_eq!(
            restore_to(&server, &store, dir.path(), 3).await.unwrap(),
            Outcome::Downloaded
        );
        let pushes = pushes(&server).await;
        assert_eq!(pushes.len(), 1);
        let m = &pushes[0].manifest;
        assert_eq!(m["parent_snapshot_id"], 3);
        assert_eq!(m["expected_current_id"], 5);
        assert_eq!(m["channel_id"], "c1");
        assert_eq!(m["label"], "default");
        assert_eq!(m["rom_file_id"], 7);
        assert!(m.get("save").is_none(), "{m}");
        assert!(m.get("states").is_none(), "{m}");
        assert!(pushes[0].parts.is_empty());
        assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), b"S0");
        assert_eq!(read(dir.path(), "auto.state").unwrap(), b"A0");
        assert_eq!(
            backups(dir.path()),
            [
                ("auto.state".to_string(), b"A1".to_vec()),
                (SRAM_FILE.to_string(), b"S1".to_vec()),
            ]
        );
        let record = record(&store).unwrap();
        assert_eq!(record.held_snapshot_id, Some(6));
        assert_eq!(record.held_save_hash, Some(h(b"S0")));
        assert_eq!(slots(&record), BTreeMap::from([("auto".into(), h(b"A0"))]));
    }

    #[tokio::test]
    async fn a_restore_romm_took_but_this_device_did_not_says_so() {
        let server = MockServer::start().await;
        let (dir, store) = in_sync_at_five(&server).await;
        push_answers(&server, 201, snap(6, Some(b"S0"), &[("auto", b"A1")])).await;
        Mock::given(method("GET"))
            .and(path(format!("/api/dl/{}", h(b"S0"))))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;
        let result = restore_to(&server, &store, dir.path(), 3).await;
        assert!(
            matches!(result, Err(RestoreError::NotTaken(Error::Status(500)))),
            "{result:?}"
        );
        untouched(dir.path());
        assert_eq!(record(&store).unwrap().held_snapshot_id, Some(5));
    }

    #[tokio::test]
    async fn restoring_a_mixed_bank_waits_for_a_slot_choice_before_replacing_files() {
        let server = MockServer::start().await;
        let (dir, store) = in_sync_at_five(&server).await;
        push_answers(
            &server,
            201,
            snap(6, Some(b"S0"), &[("slot-1", b"A"), ("0", b"B")]),
        )
        .await;
        let Outcome::Conflict(question) = restore_to(&server, &store, dir.path(), 3).await.unwrap()
        else {
            panic!("expected a slot choice")
        };
        assert_eq!(question.renames.unwrap().next().unwrap().number, 1);
        assert_eq!(pushes(&server).await.len(), 1);
        untouched(dir.path());
    }

    #[tokio::test]
    async fn restore_stops_at_a_conflict() {
        let server = MockServer::start().await;
        listed(
            &server,
            json!([channel("c1", "default", Some(snap(5, Some(b"S2"), &[])))]),
        )
        .await;
        no_push(&server).await;
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), SRAM_FILE, b"S1");
        let store = store();
        held(&store, "c1", 4, Some(b"S0"), &[]);
        let before = record(&store);
        let outcome = restore_to(&server, &store, dir.path(), 3).await.unwrap();
        assert!(matches!(outcome, Outcome::Conflict(_)), "{outcome:?}");
        assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), b"S1");
        assert!(backups(dir.path()).is_empty());
        assert_eq!(record(&store), before);
    }

    #[tokio::test]
    async fn restore_is_refused_while_this_device_is_out_of_sync() {
        let server = MockServer::start().await;
        let (dir, store) = in_sync_at_five(&server).await;
        // A save made here that RomM fails to take.
        put(dir.path(), SRAM_FILE, b"S2");
        push_answers(&server, 500, json!({})).await;
        let result = restore_to(&server, &store, dir.path(), 3).await;
        assert!(
            matches!(result, Err(RestoreError::Failed(Error::Status(500)))),
            "{result:?}"
        );
        let sent = pushes(&server).await;
        assert_eq!(sent.len(), 1);
        assert!(sent[0].manifest.get("parent_snapshot_id").is_none());
        assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), b"S2");
        assert!(backups(dir.path()).is_empty());
        assert_eq!(record(&store).unwrap().held_snapshot_id, Some(5));

        let refused = restore(
            &client(&server),
            &store,
            "dev",
            &game(dir.path()),
            Session {
                hardcore: true,
                core_version: None,
            },
            "c1",
            3,
        )
        .await;
        assert!(
            matches!(
                refused,
                Err(RestoreError::Refused(Refusal::HardcoreSession))
            ),
            "{refused:?}"
        );
        assert_eq!(pushes(&server).await.len(), 1);
    }

    #[tokio::test]
    async fn a_restore_the_server_refuses_replaces_nothing() {
        let answers = [
            (
                409,
                json!({"hardcore_downgrade": true}),
                "Refused(HardcoreCurrent)",
            ),
            (
                409,
                json!({"branch": snap(6, Some(b"S0"), &[]), "current": snap(7, Some(b"S9"), &[])}),
                "Refused(Moved)",
            ),
            (400, json!({"missing": ["save"]}), "Refused(Incomplete)"),
            (
                404,
                json!({"detail": "parent snapshot"}),
                "Failed(Status(404))",
            ),
        ];
        for (status, body, want) in answers {
            let server = MockServer::start().await;
            let (dir, store) = in_sync_at_five(&server).await;
            let before = record(&store);
            push_answers(&server, status, body.clone()).await;
            let result = restore_to(&server, &store, dir.path(), 3).await;
            assert_eq!(
                format!("{:?}", result.unwrap_err()),
                want,
                "{status} {body}"
            );
            assert_eq!(pushes(&server).await.len(), 1, "{status} {body}");
            untouched(dir.path());
            assert_eq!(record(&store), before, "{status} {body}");
            let downloads = server
                .received_requests()
                .await
                .unwrap()
                .iter()
                .filter(|r| r.url.path().starts_with("/api/dl/"))
                .count();
            assert_eq!(downloads, 0, "{status} {body}");
        }
    }

    #[tokio::test]
    async fn a_restore_from_another_channels_list_is_refused() {
        let server = MockServer::start().await;
        let (dir, store) = in_sync_at_five(&server).await;
        no_push(&server).await;
        let before = record(&store);
        let result = restore(
            &client(&server),
            &store,
            "dev",
            &game(dir.path()),
            Session::default(),
            "c0",
            3,
        )
        .await;
        assert!(
            matches!(result, Err(RestoreError::Refused(Refusal::OtherChannel))),
            "{result:?}"
        );
        untouched(dir.path());
        assert_eq!(record(&store), before);
    }

    #[test]
    fn a_zip_counts_only_when_it_starts_the_bytes() {
        let mut zip = Vec::new();
        {
            let mut w = zip::ZipWriter::new(std::io::Cursor::new(&mut zip));
            w.start_file("a.srm", zip::write::SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(&mut w, b"x").unwrap();
            w.finish().unwrap();
        }
        assert_eq!(romm_hash(&zip), crate::saves::content_hash(&zip));
        assert_ne!(romm_hash(&zip), h(&zip));
        let mut tail = b"emulator state".to_vec();
        tail.extend_from_slice(&zip);
        assert_eq!(romm_hash(&tail), h(&tail));
        assert_eq!(romm_hash(b"plain"), h(b"plain"));
    }

    mod cards {
        use super::*;
        use wiremock::matchers::body_string_contains;

        const PSX: &str = "swanstation";
        const UNIT: &[u8] = b"this game's saves alone";

        fn psx_game(dir: &Path) -> GameSaves {
            GameSaves {
                emulator: PSX.into(),
                save_emulator: PSX.into(),
                platform_slug: "psx".into(),
                ..game(dir)
            }
        }

        fn card(fill: u8) -> Vec<u8> {
            let mut card = vec![fill; 131_072];
            card[..2].copy_from_slice(b"MC");
            card
        }

        /// A snapshot holding `save` in `format`, as RomM lists a cut card or a whole one.
        fn card_snap(id: i64, save: &[u8], format: &str) -> Value {
            card_snap_as(PSX, id, save, format)
        }

        fn card_snap_as(emulator: &str, id: i64, save: &[u8], format: &str) -> Value {
            json!({
                "id": id, "kind": "channel", "parent_snapshot_id": null,
                "channel_id": "c1", "device": null, "is_hardcore": false, "is_pinned": false,
                "created_at": AT,
                "save": {"id": 50, "content_hash": h(save), "shape": "SINGLE",
                    "format": format, "emulator": emulator, "core": emulator,
                    "download_path": format!("/api/dl/{}", h(save))},
                "states": {},
            })
        }

        fn held_card(
            store: &Mutex<Store>,
            snapshot: i64,
            held: Option<String>,
            local: Option<String>,
        ) {
            held_as(store, PSX, snapshot, held, local);
        }

        fn held_as(
            store: &Mutex<Store>,
            emulator: &str,
            snapshot: i64,
            held: Option<String>,
            local: Option<String>,
        ) {
            let record = ChannelRecord {
                channel_id: "c1".into(),
                held_snapshot_id: Some(snapshot),
                held_save_hash: held,
                local_save_hash: local,
                states: BTreeMap::new(),
                adopted: true,
            };
            store
                .lock()
                .unwrap()
                .set_channel_record(5, "", emulator, &record);
        }

        fn card_record(store: &Mutex<Store>) -> Option<ChannelRecord> {
            store.lock().unwrap().channel_record(5, "", PSX)
        }

        async fn card_sync(
            server: &MockServer,
            store: &Mutex<Store>,
            dir: &Path,
        ) -> Result<Outcome, Error> {
            sync_channel(
                &client(server),
                store,
                "dev",
                &psx_game(dir),
                Session::default(),
            )
            .await
        }

        async fn merge_answers(server: &MockServer, reply: ResponseTemplate) {
            merge_answers_at(server, "Zelda.srm", reply).await;
        }

        async fn merge_answers_at(server: &MockServer, at: &str, reply: ResponseTemplate) {
            Mock::given(method("POST"))
                .and(path("/api/saves/50/content"))
                .and(query_param("core", PSX))
                .and(query_param("container_path", at))
                .and(query_param("device_id", "dev"))
                .and(body_string_contains("name=\"container\""))
                .respond_with(reply)
                .expect(1)
                .mount(server)
                .await;
        }

        async fn no_conversion(server: &MockServer) {
            Mock::given(method("GET"))
                .and(path("/api/saves/50/content"))
                .respond_with(ResponseTemplate::new(500))
                .expect(0)
                .mount(server)
                .await;
        }

        #[tokio::test]
        async fn a_cut_card_is_recorded_and_left_alone() {
            let server = MockServer::start().await;
            let (before, here) = (card(0), card(1));
            listed(
                &server,
                json!([channel(
                    "c1",
                    "default",
                    Some(card_snap(3, &before, "native"))
                )]),
            )
            .await;
            push_answers(&server, 201, card_snap(4, UNIT, "NEUTRAL")).await;
            let dir = tempfile::tempdir().unwrap();
            put(dir.path(), SRAM_FILE, &here);
            let store = store();
            held_card(&store, 3, Some(h(&before)), Some(h(&before)));
            assert_eq!(
                card_sync(&server, &store, dir.path()).await.unwrap(),
                Outcome::Uploaded
            );
            assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), here);
            assert!(backups(dir.path()).is_empty());
            let record = card_record(&store).unwrap();
            assert_eq!(record.held_snapshot_id, Some(4));
            assert_eq!(record.held_save_hash, Some(h(UNIT)));
            assert_eq!(record.local_save_hash, Some(h(&here)));

            // The cut card on RomM is this game's own line, and nothing changed on either side.
            let server = MockServer::start().await;
            listed(
                &server,
                json!([channel(
                    "c1",
                    "default",
                    Some(card_snap(4, UNIT, "neutral"))
                )]),
            )
            .await;
            no_push(&server).await;
            assert_eq!(
                card_sync(&server, &store, dir.path()).await.unwrap(),
                Outcome::InSync
            );
            assert_eq!(server.received_requests().await.unwrap().len(), 1);
            assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), here);
        }

        #[tokio::test]
        async fn a_neutral_save_is_merged_into_the_card_here() {
            let server = MockServer::start().await;
            let (here, merged) = (card(1), card(2));
            listed(
                &server,
                json!([channel(
                    "c1",
                    "default",
                    Some(card_snap(4, UNIT, "neutral"))
                )]),
            )
            .await;
            merge_answers(
                &server,
                ResponseTemplate::new(200)
                    .set_body_bytes(merged.clone())
                    .insert_header("X-Save-Path", "Zelda.srm"),
            )
            .await;
            serves(&server, UNIT, 0).await;
            no_conversion(&server).await;
            holds(&server, 4, 1).await;
            no_push(&server).await;
            let dir = tempfile::tempdir().unwrap();
            put(dir.path(), SRAM_FILE, &here);
            let store = store();
            held_card(&store, 3, Some(h(&card(0))), Some(h(&here)));
            assert_eq!(
                card_sync(&server, &store, dir.path()).await.unwrap(),
                Outcome::Downloaded
            );
            let sent = server.received_requests().await.unwrap();
            let merge = sent
                .iter()
                .find(|r| r.method.as_str() == "POST" && r.url.path() == "/api/saves/50/content")
                .unwrap();
            assert!(merge.body.windows(here.len()).any(|w| w == here.as_slice()));
            assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), merged);
            assert_eq!(backups(dir.path()), [(SRAM_FILE.to_string(), here)]);
            let record = card_record(&store).unwrap();
            assert_eq!(record.held_snapshot_id, Some(4));
            assert_eq!(record.held_save_hash, Some(h(UNIT)));
            assert_eq!(record.local_save_hash, Some(h(&merged)));

            let server = MockServer::start().await;
            listed(
                &server,
                json!([channel(
                    "c1",
                    "default",
                    Some(card_snap(4, UNIT, "neutral"))
                )]),
            )
            .await;
            no_push(&server).await;
            assert_eq!(
                card_sync(&server, &store, dir.path()).await.unwrap(),
                Outcome::InSync
            );
            assert_eq!(server.received_requests().await.unwrap().len(), 1);
        }

        #[tokio::test]
        async fn a_neutral_save_with_no_card_here_is_asked_for_converted() {
            let server = MockServer::start().await;
            let converted = card(3);
            listed(
                &server,
                json!([channel(
                    "c1",
                    "default",
                    Some(card_snap(4, UNIT, "neutral"))
                )]),
            )
            .await;
            Mock::given(method("GET"))
                .and(path("/api/saves/50/content"))
                .and(query_param("core", PSX))
                .and(query_param("device_id", "dev"))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_body_bytes(converted.clone())
                        .insert_header("X-Save-Path", "Zelda.srm"),
                )
                .expect(1)
                .mount(&server)
                .await;
            Mock::given(method("POST"))
                .and(path("/api/saves/50/content"))
                .respond_with(ResponseTemplate::new(500))
                .expect(0)
                .mount(&server)
                .await;
            serves(&server, UNIT, 0).await;
            holds(&server, 4, 1).await;
            no_push(&server).await;
            let dir = tempfile::tempdir().unwrap();
            let store = store();
            held_card(&store, 3, None, None);
            assert_eq!(
                card_sync(&server, &store, dir.path()).await.unwrap(),
                Outcome::Downloaded
            );
            assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), converted);
            let record = card_record(&store).unwrap();
            assert_eq!(record.held_save_hash, Some(h(UNIT)));
            assert_eq!(record.local_save_hash, Some(h(&converted)));
        }

        /// RomM's answer to a merge or a conversion, and whether it carries a single file's path.
        async fn never_written(reply: Vec<u8>, card_here: bool) {
            let server = MockServer::start().await;
            let here = card(1);
            listed(
                &server,
                json!([channel(
                    "c1",
                    "default",
                    Some(card_snap(4, UNIT, "neutral"))
                )]),
            )
            .await;
            Mock::given(path("/api/saves/50/content"))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_body_bytes(reply.clone())
                        .insert_header("X-Save-Path", "Zelda.srm"),
                )
                .expect(1)
                .mount(&server)
                .await;
            holds(&server, 4, 0).await;
            no_push(&server).await;
            let dir = tempfile::tempdir().unwrap();
            if card_here {
                put(dir.path(), SRAM_FILE, &here);
            }
            let store = store();
            let local = card_here.then(|| h(&here));
            held_card(&store, 3, Some(h(&card(0))), local);
            let before = card_record(&store);
            assert_eq!(
                card_sync(&server, &store, dir.path()).await.unwrap(),
                Outcome::Unreadable,
                "{} bytes, card here {card_here}",
                reply.len()
            );
            assert_eq!(read(dir.path(), SRAM_FILE), card_here.then_some(here));
            assert!(backups(dir.path()).is_empty());
            assert_eq!(card_record(&store), before);
        }

        #[tokio::test]
        async fn a_reply_that_is_not_a_card_is_never_written() {
            let mut zip = b"PK\x03\x04".to_vec();
            zip.resize(131_072, 0);
            let mut no_header = card(4);
            no_header[..2].copy_from_slice(b"XX");
            for card_here in [true, false] {
                never_written(UNIT.to_vec(), card_here).await;
                never_written(Vec::new(), card_here).await;
                never_written(card(4)[..131_071].to_vec(), card_here).await;
                never_written(zip.clone(), card_here).await;
                never_written(no_header.clone(), card_here).await;
            }
        }

        #[tokio::test]
        async fn a_native_save_that_is_not_a_card_is_never_written() {
            let server = MockServer::start().await;
            let here = card(1);
            let mut wrong = card(5);
            wrong[..2].copy_from_slice(b"XX");
            listed(
                &server,
                json!([channel(
                    "c1",
                    "default",
                    Some(card_snap(4, &wrong, "native"))
                )]),
            )
            .await;
            serves(&server, &wrong, 1).await;
            holds(&server, 4, 0).await;
            no_push(&server).await;
            let dir = tempfile::tempdir().unwrap();
            put(dir.path(), SRAM_FILE, &here);
            let store = store();
            held_card(&store, 3, Some(h(&card(0))), Some(h(&here)));
            let before = card_record(&store);
            assert_eq!(
                card_sync(&server, &store, dir.path()).await.unwrap(),
                Outcome::Unreadable
            );
            assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), here);
            assert!(backups(dir.path()).is_empty());
            assert_eq!(card_record(&store), before);
        }

        #[tokio::test]
        async fn a_refused_merge_leaves_everything() {
            let server = MockServer::start().await;
            let here = card(1);
            listed(
                &server,
                json!([channel(
                    "c1",
                    "default",
                    Some(card_snap(4, UNIT, "neutral"))
                )]),
            )
            .await;
            merge_answers(
                &server,
                ResponseTemplate::new(422).set_body_json(json!({"detail": "no"})),
            )
            .await;
            holds(&server, 4, 0).await;
            no_push(&server).await;
            let dir = tempfile::tempdir().unwrap();
            put(dir.path(), SRAM_FILE, &here);
            // A state made here would go up in the same sync, were the save readable.
            put(dir.path(), "auto.state", b"A");
            let store = store();
            held_card(&store, 3, Some(h(&card(0))), Some(h(&here)));
            let before = card_record(&store);
            assert_eq!(
                card_sync(&server, &store, dir.path()).await.unwrap(),
                Outcome::Unreadable
            );
            assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), here);
            assert!(backups(dir.path()).is_empty());
            assert_eq!(card_record(&store), before);
        }

        #[tokio::test]
        async fn the_merge_names_the_card_after_the_channels_file() {
            let server = MockServer::start().await;
            let (here, merged) = (card(1), card(2));
            listed(
                &server,
                json!([channel(
                    "c1",
                    "default",
                    Some(card_snap(4, UNIT, "neutral"))
                )]),
            )
            .await;
            merge_answers_at(
                &server,
                "Crash Bandicoot (USA).srm",
                ResponseTemplate::new(200).set_body_bytes(merged.clone()),
            )
            .await;
            holds(&server, 4, 1).await;
            no_push(&server).await;
            let dir = tempfile::tempdir().unwrap();
            put(dir.path(), SRAM_FILE, &here);
            let store = store();
            held_card(&store, 3, Some(h(&card(0))), Some(h(&here)));
            let game = GameSaves {
                channel_file_name: Some("Crash Bandicoot (USA).cue".into()),
                ..psx_game(dir.path())
            };
            assert_eq!(
                sync_channel(&client(&server), &store, "dev", &game, Session::default())
                    .await
                    .unwrap(),
                Outcome::Downloaded
            );
            assert_eq!(read(dir.path(), SRAM_FILE).unwrap(), merged);
        }

        /// An 8 MB PS2 card with ECC, as PCSX2 and ARMSX2 create one.
        fn ps2_card(fill: u8) -> Vec<u8> {
            let mut card = vec![fill; 8_650_752];
            card[..28].copy_from_slice(b"Sony PS2 Memory Card Format ");
            card[0x28..0x2A].copy_from_slice(&512u16.to_le_bytes());
            card[0x2A..0x2C].copy_from_slice(&2u16.to_le_bytes());
            card[0x30..0x34].copy_from_slice(&8192u32.to_le_bytes());
            card
        }

        /// A PS2 game on `core` with no card here, whose RomM answers the conversion with `reply`.
        async fn ps2_converted(
            core: &str,
            save_file: &str,
            reply: Vec<u8>,
        ) -> (Outcome, Option<Vec<u8>>) {
            let server = MockServer::start().await;
            listed(
                &server,
                json!([channel(
                    "c1",
                    "default",
                    Some(card_snap_as("pcsx2", 4, UNIT, "neutral"))
                )]),
            )
            .await;
            Mock::given(method("GET"))
                .and(path("/api/saves/50/content"))
                .and(query_param("core", "pcsx2"))
                .and(query_param("option", "pcsx2_shared_memory_cards:disabled"))
                .and(query_param("device_id", "dev"))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_body_bytes(reply.clone())
                        .insert_header("X-Save-Path", "Crash%20Bandicoot.ps2"),
                )
                .expect(1)
                .mount(&server)
                .await;
            Mock::given(method("POST"))
                .and(path("/api/saves/50/content"))
                .respond_with(ResponseTemplate::new(500))
                .expect(0)
                .mount(&server)
                .await;
            serves(&server, UNIT, 0).await;
            holds(&server, 4, u64::from(is_card("ps2", &reply))).await;
            no_push(&server).await;
            let dir = tempfile::tempdir().unwrap();
            let store = store();
            held_as(&store, "pcsx2", 3, None, None);
            let game = GameSaves {
                emulator: core.into(),
                save_emulator: "pcsx2".into(),
                save_file: save_file.into(),
                platform_slug: "ps2".into(),
                channel_file_name: Some("Crash Bandicoot.chd".into()),
                ..game(dir.path())
            };
            let outcome = sync_channel(&client(&server), &store, "dev", &game, Session::default())
                .await
                .unwrap();
            if outcome == Outcome::Unreadable {
                assert!(backups(dir.path()).is_empty());
                assert_eq!(
                    store
                        .lock()
                        .unwrap()
                        .channel_record(5, "", "pcsx2")
                        .unwrap()
                        .local_save_hash,
                    None
                );
            }
            (outcome, read(dir.path(), save_file))
        }

        #[tokio::test]
        async fn a_ps2_save_with_no_card_here_is_asked_for_as_its_own_card() {
            let converted = ps2_card(3);
            for (core, save_file) in [
                ("pcsx2", "Zelda.ps2"),
                ("armsx2", "pcsx2/memcards/Mcd001.ps2"),
            ] {
                assert_eq!(
                    ps2_converted(core, save_file, converted.clone()).await,
                    (Outcome::Downloaded, Some(converted.clone())),
                    "{core}"
                );
                let short = converted[..converted.len() - 528].to_vec();
                assert_eq!(
                    ps2_converted(core, save_file, short).await,
                    (Outcome::Unreadable, None),
                    "{core}"
                );
                assert_eq!(
                    ps2_converted(core, save_file, UNIT.to_vec()).await,
                    (Outcome::Unreadable, None),
                    "{core}"
                );
            }
        }

        #[test]
        fn the_channel_stem_is_sigils() {
            let dir = Path::new("x");
            let rows = [
                (None, "Zelda"),
                (Some("Crash (USA).cue"), "Crash (USA)"),
                (Some("Crash.v1.1.chd"), "Crash.v1.1"),
                (Some("disc/Game.m3u"), "Game"),
                (Some("disc\\Game.m3u"), "Game"),
                (Some("set.zip#Game.bin"), "Game"),
                (Some(".hidden"), ".hidden"),
                (Some("noext"), "noext"),
            ];
            for (name, want) in rows {
                let game = GameSaves {
                    channel_file_name: name.map(String::from),
                    ..psx_game(dir)
                };
                assert_eq!(channel_stem(&game), want, "{name:?}");
            }
        }

        #[tokio::test]
        async fn a_never_formatted_card_here_is_replaced_not_merged_into() {
            let server = MockServer::start().await;
            let (blank, converted) = (vec![0xFF; 8_650_752], ps2_card(3));
            listed(
                &server,
                json!([channel(
                    "c1",
                    "default",
                    Some(card_snap_as("pcsx2", 4, UNIT, "neutral"))
                )]),
            )
            .await;
            Mock::given(method("GET"))
                .and(path("/api/saves/50/content"))
                .and(query_param("option", "pcsx2_shared_memory_cards:disabled"))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_body_bytes(converted.clone())
                        .insert_header("X-Save-Path", "Zelda.ps2"),
                )
                .expect(1)
                .mount(&server)
                .await;
            Mock::given(method("POST"))
                .and(path("/api/saves/50/content"))
                .respond_with(ResponseTemplate::new(422))
                .expect(0)
                .mount(&server)
                .await;
            holds(&server, 4, 1).await;
            no_push(&server).await;
            let dir = tempfile::tempdir().unwrap();
            put(dir.path(), "Zelda.ps2", &blank);
            let store = store();
            held_as(&store, "pcsx2", 3, Some(h(b"old")), Some(h(&blank)));
            let game = GameSaves {
                emulator: "pcsx2".into(),
                save_emulator: "pcsx2".into(),
                save_file: "Zelda.ps2".into(),
                platform_slug: "ps2".into(),
                ..game(dir.path())
            };
            assert_eq!(
                sync_channel(&client(&server), &store, "dev", &game, Session::default())
                    .await
                    .unwrap(),
                Outcome::Downloaded
            );
            assert_eq!(read(dir.path(), "Zelda.ps2").unwrap(), converted);
            assert_eq!(backups(dir.path()), [("Zelda.ps2".to_string(), blank)]);
        }
    }
}
