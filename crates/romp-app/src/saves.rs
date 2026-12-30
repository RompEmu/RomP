use crate::romm::client::{Client, Error, SaveUpload};
use crate::store::InGameSaveRecord;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn md5_hex(bytes: &[u8]) -> String {
    use md5::{Digest, Md5};
    Md5::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A save's hash as RomM records it: a zip hashes by its entries' names and contents, so it
/// matches RomM's however the zip was packed.
pub fn content_hash(bytes: &[u8]) -> String {
    zip_hash(bytes).unwrap_or_else(|| md5_hex(bytes))
}

fn zip_hash(bytes: &[u8]) -> Option<String> {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(io::Cursor::new(bytes)).ok()?;
    let mut lines = Vec::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).ok()?;
        if entry.is_dir() {
            continue;
        }
        let mut contents = Vec::new();
        entry.read_to_end(&mut contents).ok()?;
        lines.push((entry.name().ok()?.to_string(), md5_hex(&contents)));
    }
    lines.sort();
    let lines: Vec<String> = lines
        .into_iter()
        .map(|(name, hash)| format!("{name}:{hash}"))
        .collect();
    Some(md5_hex(lines.join("\n").as_bytes()))
}

pub fn file_iso_mtime(path: &Path) -> Option<String> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(crate::sync::iso_utc(modified))
}

pub const BACKUPS_KEPT: usize = 10;

fn new_backup_dir(dir: &Path) -> io::Result<PathBuf> {
    let root = dir.join("backup");
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    // After a later stamp, as from the same millisecond or a clock set back, the new backup
    // would sort as the oldest and be pruned first.
    let stamp = stamped_backups(dir)
        .last()
        .map_or(now, |(newest, _)| now.max(newest + 1));
    let target = root.join(format!("{stamp:015}"));
    std::fs::create_dir_all(&target)?;
    Ok(target)
}

/// The backup folders with their stamps, oldest first.
fn stamped_backups(dir: &Path) -> Vec<(u128, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir.join("backup")) else {
        return Vec::new();
    };
    let mut stamped: Vec<(u128, PathBuf)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .filter_map(|p| {
            let name = p.file_name()?.to_str()?;
            if !name.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            Some((name.parse().ok()?, p))
        })
        .collect();
    stamped.sort_by_key(|(stamp, _)| *stamp);
    stamped
}

fn prune_backups(dir: &Path) {
    let stamped = stamped_backups(dir);
    let excess = stamped.len().saturating_sub(BACKUPS_KEPT);
    for (_, old) in &stamped[..excess] {
        let _ = std::fs::remove_dir_all(old);
    }
}

pub fn backup_bytes(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    let target = new_backup_dir(dir)?.join(name);
    std::fs::write(&target, bytes)?;
    prune_backups(dir);
    Ok(target)
}

pub fn backup(dir: &Path, file: &str) -> io::Result<Option<PathBuf>> {
    let source = dir.join(file);
    if !source.exists() {
        return Ok(None);
    }
    let name = Path::new(file).file_name().unwrap_or(file.as_ref());
    let target = new_backup_dir(dir)?.join(name);
    std::fs::copy(&source, &target)?;
    prune_backups(dir);
    Ok(Some(target))
}

fn newest(saves: Vec<crate::romm::types::RemoteSave>) -> Option<crate::romm::types::RemoteSave> {
    saves
        .into_iter()
        .max_by_key(|s| crate::sync::parse_iso(&s.updated_at).unwrap_or(i64::MIN))
}

pub const AUTO_STATE: &str = "auto.state";

/// Where DeSmuME's files go once melonDS takes over a DS game, kept but out of the way.
const DESMUME_BACKUP: &str = "backup/desmume";
/// What DeSmuME writes after a DS game's save data. The data before it is the raw save melonDS reads.
const DESMUME_FOOTER: &[u8] =
    b"|<--Snip above here to create a raw sav by excluding this DeSmuME savedata footer:";

fn without_desmume_footer(bytes: &[u8]) -> &[u8] {
    bytes
        .windows(DESMUME_FOOTER.len())
        .position(|w| w == DESMUME_FOOTER)
        .map_or(bytes, |end| &bytes[..end])
}

/// Turns a DS game's DeSmuME save into the raw save melonDS reads, unless the folder already has
/// one, and moves DeSmuME's save and states, which melonDS can't load, to the backup folder.
pub fn adopt_desmume_saves(dir: &Path) -> io::Result<()> {
    let mut saves: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "dsv"))
        .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
        .collect();
    if saves.is_empty() {
        return Ok(());
    }
    saves.sort();
    let (_, newest) = saves.last().expect("a save");
    let sram = dir.join(SRAM_FILE);
    if !sram.exists() {
        let bytes = std::fs::read(newest)?;
        replace_file(&sram, without_desmume_footer(&bytes))?;
    }
    let backup = dir.join(DESMUME_BACKUP);
    std::fs::create_dir_all(&backup)?;
    let states = STATE_SLOTS
        .iter()
        .flat_map(|stem| [format!("{stem}.state"), format!("{stem}.png")]);
    for path in saves
        .into_iter()
        .map(|(_, p)| p)
        .chain(states.map(|name| dir.join(name)))
        .filter(|p| p.exists())
    {
        if let Some(name) = path.file_name() {
            std::fs::rename(&path, backup.join(name))?;
        }
    }
    Ok(())
}

pub fn set_aside_auto_state(dir: &Path) -> io::Result<()> {
    let source = dir.join(AUTO_STATE);
    if !source.exists() {
        return Ok(());
    }
    std::fs::rename(&source, new_backup_dir(dir)?.join("auto.state.failed"))?;
    prune_backups(dir);
    Ok(())
}

pub fn replace_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!(
        "{}-{}.tmp",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

fn clean(part: &str) -> String {
    part.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect()
}

/// What a game's states are named after on RomM: the downloaded file's name without its
/// extension, as RomM's other clients use, or the title before there is one.
pub fn state_base(local_path: Option<&str>, title: &str) -> String {
    local_path
        .and_then(|p| Path::new(p).file_stem())
        .map_or_else(|| title.to_string(), |s| s.to_string_lossy().into_owned())
}

/// Whether a state on RomM has the name RomP gave states before it named them as RomM's
/// other clients do: `<slot>.<core>.<core version>.state`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OldName {
    NotOld,
    Ours(&'static str),
    /// RomP's, but another file's of the same game.
    Others,
}

pub const SRAM_FILE: &str = "game.srm";
pub const SRAM_SLOT: &str = "autosave";
/// The folder, inside a game's save folder, that each file it can start with keeps saves in.
pub const VARIANTS: &str = "files";
const ARMSX2_CARD: &str = "pcsx2/memcards/Mcd001.ps2";
const DOS_SAVE: &str = ".pure.zip";
const AZAHAR_SAVE: &str = "azahar-saves.zip";
const VITA_SAVE: &str = "vita3k-saves.zip";
const SCUMMVM_SAVE: &str = "scummvm-saves.zip";
const CEMU_SAVE: &str = "cemu-saves.zip";
// Both PS2 emulators write the same memory card format, so a card follows the game between them.
const PS2_CARD_EMULATOR: &str = "pcsx2";

#[derive(Debug, Clone)]
pub struct GameSaves {
    pub rom_id: i64,
    pub dir: PathBuf,
    pub title: String,
    pub emulator: String,
    /// The in-game save, relative to `dir`: save RAM, or a PS2 memory card.
    pub save_file: String,
    pub save_emulator: String,
    /// For a multi-file game started with a file other than the one RomP picks, that file's
    /// name: its saves and states are its own, in their own folder and RomM slot.
    pub variant: Option<String>,
    pub playthrough: Option<String>,
    pub patched: bool,
    /// The emulator whose states these are, when it isn't the platform's default: its states
    /// live in a folder of their own, as a state from one emulator can't be loaded by another.
    pub states_core: Option<String>,
    /// What its states are named after on RomM (`state_base`).
    pub state_base: String,
    /// The file RomM 5.5 keys this game's channels to, from the game's detail.
    pub channel_file_id: Option<i64>,
    /// The name of the file `channel_file_id` is, which RomM names the files it converts after.
    pub channel_file_name: Option<String>,
    pub platform_slug: String,
}

/// The name a file a game was started with gives its saves: the file name without extension,
/// safe as a folder name and short enough for a RomM slot.
pub fn variant_of(file: &str) -> String {
    let stem = Path::new(file)
        .file_stem()
        .map_or_else(|| file.into(), |s| s.to_string_lossy());
    let safe: String = stem
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:|*?\"<>".contains(c) {
                '-'
            } else {
                c
            }
        })
        .take(100)
        .collect();
    let safe = safe.trim().trim_matches('.').to_string();
    if safe.is_empty() {
        "file".into()
    } else {
        safe
    }
}

/// Makes the folder a game's in-game save goes in, as ARMSX2 won't make its memory card's: the
/// game then finds no card inserted, and has nothing to save to.
pub fn make_save_folder(game: &GameSaves) -> std::io::Result<()> {
    match game.dir.join(&game.save_file).parent() {
        Some(folder) => std::fs::create_dir_all(folder),
        None => Ok(()),
    }
}

/// The file a core keeps its in-game saves in, relative to the game's save folder, and the
/// emulator name it syncs under.
pub fn in_game_save(core_id: &str, dir: &Path, rom: Option<&Path>) -> (String, String) {
    match core_id {
        "armsx2" => (ARMSX2_CARD.into(), PS2_CARD_EMULATOR.into()),
        // PCSX2 names each game's card after the file it was started with.
        "pcsx2" => {
            let card = memory_cards(dir)
                .into_iter()
                .next()
                .or_else(|| {
                    rom?.file_stem()
                        .map(|s| format!("{}.ps2", s.to_string_lossy()))
                })
                .unwrap_or_else(|| "game.ps2".into());
            (card, PS2_CARD_EMULATOR.into())
        }
        // DOSBox Pure has no save RAM: it zips what the game changed on its C: drive and names
        // the zip after the file it was started with, as Argosy expects too.
        "dosbox_pure" => {
            let save = newest_ending(dir, DOS_SAVE)
                .into_iter()
                .next()
                .unwrap_or_else(|| {
                    let stem = rom
                        .and_then(Path::file_stem)
                        .map_or("DOSBox-pure".into(), |s| s.to_string_lossy());
                    format!("{stem}{DOS_SAVE}")
                });
            (save, core_id.into())
        }
        // Azahar keeps each game's saves as folders; RomP syncs them as one zip it packs.
        "azahar" => (AZAHAR_SAVE.into(), core_id.into()),
        "scummvm" => (SCUMMVM_SAVE.into(), core_id.into()),
        "cemu" => (CEMU_SAVE.into(), core_id.into()),
        // Vita3K too, under ux0/user/00/savedata.
        "vita3k" => (VITA_SAVE.into(), core_id.into()),
        _ => (SRAM_FILE.into(), core_id.into()),
    }
}

/// The in-game save as it is now. Folder saves are packed from their folders
/// first, so a game played since the last sync is seen.
pub(crate) fn read_save(game: &GameSaves) -> io::Result<Vec<u8>> {
    if game.save_emulator == "azahar" {
        crate::azahar_saves::pack_into(
            &game.dir.join(crate::azahar_saves::FOLDER),
            &game.sram_path(),
        )?;
    }
    if let Some(layout) = crate::title_saves::layout(&game.save_emulator) {
        layout.pack_into(&game.dir.join(layout.folder), &game.sram_path())?;
    }
    std::fs::read(game.sram_path())
}

/// PS2 memory cards at the top of a save folder, newest first.
fn memory_cards(dir: &Path) -> Vec<String> {
    newest_ending(dir, ".ps2")
}

/// Files at the top of a save folder whose names end with `ending`, newest first.
fn newest_ending(dir: &Path, ending: &str) -> Vec<String> {
    let mut cards: Vec<(std::time::SystemTime, String)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_string();
            let modified = e.metadata().ok()?.modified().ok()?;
            name.ends_with(ending).then_some((modified, name))
        })
        .collect();
    cards.sort_by(|a, b| b.cmp(a));
    cards.into_iter().map(|(_, name)| name).collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct SramConflict {
    pub save_id: Option<i64>,
    pub server_updated_at: Option<String>,
    pub local_updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SramOutcome {
    InSync,
    Uploaded,
    Downloaded { backup: Option<PathBuf> },
    Conflict(SramConflict),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    Local,
    Server,
}

impl GameSaves {
    /// The RomM slot the in-game save syncs to.
    pub fn sram_slot(&self) -> &str {
        self.variant.as_deref().unwrap_or(SRAM_SLOT)
    }

    /// What tells this game's sync records apart from other files' of the same game.
    pub fn record_variant(&self) -> &str {
        self.variant.as_deref().unwrap_or("")
    }

    /// A state slot as named on RomM, kept apart for each file. RomM names carry the emulator.
    fn state_remote_key(&self, slot: &str) -> String {
        match &self.variant {
            Some(variant) => format!("{variant}/{slot}"),
            None => slot.to_string(),
        }
    }

    pub fn old_state_slot(&self, name: &str) -> OldName {
        let Some(stem) = name.strip_suffix(".state") else {
            return OldName::NotOld;
        };
        let plain = |p: &&str| {
            !p.is_empty()
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        };
        let parts: Vec<&str> = stem.split('.').collect();
        if parts.len() != 3 || !parts.iter().all(plain) || parts[1] != clean(&self.emulator) {
            return OldName::NotOld;
        }
        STATE_SLOTS
            .iter()
            .find(|slot| clean(&self.state_remote_key(slot)) == parts[0])
            .map_or(OldName::Others, |slot| OldName::Ours(slot))
    }

    /// The states on RomM this core wrote for this slot of this file, each with when it was
    /// written: the time in its name, else when RomM last changed it.
    fn slot_states<'a>(
        &'a self,
        remote: &'a [crate::romm::types::RemoteState],
        slot: &'a str,
    ) -> impl Iterator<Item = (i64, &'a crate::romm::types::RemoteState)> + 'a {
        let playthrough = self.variant.as_deref().map(crate::state_names::safe);
        remote
            .iter()
            .filter(|s| s.emulator.as_deref() == Some(self.emulator.as_str()))
            .filter_map(move |s| {
                let written = match self.old_state_slot(&s.file_name) {
                    OldName::Ours(old) => (old == slot).then_some(None)?,
                    OldName::Others => return None,
                    OldName::NotOld => {
                        let name = crate::state_names::parse_state_name(&s.file_name)?;
                        (name.slot == slot && name.playthrough == playthrough)
                            .then_some(name.written_ms)?
                    }
                };
                // RomM names a state its web player saved with the server's local time, which
                // says nothing in UTC.
                let written = written.filter(|_| s.channel_id.is_none());
                let time = written
                    .or_else(|| crate::sync::parse_iso(&s.updated_at))
                    .unwrap_or(i64::MIN);
                Some((time, s))
            })
    }

    /// The state on RomM a slot syncs with: the newest of `slot_states`.
    fn server_state<'a>(
        &'a self,
        remote: &'a [crate::romm::types::RemoteState],
        slot: &'a str,
    ) -> Option<&'a crate::romm::types::RemoteState> {
        self.slot_states(remote, slot)
            .max_by_key(|(time, s)| (*time, s.id))
            .map(|(_, s)| s)
    }

    /// A state slot as recorded here, kept apart for each file and each emulator.
    fn state_key(&self, slot: &str) -> String {
        match &self.states_core {
            Some(core) => format!("{core}/{}", self.state_remote_key(slot)),
            None => self.state_remote_key(slot),
        }
    }

    pub fn states_dir(&self) -> PathBuf {
        match &self.states_core {
            Some(core) => self.dir.join(core),
            None => self.dir.clone(),
        }
    }

    pub(crate) fn sram_path(&self) -> PathBuf {
        self.dir.join(&self.save_file)
    }

    pub(crate) fn remote_sram_name(&self) -> String {
        // Argosy tells its DOS save apart from others by the game file's name.
        if let Some(stem) = self.save_file.strip_suffix(DOS_SAVE) {
            return format!("{stem}.zip");
        }
        let clean: String = self
            .variant
            .as_ref()
            .unwrap_or(&self.title)
            .chars()
            .map(|c| {
                if c.is_control() || "/\\:|*?\"<>+".contains(c) {
                    '-'
                } else {
                    c
                }
            })
            .collect();
        // melonDS names its DS saves .sav, and other devices look for that.
        let extension = match self.save_emulator.as_str() {
            "melondsds" => "sav",
            _ => Path::new(&self.save_file)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("srm"),
        };
        format!("{}.{extension}", clean.trim())
    }
}

/// Where a game's in-game save stands with RomM, for its card on the game's page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InGameSaveStatus {
    /// The save here is the one last synced, at this time in Unix seconds.
    Synced {
        at: i64,
    },
    NotSynced,
    /// Changed here and waiting for the server to be reachable.
    Waiting,
    /// Nothing here yet, but RomM has one, which comes down when the game starts.
    OnServer,
    /// Nothing here and none of RomP's on RomM, but another emulator's that can be used.
    FromOtherEmulator(OtherSave),
    /// Save sync is off, so the save stays on this computer.
    ThisComputerOnly,
}

/// What RomM holds for a game's in-game save.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerSaves {
    /// A save under RomP's emulator, which RomM offers when the game starts.
    pub ours: bool,
    /// The newest save under another emulator, where saves carry over between emulators.
    pub other: Option<OtherSave>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtherSave {
    pub id: i64,
    pub emulator: String,
    /// Unix seconds.
    pub at: i64,
}

pub fn in_game_save_status(
    local_md5: Option<&str>,
    record: Option<&InGameSaveRecord>,
    paired: bool,
    pending: bool,
    server: &ServerSaves,
) -> Option<InGameSaveStatus> {
    let Some(local) = local_md5 else {
        if !paired {
            return None;
        }
        return if server.ours {
            Some(InGameSaveStatus::OnServer)
        } else {
            server
                .other
                .clone()
                .map(InGameSaveStatus::FromOtherEmulator)
        };
    };
    Some(match record {
        _ if !paired => InGameSaveStatus::ThisComputerOnly,
        Some(r) if r.md5 == local => InGameSaveStatus::Synced { at: r.synced_at },
        _ if pending => InGameSaveStatus::Waiting,
        _ => InGameSaveStatus::NotSynced,
    })
}

/// Systems whose in-game saves are the same bytes whichever emulator wrote them: raw save RAM,
/// or a standard memory card.
const SAVES_CARRY_OVER: [&str; 15] = [
    "nes", "famicom", "snes", "sfam", "gb", "gbc", "sgb", "gba", "genesis", "sega32", "sms",
    "gamegear", "nds", "psx", "ps2",
];
const PS1_CARD_BYTES: usize = 131_072;
const PS2_CARD_BYTES: usize = 8_650_752;

pub fn server_saves(
    server: &[crate::romm::types::RemoteSave],
    platform_slug: &str,
    emulator: &str,
) -> ServerSaves {
    let at = |s: &crate::romm::types::RemoteSave| crate::sync::parse_iso(&s.updated_at);
    let other = SAVES_CARRY_OVER
        .contains(&platform_slug)
        .then(|| {
            server
                .iter()
                .filter(|s| !owns(emulator, s.emulator.as_deref()))
                .max_by_key(|s| at(s).unwrap_or(i64::MIN))
        })
        .flatten()
        .map(|s| OtherSave {
            id: s.id,
            emulator: s
                .emulator
                .clone()
                .unwrap_or_else(|| tr::tr!("another emulator")),
            at: at(s).unwrap_or(0) / 1000,
        });
    ServerSaves {
        ours: server.iter().any(|s| owns(emulator, s.emulator.as_deref())),
        other,
    }
}

/// Another emulator's save in the form RomP's emulator reads, or None when it can't be used.
pub fn adapt_other_save(platform_slug: &str, bytes: Vec<u8>) -> Option<Vec<u8>> {
    // Some clients upload a save zipped, which RomM older than 5.5 hands back as it is; no
    // emulator here reads its save from a zip.
    if !SAVES_CARRY_OVER.contains(&platform_slug) || bytes.is_empty() || is_zip(&bytes) {
        return None;
    }
    match platform_slug {
        "psx" => (bytes.len() == PS1_CARD_BYTES).then_some(bytes),
        "ps2" => (bytes.len() == PS2_CARD_BYTES).then_some(bytes),
        "nds" => Some(without_desmume_footer(&bytes).to_vec()),
        _ => Some(bytes),
    }
}

/// Whether a PlayStation, PS2 or GameCube save file is a memory card RomM may cut to this game's.
pub fn card_game(platform_slug: &str, save_file: &str) -> bool {
    let file = save_file.to_ascii_lowercase();
    match platform_slug {
        // Both PlayStation cores keep card 1 as the frontend's save RAM.
        "psx" => save_file == SRAM_FILE,
        // Play! keeps its cards outside the save folder, so its `game.srm` is not one.
        "ps2" => file.ends_with(".ps2"),
        // Dolphin's libretro core keeps its cards under its own User folder, which RomP does
        // not sync: its `game.srm` is not a card.
        "ngc" | "gamecube" => file.ends_with(".raw"),
        _ => false,
    }
}

/// Whether bytes are a card of that platform: size and header.
pub fn is_card(platform_slug: &str, bytes: &[u8]) -> bool {
    match platform_slug {
        // A raw card is 16 blocks of 8 KiB whose first frame starts "MC" (sigil's card_ps1.c).
        "psx" => bytes.len() == PS1_CARD_BYTES && bytes.starts_with(b"MC"),
        "ps2" => is_ps2_card(bytes),
        "ngc" | "gamecube" => is_gamecube_card(bytes),
        _ => false,
    }
}

/// The superblock's fields and the size they give, as sigil's card_ps2.c reads them, limited to
/// the 8, 16, 32 and 64 MB cards with ECC that PCSX2 and ARMSX2 create.
fn is_ps2_card(bytes: &[u8]) -> bool {
    const PAGE: usize = 512;
    const PAGE_WITH_ECC: usize = PAGE + 16;
    let sizes = [1, 2, 4, 8].map(|n| n * PS2_CARD_BYTES);
    // Both cores create a card as erased flash and format it only at the game's first save, so a
    // game quit before saving leaves one; a cut unit is never all 0xFF.
    if sizes.contains(&bytes.len()) && bytes.iter().all(|&b| b == 0xFF) {
        return true;
    }
    if !bytes.starts_with(b"Sony PS2 Memory Card Format ") || bytes.len() < PAGE {
        return false;
    }
    let le16 = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]) as usize;
    let le32 = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    let (page_len, pages_per_cluster, clusters) = (le16(0x28), le16(0x2A), le32(0x30));
    page_len == PAGE
        && (1..=16).contains(&pages_per_cluster)
        && clusters.checked_mul(pages_per_cluster * PAGE_WITH_ECC) == Some(bytes.len())
        && sizes.contains(&bytes.len())
}

const GC_BLOCK_BYTES: usize = 0x2000;

/// A raw card of 64 to 2048 blocks (Dolphin's 59 to 2043 usable) whose header names that size
/// in megabits and carries a valid checksum: YAGCD section 12, as sigil's card_gamecube.c reads it.
fn is_gamecube_card(bytes: &[u8]) -> bool {
    let blocks = bytes.len() / GC_BLOCK_BYTES;
    if !bytes.len().is_multiple_of(GC_BLOCK_BYTES)
        || ![64, 128, 256, 512, 1024, 2048].contains(&blocks)
    {
        return false;
    }
    let be16 = |at: usize| u16::from_be_bytes([bytes[at], bytes[at + 1]]);
    let (sum, inverse) = gamecube_checksum(&bytes[..0x1FC]);
    be16(0x22) as usize * 16 == blocks && be16(0x1FC) == sum && be16(0x1FE) == inverse
}

/// The SDK's `__CARDCheckSum`: big-endian words summed, and their complements, 0xFFFF kept as 0.
fn gamecube_checksum(bytes: &[u8]) -> (u16, u16) {
    let (mut sum, mut inverse) = (0u16, 0u16);
    for word in bytes.as_chunks::<2>().0 {
        let word = u16::from_be_bytes(*word);
        sum = sum.wrapping_add(word);
        inverse = inverse.wrapping_add(!word);
    }
    let kept = |v: u16| if v == 0xFFFF { 0 } else { v };
    (kept(sum), kept(inverse))
}

/// Systems whose saves RomM 5.5 converts for the core that reads them.
pub const SAVES_ROMM_CONVERTS: [&str; 6] = ["nds", "gba", "genesis", "sega32", "sms", "gamegear"];

/// An empty archive starts with its end record rather than a file, so it counts as well.
pub fn is_zip(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06")
}

/// Another emulator's save ready to install for `core`, or None when it isn't one this emulator
/// can read. Anything short of a single converted file falls back to the save as stored, which
/// is what RomP took before RomM could convert.
pub async fn other_save_bytes(
    client: &Client,
    device_id: &str,
    platform_slug: &str,
    core: &str,
    save_id: i64,
) -> Result<Option<Vec<u8>>, Error> {
    if SAVES_ROMM_CONVERTS.contains(&platform_slug)
        && client
            .heartbeat()
            .await
            .is_ok_and(|h| h.save_sync.is_some())
    {
        match client
            .download_save_for_core(save_id, device_id, core)
            .await
        {
            // Several files come zipped, and RomP installs exactly one: the `.srm` its
            // emulators read. A reply RomM names no file for is the save as stored.
            Ok((bytes, Some(save_path)))
                if !bytes.is_empty()
                    && !is_zip(&bytes)
                    && save_path.to_ascii_lowercase().ends_with(".srm") =>
            {
                return Ok(Some(bytes));
            }
            Ok(_) | Err(Error::Conflict | Error::Status(400 | 422 | 500 | 503)) => {}
            Err(e) => return Err(e),
        }
    }
    let bytes = client.download_save(save_id, device_id, None).await?;
    Ok(adapt_other_save(platform_slug, bytes))
}

/// Remembers the save when a sync left it matching RomM's.
pub fn remember_outcome(
    store: &std::sync::Mutex<crate::store::Store>,
    game: &GameSaves,
    outcome: &SramOutcome,
) {
    if !matches!(outcome, SramOutcome::Conflict(_)) {
        remember_synced(store, game);
    }
}

/// The server's saves RomP would sync: RomM offers a device only those under its emulator.
pub fn for_emulator(
    server: Vec<crate::romm::types::RemoteSave>,
    emulator: &str,
) -> Vec<crate::romm::types::RemoteSave> {
    server
        .into_iter()
        .filter(|s| owns(emulator, s.emulator.as_deref()))
        .collect()
}

const PSX_CARD_EMULATORS: [&str; 2] = ["mednafen_psx_hw", "swanstation"];

/// Both PlayStation cores read and write the same memory card, so each treats the other's saves as its own.
fn shares_card(a: &str, b: &str) -> bool {
    a == b || (PSX_CARD_EMULATORS.contains(&a) && PSX_CARD_EMULATORS.contains(&b))
}

pub(crate) fn owns(emulator: &str, tag: Option<&str>) -> bool {
    tag.is_some_and(|t| shares_card(emulator, t))
}

/// With no record of the last sync, a save here matching the server's newest counts as synced.
pub fn matching_server_save(
    local_md5: &str,
    server: &[crate::romm::types::RemoteSave],
) -> Option<InGameSaveRecord> {
    let at = |s: &crate::romm::types::RemoteSave| crate::sync::parse_iso(&s.updated_at);
    let newest = server.iter().max_by_key(|s| at(s).unwrap_or(i64::MIN))?;
    (newest.content_hash.as_deref() == Some(local_md5)).then(|| InGameSaveRecord {
        md5: local_md5.to_string(),
        synced_at: at(newest).unwrap_or(0) / 1000,
    })
}

pub fn local_md5(game: &GameSaves) -> Option<String> {
    read_save(game)
        .inspect_err(|e| {
            if e.kind() != io::ErrorKind::NotFound {
                tracing::warn!("reading {}'s save: {e}", game.title);
            }
        })
        .ok()
        .map(|b| content_hash(&b))
}

/// Remembers the in-game save as it is now as the one that matches RomM's.
pub fn remember_synced(store: &std::sync::Mutex<crate::store::Store>, game: &GameSaves) {
    let Some(md5) = local_md5(game) else { return };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    store
        .lock()
        .unwrap()
        .set_in_game_save_record(game.rom_id, game.record_variant(), &md5, now);
}

async fn upload_sram(
    client: &Client,
    device_id: &str,
    game: &GameSaves,
    bytes: Vec<u8>,
    session_id: Option<i64>,
    overwrite: bool,
) -> Result<(), Error> {
    let name = game.remote_sram_name();
    client
        .upload_save(SaveUpload {
            rom_id: game.rom_id,
            slot: game.sram_slot(),
            emulator: &game.save_emulator,
            device_id,
            session_id,
            overwrite,
            file_name: &name,
            bytes,
        })
        .await
        .map(|_| ())
}

/// Downloads a save, puts it in place, then tells RomM this device holds it. Only RomM 5.4
/// takes the confirmation, and missing it changes nothing here, so a failure is only logged.
async fn download_into(
    client: &Client,
    device_id: &str,
    game: &GameSaves,
    save_id: i64,
) -> Result<SramOutcome, Error> {
    let bytes = client.download_save(save_id, device_id, None).await?;
    let outcome = install_download(game, &bytes)?;
    if !matches!(outcome, SramOutcome::Downloaded { .. }) {
        return Ok(outcome);
    }
    if let Err(e) = client
        .confirm_save_download(save_id, device_id, &content_hash(&bytes))
        .await
    {
        tracing::debug!("RomM didn't take the download confirmation: {e}");
    }
    Ok(outcome)
}

/// A PlayStation card of another size reads as a blank one, so the card here is kept instead.
pub fn install_download(game: &GameSaves, bytes: &[u8]) -> Result<SramOutcome, Error> {
    if PSX_CARD_EMULATORS.contains(&game.save_emulator.as_str()) && bytes.len() != PS1_CARD_BYTES {
        tracing::warn!(
            "{}'s memory card on RomM is {} bytes, not a PlayStation card's {PS1_CARD_BYTES}",
            game.title,
            bytes.len()
        );
        return Ok(SramOutcome::InSync);
    }
    let io_err = |e: io::Error| Error::Decode(format!("could not write the save: {e}"));
    let azahar =
        (game.save_emulator == "azahar").then(|| game.dir.join(crate::azahar_saves::FOLDER));
    if azahar.is_some() {
        crate::azahar_saves::read_zip(bytes)
            .map_err(|e| Error::Decode(format!("the 3DS save from RomM can't be used: {e}")))?;
        let _ = read_save(game);
    }
    let titles = crate::title_saves::layout(&game.save_emulator);
    if let Some(layout) = titles {
        layout.read_zip(bytes).map_err(|e| {
            Error::Decode(format!(
                "the {} save from RomM can't be used: {e}",
                game.save_emulator
            ))
        })?;
        let _ = read_save(game);
    }
    let backup = backup(&game.dir, &game.save_file).map_err(io_err)?;
    replace_file(&game.sram_path(), bytes).map_err(io_err)?;
    if let Some(azahar) = azahar {
        crate::azahar_saves::unpack(&azahar, bytes).map_err(io_err)?;
    }
    if let Some(layout) = titles {
        layout
            .unpack(&game.dir.join(layout.folder), bytes)
            .map_err(io_err)?;
    }
    Ok(SramOutcome::Downloaded { backup })
}

/// What a sync does with a game's in-game save.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SramAction {
    InSync,
    Upload,
    Download,
    /// Both differ and nothing tells which is newer, so whoever plays chooses.
    Ask,
}

/// Decides from the save here, RomP's newest on RomM and the one last synced, all as content
/// hashes. RomM's save is `Some(None)` when RomM didn't say its hash.
pub fn sram_action(
    here: Option<&str>,
    romm: Option<Option<&str>>,
    last_synced: Option<&str>,
) -> SramAction {
    match (here, romm) {
        (None, None) => SramAction::InSync,
        (Some(_), None) => SramAction::Upload,
        (None, Some(_)) => SramAction::Download,
        (Some(here), Some(romm)) if romm == Some(here) => SramAction::InSync,
        (Some(here), Some(_)) if last_synced == Some(here) => SramAction::Download,
        (Some(_), Some(romm)) if last_synced.is_some() && romm == last_synced => SramAction::Upload,
        _ => SramAction::Ask,
    }
}

/// Syncs a game's in-game save with RomP's newest on RomM, given the one last synced.
pub async fn sync_sram(
    client: &Client,
    device_id: &str,
    game: &GameSaves,
    last_synced: Option<&InGameSaveRecord>,
) -> Result<SramOutcome, Error> {
    let local = read_save(game).ok();
    let local_md5 = local.as_deref().map(content_hash);
    let listed = client
        .list_saves(game.rom_id, game.sram_slot(), device_id)
        .await?;
    let server = newest(for_emulator(listed, &game.save_emulator));
    let action = sram_action(
        local_md5.as_deref(),
        server.as_ref().map(|s| s.content_hash.as_deref()),
        last_synced.map(|r| r.md5.as_str()),
    );
    tracing::info!(
        rom_id = game.rom_id,
        server = server.as_ref().map(|s| s.id),
        ?action,
        "in-game save sync"
    );
    let conflict = |server: Option<crate::romm::types::RemoteSave>| {
        SramOutcome::Conflict(SramConflict {
            save_id: server.as_ref().map(|s| s.id),
            server_updated_at: server.map(|s| s.updated_at),
            local_updated_at: file_iso_mtime(&game.sram_path()),
        })
    };
    match (action, local, server) {
        (SramAction::Upload, Some(bytes), server) => {
            match upload_sram(client, device_id, game, bytes, None, false).await {
                Ok(()) => Ok(SramOutcome::Uploaded),
                Err(Error::Conflict) => Ok(conflict(server)),
                Err(e) => Err(e),
            }
        }
        (SramAction::Download, _, Some(server)) => {
            download_into(client, device_id, game, server.id).await
        }
        (SramAction::Ask, _, server) => Ok(conflict(server)),
        _ => Ok(SramOutcome::InSync),
    }
}

pub async fn resolve_sram(
    client: &Client,
    device_id: &str,
    game: &GameSaves,
    conflict: &SramConflict,
    keep: Keep,
) -> Result<SramOutcome, Error> {
    match keep {
        Keep::Local => {
            let bytes = read_save(game)
                .map_err(|e| Error::Decode(format!("could not read the save: {e}")))?;
            upload_sram(client, device_id, game, bytes, None, true).await?;
            Ok(SramOutcome::Uploaded)
        }
        Keep::Server => {
            let save_id = match conflict.save_id {
                Some(id) => id,
                None => newest(for_emulator(
                    client
                        .list_saves(game.rom_id, game.sram_slot(), device_id)
                        .await?,
                    &game.save_emulator,
                ))
                .map(|s| s.id)
                .ok_or_else(|| Error::Decode("no server save to use".into()))?,
            };
            download_into(client, device_id, game, save_id).await
        }
    }
}

pub fn games_with_saves(server_saves: &Path) -> Vec<i64> {
    let has_states = |dir: &Path| {
        STATE_SLOTS
            .iter()
            .any(|slot| dir.join(format!("{slot}.state")).exists())
    };
    let has_save = |dir: &Path| {
        dir.join(SRAM_FILE).exists()
            || dir.join(ARMSX2_CARD).exists()
            || !memory_cards(dir).is_empty()
            || !newest_ending(dir, DOS_SAVE).is_empty()
            || dir.join(AZAHAR_SAVE).exists()
            || crate::azahar_saves::pack(&dir.join(crate::azahar_saves::FOLDER))
                .is_ok_and(|zip| zip.is_some())
            || dir.join(VITA_SAVE).exists()
            || dir.join(CEMU_SAVE).exists()
            || dir.join(SCUMMVM_SAVE).exists()
            || [
                crate::title_saves::VITA,
                crate::title_saves::CEMU,
                crate::title_saves::SCUMMVM,
            ]
            .into_iter()
            .any(|layout| {
                layout
                    .pack(&dir.join(layout.folder))
                    .is_ok_and(|zip| zip.is_some())
            })
            || has_states(dir)
            || crate::cores::all_cores().any(|core| has_states(&dir.join(core.id)))
    };
    std::fs::read_dir(server_saves)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let id = entry.file_name().to_str()?.parse::<i64>().ok()?;
            if let Err(e) = adopt_desmume_saves(&entry.path()) {
                tracing::warn!("moving game {id}'s DeSmuME save to melonDS: {e}");
            }
            has_save(&entry.path()).then_some(id)
        })
        .collect()
}

/// Stands in for a state's checksum once it's deleted here, until RomM's copy is deleted too.
pub const DELETED: &str = "deleted";

/// Deletes a save state and its picture, keeping a backup, and marks it for deleting on RomM.
pub fn delete_state(
    store: &std::sync::Mutex<crate::store::Store>,
    game: &GameSaves,
    slot: &str,
) -> io::Result<()> {
    let dir = &game.states_dir();
    let rom_id = game.rom_id;
    let file = format!("{slot}.state");
    backup(dir, &file)?;
    for path in [dir.join(&file), dir.join(format!("{slot}.png"))] {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    let slot = &game.state_key(slot);
    let mut store = store.lock().unwrap();
    match store.state_record(rom_id, slot) {
        Some(record) if record.remote_id.is_some() => store.set_state_record(
            rom_id,
            slot,
            &crate::store::StateRecord {
                local_md5: DELETED.into(),
                ..record
            },
        ),
        _ => store.delete_state_record(rom_id, slot),
    }
    Ok(())
}

pub const STATE_SLOTS: [&str; 6] = ["auto", "slot-1", "slot-2", "slot-3", "slot-4", "slot-5"];

#[derive(Debug, Default, PartialEq, Eq)]
pub struct StateReport {
    pub uploaded: usize,
    pub downloaded: usize,
}

pub(crate) fn written_ms(path: &Path) -> i64 {
    file_iso_mtime(path)
        .and_then(|t| crate::sync::parse_iso(&t))
        .unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        })
}

/// RomM answers 404 for a device it no longer knows, which shouldn't keep a state from going up.
async fn upload_state_from(
    client: &Client,
    game: &GameSaves,
    name: &str,
    bytes: Vec<u8>,
    picture: Option<(String, Vec<u8>)>,
    device_id: Option<&str>,
) -> Result<crate::romm::types::RemoteState, Error> {
    let (rom_id, emulator) = (game.rom_id, &game.emulator);
    match client
        .upload_state(
            rom_id,
            emulator,
            name,
            bytes.clone(),
            picture.clone(),
            device_id,
        )
        .await
    {
        Err(Error::Status(404)) if device_id.is_some() => {
            client
                .upload_state(rom_id, emulator, name, bytes, picture, None)
                .await
        }
        result => result,
    }
}

/// A device RomM has forgotten shouldn't keep a state on RomM from being saved over either.
async fn update_state_from(
    client: &Client,
    id: i64,
    name: &str,
    bytes: Vec<u8>,
    picture: Option<(String, Vec<u8>)>,
    device_id: Option<&str>,
) -> Result<crate::romm::types::RemoteState, Error> {
    match client
        .update_state(id, name, bytes.clone(), picture.clone(), device_id)
        .await
    {
        Err(Error::Status(404)) if device_id.is_some() => {
            client.update_state(id, name, bytes, picture, None).await
        }
        result => result,
    }
}

/// Each time RomM 5.5 refuses to update a state its web player holds, a new one goes up beside
/// it, and once a newer one wins the slot nothing else would ever remove it. Only RomM 5.5 says
/// which device put a state there, so older servers are never touched.
async fn remove_superseded(
    client: &Client,
    game: &GameSaves,
    remote: &[crate::romm::types::RemoteState],
    slot: &str,
    kept: Option<i64>,
    device_id: Option<&str>,
) {
    let Some(device) = device_id else {
        return;
    };
    let Some(winner) = game
        .slot_states(remote, slot)
        .map(|(time, s)| (time, s.id))
        .max()
    else {
        return;
    };
    let ids: Vec<i64> = game
        .slot_states(remote, slot)
        .filter(|(time, s)| {
            s.origin_device_id.as_deref() == Some(device)
                && s.channel_id.is_none()
                && Some(s.id) != kept
                && (*time, s.id) < winner
        })
        .map(|(_, s)| s.id)
        .collect();
    if ids.is_empty() {
        return;
    }
    // A sync that brought the slot up to date must not fail over a state no one needs.
    if let Err(e) = client.delete_states(&ids).await {
        tracing::warn!("removing this device's superseded save states from RomM: {e}");
    }
}

pub async fn sync_states(
    client: &Client,
    store: &std::sync::Mutex<crate::store::Store>,
    game: &GameSaves,
    device_id: Option<&str>,
) -> Result<StateReport, Error> {
    let remote = client.states(game.rom_id).await?;
    let io_err = |e: io::Error| Error::Decode(format!("could not write a save state: {e}"));
    let mut report = StateReport::default();
    let dir = game.states_dir();
    for slot in STATE_SLOTS {
        let file = format!("{slot}.state");
        let path = dir.join(&file);
        let server = game.server_state(&remote, slot);
        let local = std::fs::read(&path).ok();
        let key = game.state_key(slot);
        let record = store.lock().unwrap().state_record(game.rom_id, &key);
        if let Some(deleted) = record
            .as_ref()
            .filter(|r| r.local_md5 == DELETED && local.is_none())
        {
            let forget = match server {
                Some(srv)
                    if deleted.remote_id == Some(srv.id)
                        && deleted.remote_updated_at.as_deref()
                            == Some(srv.updated_at.as_str()) =>
                {
                    match client.delete_states(&[srv.id]).await {
                        // RomM 5.5 keeps a state its web player holds until a new snapshot
                        // drops it; the record keeps it deleted here until then.
                        Err(Error::Conflict) => continue,
                        result => {
                            result?;
                            true
                        }
                    }
                }
                // Saved on another device since, so it comes down below rather than being lost.
                Some(_) => false,
                None => true,
            };
            if forget {
                store.lock().unwrap().delete_state_record(game.rom_id, &key);
                continue;
            }
        }
        let local_md5 = local.as_deref().map(md5_hex);
        let local_hash = local.as_deref().map(content_hash);
        if let Some(srv) =
            server.filter(|s| s.content_hash.is_some() && s.content_hash == local_hash)
        {
            let same = crate::store::StateRecord {
                local_md5: local_md5.clone().unwrap_or_default(),
                remote_id: Some(srv.id),
                remote_updated_at: Some(srv.updated_at.clone()),
            };
            if record.as_ref() != Some(&same) {
                store
                    .lock()
                    .unwrap()
                    .set_state_record(game.rom_id, &key, &same);
            }
            continue;
        }
        let local_changed =
            local_md5.is_some() && record.as_ref().map(|r| &r.local_md5) != local_md5.as_ref();
        let remote_changed = server.is_some_and(|srv| {
            record.as_ref().and_then(|r| r.remote_id) != Some(srv.id)
                || record.as_ref().and_then(|r| r.remote_updated_at.as_deref())
                    != Some(srv.updated_at.as_str())
        });
        let upload = match (local_changed, remote_changed) {
            (true, false) => true,
            (false, true) => false,
            (true, true) => {
                let local_time = file_iso_mtime(&path).and_then(|t| crate::sync::parse_iso(&t));
                let server_time = server.and_then(|s| crate::sync::parse_iso(&s.updated_at));
                local_time.unwrap_or(i64::MIN) > server_time.unwrap_or(i64::MIN)
            }
            (false, false) => continue,
        };
        let recorded = if upload {
            if let Some(srv) = server.filter(|_| remote_changed) {
                let bytes = client.download_state(srv.id).await?;
                backup_bytes(&dir, &format!("server-{file}"), &bytes).map_err(io_err)?;
            }
            let bytes = local.expect("local state to upload");
            let md5 = md5_hex(&bytes);
            let picture_name = format!("{slot}.png");
            let picture = std::fs::read(dir.join(&picture_name))
                .ok()
                .map(|png| (picture_name, png));
            let written = written_ms(&path);
            let name_at = |ms| {
                crate::state_names::state_name(&game.state_base, game.variant.as_deref(), slot, ms)
            };
            let name = name_at(written);
            let linked = record
                .as_ref()
                .and_then(|r| r.remote_id)
                .and_then(|id| game.slot_states(&remote, slot).find(|(_, s)| s.id == id))
                .map(|(_, s)| s);
            let upload = || {
                upload_state_from(
                    client,
                    game,
                    &name,
                    bytes.clone(),
                    picture.clone(),
                    device_id,
                )
            };
            let saved = match linked {
                Some(old) => {
                    match update_state_from(
                        client,
                        old.id,
                        &name,
                        bytes.clone(),
                        picture.clone(),
                        device_id,
                    )
                    .await
                    {
                        // RomM 5.5 lets only a new snapshot change a state its web player
                        // holds, so this one goes up beside it. RomM ranks the held one by its
                        // own clock, which may be ahead of this one's.
                        Err(Error::Conflict) => {
                            let after_held = crate::sync::parse_iso(&old.updated_at)
                                .map_or(written, |held| written.max(held + 1));
                            upload_state_from(
                                client,
                                game,
                                &name_at(after_held),
                                bytes.clone(),
                                picture.clone(),
                                device_id,
                            )
                            .await?
                        }
                        updated => {
                            updated?;
                            match client.rename_state(old.id, &name).await {
                                Ok(renamed) => renamed,
                                // Before RomM 5.4: the time in the old name would no longer say
                                // when it was written, so it is replaced.
                                Err(e) => {
                                    tracing::info!(
                                        "renaming a save state on RomM: {e}; replacing it"
                                    );
                                    let new = upload().await?;
                                    client.delete_states(&[old.id]).await?;
                                    new
                                }
                            }
                        }
                    }
                }
                None => upload().await?,
            };
            report.uploaded += 1;
            crate::store::StateRecord {
                local_md5: md5,
                remote_id: Some(saved.id),
                remote_updated_at: Some(saved.updated_at),
            }
        } else {
            let srv = server.expect("remote state to download");
            let bytes = client.download_state(srv.id).await?;
            backup(&dir, &file).map_err(io_err)?;
            replace_file(&path, &bytes).map_err(io_err)?;
            let picture_path = dir.join(format!("{slot}.png"));
            let picture = match &srv.screenshot {
                Some(shot) => client.download_screenshot(shot.id).await.ok(),
                None => None,
            };
            match picture {
                Some(png) => replace_file(&picture_path, &png).map_err(io_err)?,
                None => {
                    let _ = std::fs::remove_file(&picture_path);
                }
            }
            report.downloaded += 1;
            crate::store::StateRecord {
                local_md5: md5_hex(&bytes),
                remote_id: Some(srv.id),
                remote_updated_at: Some(srv.updated_at.clone()),
            }
        };
        store
            .lock()
            .unwrap()
            .set_state_record(game.rom_id, &key, &recorded);
        // Only a state this device has just put up is known to be newer than its own older
        // ones: a state that won by ranking may have won on another device's clock.
        if upload {
            remove_superseded(client, game, &remote, slot, recorded.remote_id, device_id).await;
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state_game(dir: &Path, variant: Option<&str>, states_core: Option<&str>) -> GameSaves {
        GameSaves {
            rom_id: 5,
            dir: dir.to_path_buf(),
            title: "Crash".into(),
            emulator: states_core.unwrap_or("mednafen_psx_hw").into(),
            save_file: "memcard.mcd".into(),
            save_emulator: "mednafen_psx_hw".into(),
            patched: false,
            playthrough: None,
            variant: variant.map(Into::into),
            states_core: states_core.map(Into::into),
            state_base: "Zelda".into(),
            channel_file_id: None,
            platform_slug: String::new(),
            channel_file_name: None,
        }
    }

    #[test]
    fn a_playstation_card_of_the_wrong_size_isnt_installed() {
        let dir = tempfile::tempdir().unwrap();
        let mut game = state_game(dir.path(), None, Some("swanstation"));
        game.save_emulator = "swanstation".into();
        let card = dir.path().join(&game.save_file);
        std::fs::write(&card, b"mine").unwrap();
        let outcome = install_download(&game, &[1; 1000]).unwrap();
        assert_eq!(outcome, SramOutcome::InSync);
        assert_eq!(std::fs::read(&card).unwrap(), b"mine");
        let outcome = install_download(&game, &vec![2; PS1_CARD_BYTES]).unwrap();
        assert!(matches!(outcome, SramOutcome::Downloaded { .. }));
        assert_eq!(std::fs::read(&card).unwrap(), vec![2; PS1_CARD_BYTES]);
    }

    #[test]
    fn card_game_table() {
        let rows = [
            ("psx", SRAM_FILE, true),
            ("psx", "game.sav", false),
            ("ps2", "Crash.ps2", true),
            ("ps2", ARMSX2_CARD, true),
            ("ps2", SRAM_FILE, false),
            ("ngc", SRAM_FILE, false),
            ("ngc", "User/GC/MemoryCardA.USA.raw", true),
            ("gamecube", "User/GC/MemoryCardA.EUR.raw", true),
            ("wii", SRAM_FILE, false),
            ("snes", SRAM_FILE, false),
            ("snes", "Crash.ps2", false),
        ];
        for (slug, file, want) in rows {
            assert_eq!(card_game(slug, file), want, "{slug} {file}");
        }
    }

    fn ps1_card() -> Vec<u8> {
        let mut card = vec![0; 131_072];
        card[..2].copy_from_slice(b"MC");
        card
    }

    /// A PS2 card of `clusters` two-page clusters, pages with their 16 bytes of ECC.
    fn ps2_card(clusters: u32) -> Vec<u8> {
        let mut card = vec![0xFF; clusters as usize * 2 * 528];
        card[..28].copy_from_slice(b"Sony PS2 Memory Card Format ");
        card[28..35].copy_from_slice(b"1.2.0.0");
        card[0x28..0x2A].copy_from_slice(&512u16.to_le_bytes());
        card[0x2A..0x2C].copy_from_slice(&2u16.to_le_bytes());
        card[0x2C..0x2E].copy_from_slice(&16u16.to_le_bytes());
        card[0x30..0x34].copy_from_slice(&clusters.to_le_bytes());
        card
    }

    fn gamecube_card(blocks: usize) -> Vec<u8> {
        let mut card = vec![0; blocks * 0x2000];
        card[0x22..0x24].copy_from_slice(&((blocks / 16) as u16).to_be_bytes());
        seal_gamecube_header(&mut card);
        card
    }

    fn seal_gamecube_header(card: &mut [u8]) {
        let (sum, inverse) = gamecube_checksum(&card[..0x1FC]);
        card[0x1FC..0x1FE].copy_from_slice(&sum.to_be_bytes());
        card[0x1FE..0x200].copy_from_slice(&inverse.to_be_bytes());
    }

    #[test]
    fn is_card_table() {
        let zip = {
            let mut z = b"PK\x03\x04".to_vec();
            z.resize(131_072, 0);
            z
        };
        let ps1 = ps1_card();
        let ps1_no_header = vec![0; 131_072];
        let ps1_short = ps1_card()[..131_071].to_vec();
        let ps1_long = [ps1_card(), vec![0]].concat();
        let ps2_8 = ps2_card(8192);
        let ps2_16 = ps2_card(16_384);
        let ps2_32 = ps2_card(32_768);
        let ps2_64 = ps2_card(65_536);
        let ps2_short = ps2_8[..ps2_8.len() - 528].to_vec();
        let ps2_no_ecc = ps2_8[..8_388_608].to_vec();
        let ps2_wrong_header = {
            let mut c = ps2_8.clone();
            c[0] = b's';
            c
        };
        let ps2_odd_size = ps2_card(4096);
        let ps2_says_16 = {
            let mut c = ps2_8.clone();
            c[0x30..0x34].copy_from_slice(&16_384u32.to_le_bytes());
            c
        };
        let ps2_blank = vec![0xFF; 8_650_752];
        let ps2_blank_16 = vec![0xFF; 17_301_504];
        let ps2_blank_wrong_size = vec![0xFF; 8_388_608];
        let ps2_zeros = vec![0; 8_650_752];
        let ps2_blank_but_one = {
            let mut c = ps2_blank.clone();
            c[4_000_000] = 0;
            c
        };
        let gc_59 = gamecube_card(64);
        let gc_2043 = gamecube_card(2048);
        let gc_bad_sum = {
            let mut c = gamecube_card(64);
            c[0] ^= 1;
            c
        };
        let gc_says_more = {
            let mut c = gamecube_card(64);
            c[0x22..0x24].copy_from_slice(&8u16.to_be_bytes());
            seal_gamecube_header(&mut c);
            c
        };
        let gc_short = gc_59[..gc_59.len() - 1].to_vec();
        let gc_odd = gamecube_card(96);
        let rows: Vec<(&str, &str, &[u8], bool)> = vec![
            ("psx", "card", &ps1, true),
            ("psx", "empty", &[], false),
            ("psx", "no header", &ps1_no_header, false),
            ("psx", "a byte short", &ps1_short, false),
            ("psx", "a byte long", &ps1_long, false),
            ("psx", "zip", &zip, false),
            ("psx", "neutral unit", b"MC-not-a-card", false),
            ("ps2", "8 MB", &ps2_8, true),
            ("ps2", "16 MB", &ps2_16, true),
            ("ps2", "32 MB", &ps2_32, true),
            ("ps2", "64 MB", &ps2_64, true),
            ("ps2", "empty", &[], false),
            ("ps2", "a page short", &ps2_short, false),
            ("ps2", "without ECC", &ps2_no_ecc, false),
            ("ps2", "wrong header", &ps2_wrong_header, false),
            ("ps2", "4 MB", &ps2_odd_size, false),
            ("ps2", "header says 16 MB", &ps2_says_16, false),
            ("ps2", "zip", &zip, false),
            ("ps2", "never formatted", &ps2_blank, true),
            ("ps2", "never formatted 16 MB", &ps2_blank_16, true),
            (
                "ps2",
                "never formatted, wrong size",
                &ps2_blank_wrong_size,
                false,
            ),
            ("ps2", "zeros", &ps2_zeros, false),
            ("ps2", "blank but one byte", &ps2_blank_but_one, false),
            ("ps2", "ps1 card", &ps1, false),
            ("ngc", "59 blocks", &gc_59, true),
            ("ngc", "2043 blocks", &gc_2043, true),
            ("gamecube", "59 blocks", &gc_59, true),
            ("ngc", "empty", &[], false),
            ("ngc", "bad checksum", &gc_bad_sum, false),
            ("ngc", "header says another size", &gc_says_more, false),
            ("ngc", "a byte short", &gc_short, false),
            ("ngc", "not a card size", &gc_odd, false),
            ("ngc", "zip", &zip, false),
            ("snes", "anything", &ps1, false),
        ];
        for (slug, name, bytes, want) in rows {
            assert_eq!(is_card(slug, bytes), want, "{slug} {name}");
        }
    }

    #[test]
    fn default_core_state_keys_are_unchanged() {
        let d = Path::new("games/5");
        assert_eq!(state_game(d, None, None).state_key("auto"), "auto");
        assert_eq!(
            state_game(d, Some("Disc 2"), None).state_key("auto"),
            "Disc 2/auto"
        );
    }

    #[test]
    fn other_core_state_keys_are_prefixed() {
        let d = Path::new("games/5");
        let game = state_game(d, None, Some("swanstation"));
        assert_eq!(game.state_key("auto"), "swanstation/auto");
        assert_eq!(game.states_dir(), d.join("swanstation"));
        let disc = state_game(d, Some("Disc 2"), Some("swanstation"));
        assert_eq!(disc.state_key("auto"), "swanstation/Disc 2/auto");
        assert_eq!(disc.state_remote_key("auto"), "Disc 2/auto");
        let game = GameSaves {
            emulator: "swanstation".into(),
            ..game
        };
        assert_eq!(
            game.old_state_slot("auto.swanstation.v1.state"),
            OldName::Ours("auto")
        );
    }

    #[test]
    fn games_with_saves_sees_another_cores_states() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("5").join("swanstation");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("auto.state"), b"S").unwrap();
        assert_eq!(games_with_saves(root.path()), vec![5]);
    }

    #[test]
    fn the_in_game_save_says_where_it_stands_with_romm() {
        use InGameSaveStatus::*;
        let record = InGameSaveRecord {
            md5: "same".into(),
            synced_at: 100,
        };
        let none = ServerSaves::default();
        let ours = ServerSaves {
            ours: true,
            other: None,
        };
        let gba = OtherSave {
            id: 6,
            emulator: "GBA".into(),
            at: 50,
        };
        let theirs = ServerSaves {
            ours: false,
            other: Some(gba.clone()),
        };
        let status = |local: Option<&str>, paired, pending, server: &ServerSaves| {
            in_game_save_status(local, Some(&record), paired, pending, server)
        };
        assert_eq!(
            status(Some("same"), true, false, &none),
            Some(Synced { at: 100 })
        );
        assert_eq!(
            status(Some("same"), true, true, &none),
            Some(Synced { at: 100 })
        );
        assert_eq!(status(Some("new"), true, false, &none), Some(NotSynced));
        assert_eq!(status(Some("new"), true, true, &none), Some(Waiting));
        assert_eq!(
            status(Some("same"), false, false, &none),
            Some(ThisComputerOnly)
        );
        assert_eq!(status(Some("new"), true, false, &theirs), Some(NotSynced));
        assert_eq!(status(None, true, false, &ours), Some(OnServer));
        assert_eq!(
            status(None, true, false, &theirs),
            Some(FromOtherEmulator(gba))
        );
        assert_eq!(status(None, false, false, &ours), None);
        assert_eq!(status(None, false, false, &theirs), None);
        assert_eq!(status(None, true, false, &none), None);
        assert_eq!(
            in_game_save_status(Some("never"), None, true, false, &none),
            Some(NotSynced)
        );
    }

    fn remote(id: i64, emulator: &str, at: &str) -> crate::romm::types::RemoteSave {
        crate::romm::types::RemoteSave {
            id,
            rom_id: 1813,
            file_name: "x.srm".into(),
            slot: Some(SRAM_SLOT.into()),
            updated_at: at.into(),
            content_hash: None,
            emulator: Some(emulator.into()),
        }
    }

    #[test]
    fn another_emulators_newest_save_is_offered_where_saves_carry_over() {
        let server = [
            remote(6, "GBA", "2026-09-20T09:01:55+00:00"),
            remote(8, "vba-m", "2026-09-25T09:00:00+00:00"),
        ];
        let saves = server_saves(&server, "gba", "mgba");
        assert!(!saves.ours);
        assert_eq!(
            saves.other,
            Some(OtherSave {
                id: 8,
                emulator: "vba-m".into(),
                at: 1_790_326_800
            })
        );
        let with_ours = [
            server[0].clone(),
            remote(20, "mgba", "2026-10-08T09:42:18+00:00"),
        ];
        assert!(server_saves(&with_ours, "gba", "mgba").ours);
        let mut uploaded = remote(9, "", "2026-09-30T09:00:00+00:00");
        uploaded.emulator = None;
        assert_eq!(
            server_saves(&[server[0].clone(), uploaded], "gba", "mgba").other,
            Some(OtherSave {
                id: 9,
                emulator: "another emulator".into(),
                at: 1_790_758_800
            })
        );
        assert_eq!(server_saves(&server, "n64", "mupen64plus_next").other, None);
        assert_eq!(
            server_saves(&server, "sega32", "picodrive")
                .other
                .map(|s| s.id),
            Some(8)
        );
        assert_eq!(server_saves(&[], "gba", "mgba"), ServerSaves::default());
    }

    #[test]
    fn another_emulators_save_is_used_only_in_a_form_this_one_reads() {
        assert_eq!(
            adapt_other_save("gba", b"raw".to_vec()),
            Some(b"raw".to_vec())
        );
        assert_eq!(adapt_other_save("gba", Vec::new()), None);
        assert_eq!(adapt_other_save("gba", b"PK\x03\x04zipped".to_vec()), None);
        assert_eq!(adapt_other_save("sega32", b"PK\x05\x06".to_vec()), None);
        assert_eq!(
            adapt_other_save("psx", vec![0; 131_072]).map(|b| b.len()),
            Some(131_072)
        );
        assert_eq!(adapt_other_save("psx", vec![0; 1_000]), None);
        assert_eq!(
            adapt_other_save("ps2", vec![0; 8_650_752]).map(|b| b.len()),
            Some(8_650_752)
        );
        assert_eq!(adapt_other_save("ps2", vec![0; 8_388_608]), None);
        assert_eq!(
            adapt_other_save("nds", dsv(b"game")),
            Some(b"game".to_vec())
        );
        assert_eq!(adapt_other_save("n64", b"raw".to_vec()), None);
    }

    #[test]
    fn only_saves_under_romps_emulator_are_ours() {
        let remote = |id, emulator: Option<&str>| crate::romm::types::RemoteSave {
            id,
            rom_id: 1813,
            file_name: "x.srm".into(),
            slot: Some(SRAM_SLOT.into()),
            updated_at: "2026-10-08T09:42:18+00:00".into(),
            content_hash: None,
            emulator: emulator.map(Into::into),
        };
        let server = vec![
            remote(20, Some("mgba")),
            remote(6, Some("GBA")),
            remote(7, None),
        ];
        let ours: Vec<i64> = for_emulator(server, "mgba").iter().map(|s| s.id).collect();
        assert_eq!(ours, [20]);
    }

    #[test]
    fn a_beetle_card_is_swanstations_own() {
        let beetle = remote(1, "mednafen_psx_hw", "2026-10-08T09:42:18+00:00");
        let ours = for_emulator(vec![beetle.clone()], "swanstation");
        assert_eq!(ours.iter().map(|s| s.id).collect::<Vec<_>>(), [1]);
        let saves = server_saves(&[beetle], "psx", "swanstation");
        assert!(saves.ours);
        assert_eq!(saves.other, None);
    }

    #[test]
    fn other_consoles_still_match_one_emulator() {
        let snes = remote(1, "snes9x", "2026-10-08T09:42:18+00:00");
        assert!(for_emulator(vec![snes], "bsnes").is_empty());
    }

    #[test]
    fn a_save_matching_the_servers_newest_counts_as_synced() {
        let remote = |id, hash: &str, at: &str| crate::romm::types::RemoteSave {
            id,
            rom_id: 5,
            file_name: "x.srm".into(),
            slot: Some(SRAM_SLOT.into()),
            updated_at: at.into(),
            content_hash: Some(hash.into()),
            emulator: Some("mgba".into()),
        };
        let server = [
            remote(1, "old", "2026-10-01T10:00:00+00:00"),
            remote(2, "abc", "2026-10-02T10:00:00+00:00"),
        ];
        assert_eq!(
            matching_server_save("abc", &server),
            Some(InGameSaveRecord {
                md5: "abc".into(),
                synced_at: 1_790_935_200
            })
        );
        assert_eq!(matching_server_save("old", &server), None);
        assert_eq!(matching_server_save("abc", &[]), None);
    }

    #[test]
    fn a_synced_save_is_remembered_as_it_is_now() {
        let dir = tempfile::tempdir().unwrap();
        let store = std::sync::Mutex::new(crate::store::Store::open_in_memory().unwrap());
        let game = GameSaves {
            rom_id: 5,
            dir: dir.path().to_path_buf(),
            title: "Zelda".into(),
            emulator: "snes9x".into(),
            save_file: SRAM_FILE.into(),
            save_emulator: "snes9x".into(),
            patched: false,
            playthrough: None,
            variant: None,
            states_core: None,
            state_base: "Zelda".into(),
            channel_file_id: None,
            platform_slug: String::new(),
            channel_file_name: None,
        };
        remember_synced(&store, &game);
        assert_eq!(store.lock().unwrap().in_game_save_record(5, ""), None);
        std::fs::write(dir.path().join(SRAM_FILE), b"save").unwrap();
        remember_synced(&store, &game);
        let record = store.lock().unwrap().in_game_save_record(5, "").unwrap();
        assert_eq!(record.md5, md5_hex(b"save"));
        assert_eq!(local_md5(&game).as_deref(), Some(record.md5.as_str()));
    }

    fn dsv(raw: &[u8]) -> Vec<u8> {
        let mut bytes = raw.to_vec();
        bytes.extend_from_slice(DESMUME_FOOTER);
        bytes.extend_from_slice(b"\0 \0\0\0 \0\0|-DESMUME SAVE-|");
        bytes
    }

    #[test]
    fn desmume_saves_become_the_raw_save_melonds_reads() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Spyro.dsv"), dsv(&[7; 8192])).unwrap();
        std::fs::write(dir.path().join("auto.state"), b"desmume").unwrap();
        std::fs::write(dir.path().join("slot-2.png"), b"picture").unwrap();
        adopt_desmume_saves(dir.path()).unwrap();
        assert_eq!(
            std::fs::read(dir.path().join(SRAM_FILE)).unwrap(),
            [7; 8192]
        );
        let backup = dir.path().join(DESMUME_BACKUP);
        for name in ["Spyro.dsv", "auto.state", "slot-2.png"] {
            assert!(!dir.path().join(name).exists(), "{name} is set aside");
            assert!(backup.join(name).exists(), "{name} is kept");
        }
    }

    #[test]
    fn ds_games_with_only_a_desmume_save_still_sync() {
        let server = tempfile::tempdir().unwrap();
        let game = server.path().join("42");
        std::fs::create_dir(&game).unwrap();
        std::fs::write(game.join("Spyro.dsv"), dsv(b"save")).unwrap();
        assert_eq!(games_with_saves(server.path()), [42]);
        assert_eq!(std::fs::read(game.join(SRAM_FILE)).unwrap(), b"save");
    }

    #[test]
    fn a_save_already_there_wins_over_desmumes() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(SRAM_FILE), b"from RomM").unwrap();
        std::fs::write(dir.path().join("Spyro.dsv"), dsv(b"old")).unwrap();
        adopt_desmume_saves(dir.path()).unwrap();
        assert_eq!(
            std::fs::read(dir.path().join(SRAM_FILE)).unwrap(),
            b"from RomM"
        );
        assert!(!dir.path().join("Spyro.dsv").exists());
        adopt_desmume_saves(dir.path()).unwrap();
    }

    #[test]
    fn folders_without_desmume_saves_are_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("auto.state"), b"melonds").unwrap();
        adopt_desmume_saves(dir.path()).unwrap();
        assert!(dir.path().join("auto.state").exists());
        assert!(!dir.path().join(DESMUME_BACKUP).exists());
    }

    #[test]
    fn md5_matches_known_vector() {
        assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
    }

    fn zipped(entries: &[(&str, &[u8])]) -> Vec<u8> {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, bytes) in entries {
            if name.ends_with('/') {
                zip.add_directory(*name, zip::write::SimpleFileOptions::default())
                    .unwrap();
            } else {
                zip.start_file(*name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(bytes).unwrap();
            }
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn a_plain_save_hashes_as_its_bytes() {
        assert_eq!(content_hash(b"abc"), md5_hex(b"abc"));
    }

    #[test]
    fn a_zipped_save_hashes_by_what_is_inside_as_romm_does() {
        let bytes = zipped(&[
            ("SAVE/", b""),
            ("SAVE/GAME1.SAV", b"one"),
            ("SAVE/GAME1", b"two"),
            ("FILEMODS.DBP", b"mods"),
        ]);
        let lines = format!(
            "FILEMODS.DBP:{}\nSAVE/GAME1:{}\nSAVE/GAME1.SAV:{}",
            md5_hex(b"mods"),
            md5_hex(b"two"),
            md5_hex(b"one")
        );
        assert_eq!(content_hash(&bytes), md5_hex(lines.as_bytes()));
    }

    #[test]
    fn mtime_is_iso_utc() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("game.srm");
        std::fs::write(&file, b"x").unwrap();
        let iso = file_iso_mtime(&file).unwrap();
        assert_eq!(iso.len(), "2026-09-26T10:00:00+00:00".len());
        assert!(iso.ends_with("+00:00"));
        assert!(file_iso_mtime(&dir.path().join("missing")).is_none());
    }

    #[test]
    fn only_the_newest_backups_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..(BACKUPS_KEPT + 3) {
            std::fs::write(dir.path().join("game.srm"), format!("v{i}")).unwrap();
            backup(dir.path(), "game.srm").unwrap();
        }
        let kept: Vec<_> = std::fs::read_dir(dir.path().join("backup"))
            .unwrap()
            .flatten()
            .collect();
        assert_eq!(kept.len(), BACKUPS_KEPT);
        let newest = std::fs::read_dir(dir.path().join("backup"))
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .max()
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(newest.join("game.srm")).unwrap(),
            format!("v{}", BACKUPS_KEPT + 2)
        );
    }

    #[test]
    fn server_copies_are_backed_up_without_overwriting() {
        let dir = tempfile::tempdir().unwrap();
        let a = backup_bytes(dir.path(), "server-slot-1.state", b"one").unwrap();
        let b = backup_bytes(dir.path(), "server-slot-1.state", b"two").unwrap();
        assert_ne!(a, b);
        assert_eq!(std::fs::read(a).unwrap(), b"one");
        assert_eq!(std::fs::read(b).unwrap(), b"two");
    }

    #[test]
    fn a_failed_automatic_save_is_set_aside_not_deleted() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(AUTO_STATE), b"broken").unwrap();
        set_aside_auto_state(dir.path()).unwrap();
        assert!(!dir.path().join(AUTO_STATE).exists());
        let kept: Vec<_> = std::fs::read_dir(dir.path().join("backup"))
            .unwrap()
            .flatten()
            .map(|e| std::fs::read(e.path().join("auto.state.failed")).unwrap())
            .collect();
        assert_eq!(kept, [b"broken".to_vec()]);
        assert!(set_aside_auto_state(dir.path()).is_ok());
    }

    #[test]
    fn a_new_backup_sorts_after_older_ones_stamped_later() {
        let dir = tempfile::tempdir().unwrap();
        let later = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis()
            + 60_000;
        for n in 0..BACKUPS_KEPT as u128 {
            std::fs::create_dir_all(dir.path().join("backup").join(format!("{:015}", later + n)))
                .unwrap();
        }
        std::fs::write(dir.path().join("game.srm"), "new").unwrap();
        let kept = backup(dir.path(), "game.srm").unwrap().unwrap();
        assert_eq!(std::fs::read_to_string(kept).unwrap(), "new");
    }

    #[test]
    fn backup_copies_existing_file_only() {
        let dir = tempfile::tempdir().unwrap();
        assert!(backup(dir.path(), "game.srm").unwrap().is_none());
        std::fs::write(dir.path().join("game.srm"), b"old").unwrap();
        let copy = backup(dir.path(), "game.srm").unwrap().unwrap();
        assert!(copy.starts_with(dir.path().join("backup")));
        assert_eq!(std::fs::read(copy).unwrap(), b"old");
        assert_eq!(std::fs::read(dir.path().join("game.srm")).unwrap(), b"old");
    }

    #[test]
    fn replace_file_writes_new_content() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sub/game.srm");
        replace_file(&file, b"one").unwrap();
        replace_file(&file, b"two").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"two");
        assert_eq!(
            std::fs::read_dir(dir.path().join("sub")).unwrap().count(),
            1
        );
    }

    #[test]
    fn states_are_named_after_the_downloaded_file() {
        assert_eq!(
            state_base(Some("/games/snes/Zelda (USA).sfc"), "Zelda"),
            "Zelda (USA)"
        );
        assert_eq!(
            state_base(Some("/games/psx/Final Fantasy VII"), "FF7"),
            "Final Fantasy VII"
        );
        assert_eq!(state_base(None, "Zelda"), "Zelda");
    }

    #[test]
    fn romps_old_state_names_are_told_apart() {
        let game = state_game(Path::new("g"), None, None);
        let snes = GameSaves {
            emulator: "snes9x".into(),
            ..game
        };
        assert_eq!(
            snes.old_state_slot("slot-1.snes9x.1-63-185488c.state"),
            OldName::Ours("slot-1")
        );
        assert_eq!(
            snes.old_state_slot("auto.snes9x.v1.state"),
            OldName::Ours("auto")
        );
        assert_eq!(
            snes.old_state_slot("Disc-2-slot-1.snes9x.1-63.state"),
            OldName::Others
        );
        assert_eq!(
            snes.old_state_slot("slot-1.mgba.1-63.state"),
            OldName::NotOld
        );
        assert_eq!(
            snes.old_state_slot("Zelda [2026-10-23 13-29-53-473].state"),
            OldName::NotOld
        );
        assert_eq!(
            snes.old_state_slot("Super.Mario.World.state"),
            OldName::NotOld
        );
    }

    #[test]
    fn each_emulator_syncs_its_own_in_game_save() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            in_game_save("snes9x", dir.path(), None),
            (SRAM_FILE.into(), "snes9x".into())
        );
        assert_eq!(
            in_game_save("armsx2", dir.path(), None),
            (ARMSX2_CARD.into(), "pcsx2".into())
        );
        let rom = Path::new("/roms/ps2/Ico (USA).m3u");
        assert_eq!(
            in_game_save("pcsx2", dir.path(), Some(rom)),
            ("Ico (USA).ps2".into(), "pcsx2".into())
        );
        std::fs::write(dir.path().join("Ico (USA) (Disc 1).ps2"), b"card").unwrap();
        assert_eq!(
            in_game_save("pcsx2", dir.path(), Some(rom)).0,
            "Ico (USA) (Disc 1).ps2"
        );
    }

    #[test]
    fn dosbox_pure_saves_in_a_zip_named_after_the_game() {
        let dir = tempfile::tempdir().unwrap();
        let rom = Path::new("/roms/dos/Strike Commander.zip");
        assert_eq!(
            in_game_save("dosbox_pure", dir.path(), Some(rom)),
            ("Strike Commander.pure.zip".into(), "dosbox_pure".into())
        );
        assert_eq!(
            in_game_save("dosbox_pure", dir.path(), None).0,
            "DOSBox-pure.pure.zip"
        );
        std::fs::write(dir.path().join("Strike Commander (CD).pure.zip"), b"zip").unwrap();
        assert_eq!(
            in_game_save("dosbox_pure", dir.path(), Some(rom)).0,
            "Strike Commander (CD).pure.zip"
        );
    }

    const AZAHAR_SAVE: &str =
        "Azahar/sdmc/Nintendo 3DS/0000/0000/title/00040000/00055d00/data/00000001/main";

    fn azahar_game(dir: &Path) -> GameSaves {
        let (save_file, save_emulator) = in_game_save("azahar", dir, None);
        GameSaves {
            rom_id: 7,
            dir: dir.to_path_buf(),
            title: "Ocarina".into(),
            emulator: "azahar".into(),
            save_file,
            save_emulator,
            patched: false,
            playthrough: None,
            variant: None,
            states_core: None,
            state_base: "Zelda".into(),
            channel_file_id: None,
            platform_slug: String::new(),
            channel_file_name: None,
        }
    }

    fn put(dir: &Path, name: &str, body: &[u8]) {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }

    fn azahar_zip(body: &[u8]) -> Vec<u8> {
        let from = tempfile::tempdir().unwrap();
        put(from.path(), AZAHAR_SAVE, body);
        crate::azahar_saves::pack(&from.path().join("Azahar"))
            .unwrap()
            .unwrap()
    }

    #[test]
    fn azahar_saves_sync_as_one_zip() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            in_game_save("azahar", dir.path(), None),
            ("azahar-saves.zip".into(), "azahar".into())
        );
        assert_eq!(azahar_game(dir.path()).remote_sram_name(), "Ocarina.zip");
    }

    #[test]
    fn a_3ds_save_made_while_playing_is_seen() {
        let dir = tempfile::tempdir().unwrap();
        let game = azahar_game(dir.path());
        assert_eq!(local_md5(&game), None);
        put(dir.path(), AZAHAR_SAVE, b"played");
        assert!(local_md5(&game).is_some());
        assert!(dir.path().join("azahar-saves.zip").exists());
    }

    #[test]
    fn an_unchanged_azahar_save_is_in_sync() {
        let dir = tempfile::tempdir().unwrap();
        let game = azahar_game(dir.path());
        put(dir.path(), AZAHAR_SAVE, b"played");
        let first = local_md5(&game);
        let later = SystemTime::now() + std::time::Duration::from_secs(3600);
        std::fs::File::options()
            .write(true)
            .open(dir.path().join(AZAHAR_SAVE))
            .unwrap()
            .set_modified(later)
            .unwrap();
        assert_eq!(local_md5(&game), first);
        put(dir.path(), AZAHAR_SAVE, b"played more");
        assert_ne!(local_md5(&game), first);
    }

    #[test]
    fn a_downloaded_3ds_save_is_unpacked_for_azahar() {
        let dir = tempfile::tempdir().unwrap();
        let game = azahar_game(dir.path());
        put(dir.path(), AZAHAR_SAVE, b"old");
        local_md5(&game);
        install_download(&game, &azahar_zip(b"new")).unwrap();
        assert_eq!(std::fs::read(dir.path().join(AZAHAR_SAVE)).unwrap(), b"new");
        assert_eq!(local_md5(&game), Some(content_hash(&azahar_zip(b"new"))));
    }

    const VITA_SAVE: &str = "vita3k/ux0/user/00/savedata/PCSE00286/MainData.bin";

    fn vita_game(dir: &Path) -> GameSaves {
        let (save_file, save_emulator) = in_game_save("vita3k", dir, None);
        GameSaves {
            rom_id: 8,
            dir: dir.to_path_buf(),
            title: "Worms".into(),
            emulator: "vita3k".into(),
            save_file,
            save_emulator,
            patched: false,
            playthrough: None,
            variant: None,
            states_core: None,
            state_base: "Zelda".into(),
            channel_file_id: None,
            platform_slug: String::new(),
            channel_file_name: None,
        }
    }

    fn vita_zip(body: &[u8]) -> Vec<u8> {
        let from = tempfile::tempdir().unwrap();
        put(from.path(), VITA_SAVE, body);
        crate::title_saves::VITA
            .pack(&from.path().join("vita3k"))
            .unwrap()
            .unwrap()
    }

    #[test]
    fn scummvm_syncs_all_slots_and_leaves_romp_files_alone() {
        let dir = tempfile::tempdir().unwrap();
        let (save_file, save_emulator) = in_game_save("scummvm", dir.path(), None);
        let game = GameSaves {
            save_file,
            save_emulator,
            emulator: "scummvm".into(),
            title: "Atlantis".into(),
            platform_slug: "scummvm".into(),
            ..vita_game(dir.path())
        };
        assert_eq!(game.remote_sram_name(), "Atlantis.zip");
        put(dir.path(), "screenshots/scene.png", b"picture");
        let config = "scummvm-config/scummvm.ini";
        put(dir.path(), config, b"[scummvm]\nsubtitles=true\n");
        assert!(local_md5(&game).is_none());
        put(dir.path(), "scummvm/atlantis.s01", b"first");
        put(dir.path(), "scummvm/atlantis.s02", b"second");
        let archive = read_save(&game).unwrap();
        assert_eq!(
            crate::title_saves::SCUMMVM
                .read_zip(&archive)
                .unwrap()
                .len(),
            2
        );
        let preferences = b"[scummvm]\nsubtitles=false\n";
        put(dir.path(), config, preferences);
        assert_eq!(local_md5(&game), Some(content_hash(&archive)));
        put(dir.path(), "scummvm/atlantis.s03", b"newer");
        install_download(&game, &archive).unwrap();
        assert_eq!(std::fs::read(dir.path().join(config)).unwrap(), preferences);
        assert!(!dir.path().join("scummvm/atlantis.s03").exists());
        assert_eq!(
            std::fs::read(dir.path().join("scummvm/atlantis.s02")).unwrap(),
            b"second"
        );
        assert_eq!(
            std::fs::read(dir.path().join("screenshots/scene.png")).unwrap(),
            b"picture"
        );
        assert_eq!(local_md5(&game), Some(content_hash(&archive)));
    }

    #[test]
    fn cemu_saves_sync_as_one_zip() {
        let dir = tempfile::tempdir().unwrap();
        let (save_file, save_emulator) = in_game_save("cemu", dir.path(), None);
        let game = GameSaves {
            save_file,
            save_emulator,
            emulator: "cemu".into(),
            title: "Mario Kart 8".into(),
            platform_slug: "wiiu".into(),
            ..vita_game(dir.path())
        };
        let path = "Cemu/mlc01/usr/save/00050000/1010ed00/user/80000001/userdata.dat";
        assert_eq!(game.remote_sram_name(), "Mario Kart 8.zip");
        assert!(local_md5(&game).is_none());
        put(dir.path(), path, b"saved");
        let archive = read_save(&game).unwrap();
        put(dir.path(), path, b"changed");
        install_download(&game, &archive).unwrap();
        assert_eq!(std::fs::read(dir.path().join(path)).unwrap(), b"saved");
        assert_eq!(local_md5(&game), Some(content_hash(&archive)));
    }

    #[test]
    fn vita_saves_sync_as_one_zip() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            in_game_save("vita3k", dir.path(), None),
            ("vita3k-saves.zip".into(), "vita3k".into())
        );
        assert_eq!(vita_game(dir.path()).remote_sram_name(), "Worms.zip");
        let game = vita_game(dir.path());
        assert_eq!(local_md5(&game), None);
        put(dir.path(), VITA_SAVE, b"played");
        assert!(local_md5(&game).is_some());
        assert!(dir.path().join("vita3k-saves.zip").exists());
    }

    #[test]
    fn a_downloaded_vita_save_is_unpacked_for_vita3k() {
        let dir = tempfile::tempdir().unwrap();
        let game = vita_game(dir.path());
        put(dir.path(), VITA_SAVE, b"old");
        local_md5(&game);
        install_download(&game, &vita_zip(b"new")).unwrap();
        assert_eq!(std::fs::read(dir.path().join(VITA_SAVE)).unwrap(), b"new");
        assert_eq!(local_md5(&game), Some(content_hash(&vita_zip(b"new"))));
    }

    #[test]
    fn a_3ds_save_from_elsewhere_stays_in_sync_once_downloaded() {
        let dir = tempfile::tempdir().unwrap();
        let game = azahar_game(dir.path());
        let mut out = io::Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(&mut out);
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        zip.add_directory("Azahar-made folder entry/", stored).ok();
        zip.start_file(AZAHAR_SAVE.trim_start_matches("Azahar/"), stored)
            .unwrap();
        io::Write::write_all(&mut zip, b"from another RomP").unwrap();
        zip.finish().unwrap();
        let theirs = out.into_inner();
        install_download(&game, &theirs).unwrap();
        assert_eq!(local_md5(&game), Some(content_hash(&theirs)));
    }

    #[test]
    fn a_bad_3ds_download_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let game = azahar_game(dir.path());
        put(dir.path(), AZAHAR_SAVE, b"mine");
        let before = local_md5(&game);
        let mut out = io::Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(&mut out);
        zip.start_file("../escaped", zip::write::SimpleFileOptions::default())
            .unwrap();
        io::Write::write_all(&mut zip, b"x").unwrap();
        zip.finish().unwrap();
        assert!(install_download(&game, &out.into_inner()).is_err());
        assert_eq!(
            std::fs::read(dir.path().join(AZAHAR_SAVE)).unwrap(),
            b"mine"
        );
        assert_eq!(local_md5(&game), before);
    }

    #[test]
    fn games_with_only_a_3ds_save_count_as_having_saves() {
        let root = tempfile::tempdir().unwrap();
        put(&root.path().join("9"), AZAHAR_SAVE, b"save");
        assert_eq!(games_with_saves(root.path()), [9]);
    }

    #[test]
    fn a_dos_save_goes_up_named_after_the_game_file_as_argosy_names_it() {
        let game = GameSaves {
            rom_id: 3,
            dir: PathBuf::from("/saves/3"),
            title: "Strike Commander: CD".into(),
            emulator: "dosbox_pure".into(),
            save_file: "Strike Commander (1993).pure.zip".into(),
            save_emulator: "dosbox_pure".into(),
            patched: false,
            playthrough: None,
            variant: None,
            states_core: None,
            state_base: "Zelda".into(),
            channel_file_id: None,
            platform_slug: String::new(),
            channel_file_name: None,
        };
        assert_eq!(game.remote_sram_name(), "Strike Commander (1993).zip");
    }

    #[test]
    fn games_with_only_a_dos_save_count_as_having_saves() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("3")).unwrap();
        std::fs::write(root.path().join("3/Stonekeep.pure.zip"), b"zip").unwrap();
        assert_eq!(games_with_saves(root.path()), [3]);
    }

    #[test]
    fn a_memory_card_has_its_folder_before_the_game_starts() {
        let root = tempfile::tempdir().unwrap();
        let card = GameSaves {
            rom_id: 7,
            dir: root.path().join("7"),
            title: "Silent Hill 2".into(),
            emulator: "armsx2".into(),
            save_file: ARMSX2_CARD.into(),
            save_emulator: PS2_CARD_EMULATOR.into(),
            patched: false,
            playthrough: None,
            variant: None,
            states_core: None,
            state_base: "Zelda".into(),
            channel_file_id: None,
            platform_slug: String::new(),
            channel_file_name: None,
        };
        make_save_folder(&card).unwrap();
        assert!(root.path().join("7/pcsx2/memcards").is_dir());
        assert!(!root.path().join("7").join(ARMSX2_CARD).exists());
    }

    #[test]
    fn games_with_only_a_memory_card_count_as_having_saves() {
        let root = tempfile::tempdir().unwrap();
        let armsx2 = root.path().join("7").join(ARMSX2_CARD);
        std::fs::create_dir_all(armsx2.parent().unwrap()).unwrap();
        std::fs::write(&armsx2, b"card").unwrap();
        std::fs::create_dir_all(root.path().join("8")).unwrap();
        std::fs::write(root.path().join("8/Ico.ps2"), b"card").unwrap();
        std::fs::create_dir_all(root.path().join("9")).unwrap();
        let mut ids = games_with_saves(root.path());
        ids.sort();
        assert_eq!(ids, [7, 8]);
    }

    mod sram {
        use super::super::*;
        use crate::romm::client::tests::base_of;
        use serde_json::json;
        use wiremock::matchers::{method, path, query_param};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        fn game(dir: &Path) -> GameSaves {
            GameSaves {
                rom_id: 5,
                dir: dir.to_path_buf(),
                title: "Zelda: Link".into(),
                emulator: "snes9x".into(),
                save_file: SRAM_FILE.into(),
                save_emulator: "snes9x".into(),
                patched: false,
                playthrough: None,
                variant: None,
                states_core: None,
                state_base: "Zelda".into(),
                channel_file_id: None,
                platform_slug: String::new(),
                channel_file_name: None,
            }
        }

        #[test]
        fn a_file_a_game_starts_with_keeps_its_own_saves() {
            let dir = tempfile::tempdir().unwrap();
            let original = game(dir.path());
            assert_eq!(original.sram_slot(), SRAM_SLOT);
            assert_eq!(original.state_key("auto"), "auto");
            let hack = GameSaves {
                variant: Some(variant_of("hack/Super Metroid - Advent.smc")),
                ..original
            };
            assert_eq!(hack.sram_slot(), "Super Metroid - Advent");
            assert_eq!(hack.record_variant(), "Super Metroid - Advent");
            assert_eq!(hack.remote_sram_name(), "Super Metroid - Advent.srm");
            assert_eq!(
                hack.old_state_slot("Super-Metroid---Advent-auto.snes9x.1-63.state"),
                OldName::Ours("auto")
            );
            assert_eq!(
                hack.old_state_slot("auto.snes9x.1-63.state"),
                OldName::Others
            );
        }

        #[test]
        fn a_files_save_name_is_safe() {
            assert_eq!(variant_of("Zelda: <Hack>?.nes"), "Zelda- -Hack--");
            assert_eq!(variant_of(".smc"), "smc");
            assert_eq!(variant_of("..."), "file");
        }

        fn ps2_game(dir: &Path) -> GameSaves {
            let (save_file, save_emulator) = in_game_save("armsx2", dir, None);
            GameSaves {
                emulator: "armsx2".into(),
                save_file,
                save_emulator,
                ..game(dir)
            }
        }

        fn client(server: &MockServer) -> Client {
            Client::new(base_of(server, "/")).with_token("t".into())
        }

        fn save_json(id: i64, updated: &str) -> serde_json::Value {
            json!({"id": id, "rom_id": 5, "file_name": "Zelda [t].srm", "slot": "autosave",
                   "updated_at": updated, "content_hash": "h", "emulator": "snes9x"})
        }

        /// A save of RomP's on RomM, with this content hash.
        fn remote(id: i64, hash: &str, updated: &str) -> serde_json::Value {
            json!({"id": id, "rom_id": 5, "file_name": "Zelda [t].srm", "slot": "autosave",
                   "updated_at": updated, "content_hash": hash, "emulator": "snes9x"})
        }

        /// A newer save from another emulator, which RomP's sync leaves alone.
        fn other(id: i64, updated: &str) -> serde_json::Value {
            json!({"id": id, "rom_id": 5, "file_name": "Zelda.sav", "slot": "autosave",
                   "updated_at": updated, "content_hash": "other", "emulator": "bsnes"})
        }

        async fn listed(server: &MockServer, saves: serde_json::Value) {
            Mock::given(method("GET"))
                .and(path("/api/saves"))
                .respond_with(ResponseTemplate::new(200).set_body_json(saves))
                .mount(server)
                .await;
        }

        async fn content(server: &MockServer, id: i64, bytes: &[u8], times: u64) {
            Mock::given(method("GET"))
                .and(path(format!("/api/saves/{id}/content")))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes.to_vec()))
                .expect(times)
                .mount(server)
                .await;
        }

        async fn uploads(server: &MockServer, status: u16, times: u64) {
            Mock::given(method("POST"))
                .and(path("/api/saves"))
                .and(query_param("slot", "autosave"))
                .and(query_param("overwrite", "false"))
                .respond_with(ResponseTemplate::new(status).set_body_json(save_json(1, "t")))
                .expect(times)
                .mount(server)
                .await;
        }

        fn synced(bytes: &[u8]) -> InGameSaveRecord {
            InGameSaveRecord {
                md5: md5_hex(bytes),
                synced_at: 0,
            }
        }

        #[test]
        fn the_save_here_romms_and_the_last_synced_decide_what_happens() {
            use SramAction::*;
            let (here, romm, base) = (Some("here"), Some(Some("romm")), Some("base"));
            assert_eq!(sram_action(None, None, None), InSync);
            assert_eq!(sram_action(here, None, base), Upload);
            assert_eq!(sram_action(None, romm, base), Download);
            assert_eq!(sram_action(here, Some(Some("here")), None), InSync);
            assert_eq!(sram_action(here, romm, Some("here")), Download);
            assert_eq!(sram_action(here, Some(Some("base")), base), Upload);
            assert_eq!(sram_action(here, romm, base), Ask);
            assert_eq!(sram_action(here, romm, None), Ask);
            assert_eq!(sram_action(here, Some(None), Some("here")), Download);
            assert_eq!(sram_action(here, Some(None), None), Ask);
        }

        #[tokio::test]
        async fn with_no_save_anywhere_nothing_happens() {
            let server = MockServer::start().await;
            listed(&server, json!([other(9, "2026-10-09T09:00:00+00:00")])).await;
            uploads(&server, 200, 0).await;
            content(&server, 9, b"other", 0).await;
            let dir = tempfile::tempdir().unwrap();
            let outcome = sync_sram(&client(&server), "dev", &game(dir.path()), None).await;
            assert_eq!(outcome.unwrap(), SramOutcome::InSync);
        }

        #[tokio::test]
        async fn a_zipped_save_matching_romms_is_in_sync() {
            let server = MockServer::start().await;
            let bytes = super::zipped(&[("SAVE.DAT", b"progress")]);
            listed(
                &server,
                json!([remote(
                    4,
                    &content_hash(&bytes),
                    "2026-10-08T09:00:00+00:00"
                )]),
            )
            .await;
            uploads(&server, 200, 0).await;
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join(SRAM_FILE), &bytes).unwrap();
            let outcome = sync_sram(&client(&server), "dev", &game(dir.path()), None).await;
            assert_eq!(outcome.unwrap(), SramOutcome::InSync);
            assert_eq!(
                local_md5(&game(dir.path())).as_deref(),
                Some(content_hash(&bytes).as_str())
            );
        }

        #[tokio::test]
        async fn a_save_only_here_uploads() {
            let server = MockServer::start().await;
            listed(&server, json!([])).await;
            uploads(&server, 200, 1).await;
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join(SRAM_FILE), b"mine").unwrap();
            let outcome = sync_sram(&client(&server), "dev", &game(dir.path()), None).await;
            assert_eq!(outcome.unwrap(), SramOutcome::Uploaded);
        }

        #[tokio::test]
        async fn a_save_only_on_romm_comes_down_the_newest_of_romps() {
            let server = MockServer::start().await;
            listed(
                &server,
                json!([
                    remote(19, "a", "2026-10-01T09:00:00+00:00"),
                    remote(20, "b", "2026-10-08T09:42:18+00:00"),
                    other(6, "2026-10-09T09:00:00+00:00"),
                ]),
            )
            .await;
            content(&server, 20, b"from romm", 1).await;
            content(&server, 6, b"other", 0).await;
            Mock::given(method("POST"))
                .and(path("/api/saves/20/downloaded"))
                .and(wiremock::matchers::body_json(json!({
                    "device_id": "dev", "content_hash": md5_hex(b"from romm")
                })))
                .respond_with(ResponseTemplate::new(200).set_body_json(remote(20, "b", "t")))
                .expect(1)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let outcome = sync_sram(&client(&server), "dev", &game(dir.path()), None).await;
            assert_eq!(outcome.unwrap(), SramOutcome::Downloaded { backup: None });
            assert_eq!(
                std::fs::read(dir.path().join(SRAM_FILE)).unwrap(),
                b"from romm"
            );
        }

        #[tokio::test]
        async fn the_same_save_on_both_sides_is_in_sync_whatever_was_recorded() {
            let server = MockServer::start().await;
            listed(
                &server,
                json!([remote(4, &md5_hex(b"mine"), "2026-10-08T09:00:00+00:00")]),
            )
            .await;
            uploads(&server, 200, 0).await;
            content(&server, 4, b"mine", 0).await;
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join(SRAM_FILE), b"mine").unwrap();
            let outcome = sync_sram(&client(&server), "dev", &game(dir.path()), None).await;
            assert_eq!(outcome.unwrap(), SramOutcome::InSync);
        }

        #[tokio::test]
        async fn a_save_unchanged_here_takes_romms_newer_one_and_keeps_a_backup() {
            let server = MockServer::start().await;
            listed(
                &server,
                json!([remote(4, "newer", "2026-10-08T09:00:00+00:00")]),
            )
            .await;
            content(&server, 4, b"new", 1).await;
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join(SRAM_FILE), b"old").unwrap();
            let outcome = sync_sram(
                &client(&server),
                "dev",
                &game(dir.path()),
                Some(&synced(b"old")),
            )
            .await
            .unwrap();
            let SramOutcome::Downloaded {
                backup: Some(backup),
            } = outcome
            else {
                panic!("{outcome:?}")
            };
            assert_eq!(std::fs::read(backup).unwrap(), b"old");
            assert_eq!(std::fs::read(dir.path().join(SRAM_FILE)).unwrap(), b"new");
        }

        #[tokio::test]
        async fn a_save_changed_here_uploads_over_romms_unchanged_one() {
            let server = MockServer::start().await;
            listed(
                &server,
                json!([remote(4, &md5_hex(b"old"), "2026-10-08T09:00:00+00:00")]),
            )
            .await;
            uploads(&server, 200, 1).await;
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join(SRAM_FILE), b"new").unwrap();
            let outcome = sync_sram(
                &client(&server),
                "dev",
                &game(dir.path()),
                Some(&synced(b"old")),
            )
            .await;
            assert_eq!(outcome.unwrap(), SramOutcome::Uploaded);
        }

        #[tokio::test]
        async fn saves_that_differ_with_nothing_to_tell_which_is_newer_are_asked_about() {
            for record in [None, Some(synced(b"base"))] {
                let server = MockServer::start().await;
                listed(
                    &server,
                    json!([remote(4, "theirs", "2026-10-08T09:00:00+00:00")]),
                )
                .await;
                uploads(&server, 200, 0).await;
                content(&server, 4, b"theirs", 0).await;
                let dir = tempfile::tempdir().unwrap();
                std::fs::write(dir.path().join(SRAM_FILE), b"mine").unwrap();
                let outcome =
                    sync_sram(&client(&server), "dev", &game(dir.path()), record.as_ref()).await;
                let Ok(SramOutcome::Conflict(conflict)) = outcome else {
                    panic!("{outcome:?}")
                };
                assert_eq!(conflict.save_id, Some(4));
                assert_eq!(
                    conflict.server_updated_at.as_deref(),
                    Some("2026-10-08T09:00:00+00:00")
                );
                assert_eq!(std::fs::read(dir.path().join(SRAM_FILE)).unwrap(), b"mine");
            }
        }

        #[tokio::test]
        async fn an_upload_romm_refuses_becomes_a_question() {
            let server = MockServer::start().await;
            listed(
                &server,
                json!([remote(4, &md5_hex(b"old"), "2026-10-08T09:00:00+00:00")]),
            )
            .await;
            uploads(&server, 409, 1).await;
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join(SRAM_FILE), b"new").unwrap();
            let outcome = sync_sram(
                &client(&server),
                "dev",
                &game(dir.path()),
                Some(&synced(b"old")),
            )
            .await;
            let Ok(SramOutcome::Conflict(conflict)) = outcome else {
                panic!("{outcome:?}")
            };
            assert_eq!(conflict.save_id, Some(4));
        }

        #[tokio::test]
        async fn a_ps2_memory_card_uploads_under_the_shared_ps2_name() {
            let server = MockServer::start().await;
            listed(&server, json!([])).await;
            Mock::given(method("POST"))
                .and(path("/api/saves"))
                .and(query_param("emulator", "pcsx2"))
                .respond_with(ResponseTemplate::new(200).set_body_json(save_json(1, "t")))
                .expect(1)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let card = dir.path().join(ARMSX2_CARD);
            std::fs::create_dir_all(card.parent().unwrap()).unwrap();
            std::fs::write(&card, b"card").unwrap();
            let game = ps2_game(dir.path());
            assert_eq!(game.remote_sram_name(), "Zelda- Link.ps2");
            let outcome = sync_sram(&client(&server), "dev", &game, None).await;
            assert_eq!(outcome.unwrap(), SramOutcome::Uploaded);
        }

        #[tokio::test]
        async fn a_downloaded_memory_card_lands_where_the_emulator_reads_it() {
            let server = MockServer::start().await;
            listed(
                &server,
                json!([{"id": 4, "rom_id": 5, "file_name": "Zelda.ps2", "slot": "autosave",
                    "updated_at": "2026-10-08T09:00:00+00:00", "content_hash": "new", "emulator": "pcsx2"}]),
            )
            .await;
            content(&server, 4, b"new card", 1).await;
            let dir = tempfile::tempdir().unwrap();
            let card = dir.path().join(ARMSX2_CARD);
            std::fs::create_dir_all(card.parent().unwrap()).unwrap();
            std::fs::write(&card, b"old card").unwrap();
            let outcome = sync_sram(
                &client(&server),
                "dev",
                &ps2_game(dir.path()),
                Some(&synced(b"old card")),
            )
            .await
            .unwrap();
            assert_eq!(std::fs::read(&card).unwrap(), b"new card");
            let SramOutcome::Downloaded {
                backup: Some(backup),
            } = outcome
            else {
                panic!("expected a download with a backup, got {outcome:?}");
            };
            assert_eq!(std::fs::read(backup).unwrap(), b"old card");
        }

        #[test]
        fn ds_saves_are_named_like_melonds_names_them() {
            let dir = tempfile::tempdir().unwrap();
            let ds = GameSaves {
                emulator: "melondsds".into(),
                save_emulator: "melondsds".into(),
                ..game(dir.path())
            };
            assert_eq!(ds.remote_sram_name(), "Zelda- Link.sav");
            assert_eq!(game(dir.path()).remote_sram_name(), "Zelda- Link.srm");
        }

        #[tokio::test]
        async fn resolving_backs_up_the_loser() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/api/saves"))
                .and(query_param("slot", "autosave"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                    remote(6, "a", "2026-09-25T10:00:00+00:00"),
                    remote(7, "b", "2026-09-26T10:00:00+00:00"),
                    other(9, "2026-09-27T10:00:00+00:00")
                ])))
                .mount(&server)
                .await;
            Mock::given(method("GET"))
                .and(path("/api/saves/7/content"))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(b"server".to_vec()))
                .mount(&server)
                .await;
            Mock::given(method("POST"))
                .and(path("/api/saves"))
                .and(query_param("overwrite", "true"))
                .respond_with(ResponseTemplate::new(200).set_body_json(save_json(8, "t")))
                .expect(1)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join(SRAM_FILE), b"local").unwrap();
            let conflict = SramConflict {
                save_id: None,
                server_updated_at: None,
                local_updated_at: None,
            };
            let c = client(&server);
            let g = game(dir.path());
            assert_eq!(
                resolve_sram(&c, "dev", &g, &conflict, Keep::Local)
                    .await
                    .unwrap(),
                SramOutcome::Uploaded
            );
            let outcome = resolve_sram(&c, "dev", &g, &conflict, Keep::Server)
                .await
                .unwrap();
            let SramOutcome::Downloaded {
                backup: Some(backup),
            } = outcome
            else {
                panic!()
            };
            assert_eq!(std::fs::read(backup).unwrap(), b"local");
            assert_eq!(
                std::fs::read(dir.path().join(SRAM_FILE)).unwrap(),
                b"server"
            );
        }
    }

    mod other_emulator {
        use super::super::*;
        use crate::romm::client::tests::base_of;
        use serde_json::json;
        use wiremock::matchers::{method, path, query_param, query_param_is_missing};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        const GBA_CORE: &str = "mgba";

        fn client(server: &MockServer) -> Client {
            Client::new(base_of(server, "/")).with_token("t".into())
        }

        async fn heartbeat(server: &MockServer, body: serde_json::Value) {
            Mock::given(method("GET"))
                .and(path("/api/heartbeat"))
                .respond_with(ResponseTemplate::new(200).set_body_json(body))
                .mount(server)
                .await;
        }

        async fn romm_5_5(server: &MockServer) {
            heartbeat(
                server,
                json!({"SYSTEM": {"VERSION": "5.5.0"}, "SAVE_SYNC": {"SNAPSHOT_RETENTION": 10}}),
            )
            .await;
        }

        async fn converted(server: &MockServer, core: &str, reply: ResponseTemplate) {
            Mock::given(method("GET"))
                .and(path("/api/saves/8/content"))
                .and(query_param("core", core))
                .and(query_param("device_id", "dev"))
                .and(query_param("optimistic", "true"))
                .respond_with(reply)
                .expect(1)
                .mount(server)
                .await;
        }

        fn as_file(save_path: &str, bytes: &[u8]) -> ResponseTemplate {
            ResponseTemplate::new(200)
                .insert_header("X-Save-Path", save_path)
                .set_body_bytes(bytes.to_vec())
        }

        async fn plain(server: &MockServer, bytes: &[u8], times: u64) {
            Mock::given(method("GET"))
                .and(path("/api/saves/8/content"))
                .and(query_param_is_missing("core"))
                .and(query_param("device_id", "dev"))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes.to_vec()))
                .expect(times)
                .mount(server)
                .await;
        }

        #[tokio::test]
        async fn another_emulators_save_comes_converted_from_romm_5_5() {
            let server = MockServer::start().await;
            romm_5_5(&server).await;
            converted(&server, GBA_CORE, as_file("saves/Zelda.srm", b"converted")).await;
            plain(&server, b"plain", 0).await;
            let bytes = other_save_bytes(&client(&server), "dev", "gba", GBA_CORE, 8)
                .await
                .unwrap();
            assert_eq!(bytes.as_deref(), Some(&b"converted"[..]));
        }

        #[tokio::test]
        async fn a_32x_save_comes_converted_for_picodrive() {
            let server = MockServer::start().await;
            romm_5_5(&server).await;
            converted(&server, "picodrive", as_file("Chaotix.srm", b"converted")).await;
            plain(&server, b"plain", 0).await;
            let bytes = other_save_bytes(&client(&server), "dev", "sega32", "picodrive", 8)
                .await
                .unwrap();
            assert_eq!(bytes.as_deref(), Some(&b"converted"[..]));
        }

        #[tokio::test]
        async fn a_converted_save_counts_whatever_the_case_of_its_extension() {
            let server = MockServer::start().await;
            romm_5_5(&server).await;
            converted(&server, GBA_CORE, as_file("Zelda.SRM", b"converted")).await;
            plain(&server, b"plain", 0).await;
            let bytes = other_save_bytes(&client(&server), "dev", "gba", GBA_CORE, 8)
                .await
                .unwrap();
            assert_eq!(bytes.as_deref(), Some(&b"converted"[..]));
        }

        #[tokio::test]
        async fn a_converted_file_this_emulator_doesnt_read_is_fetched_plain() {
            let server = MockServer::start().await;
            romm_5_5(&server).await;
            converted(&server, GBA_CORE, as_file("Zelda.dsv", b"converted")).await;
            plain(&server, b"plain", 1).await;
            let bytes = other_save_bytes(&client(&server), "dev", "gba", GBA_CORE, 8)
                .await
                .unwrap();
            assert_eq!(bytes, adapt_other_save("gba", b"plain".to_vec()));
        }

        /// RomM names every file it converted; one it sends unnamed is the save as stored.
        #[tokio::test]
        async fn an_unnamed_reply_is_fetched_plain() {
            let server = MockServer::start().await;
            romm_5_5(&server).await;
            converted(
                &server,
                GBA_CORE,
                ResponseTemplate::new(200).set_body_bytes(b"stored".to_vec()),
            )
            .await;
            plain(&server, b"plain", 1).await;
            let bytes = other_save_bytes(&client(&server), "dev", "gba", GBA_CORE, 8)
                .await
                .unwrap();
            assert_eq!(bytes, adapt_other_save("gba", b"plain".to_vec()));
        }

        #[tokio::test]
        async fn a_converted_ds_save_is_taken_as_romm_made_it() {
            let mut body = b"melon save".to_vec();
            body.extend_from_slice(DESMUME_FOOTER);
            body.extend_from_slice(b"tail");
            assert_ne!(adapt_other_save("nds", body.clone()), Some(body.clone()));
            let server = MockServer::start().await;
            romm_5_5(&server).await;
            converted(&server, "melonds", as_file("Zelda.srm", &body)).await;
            plain(&server, b"plain", 0).await;
            let bytes = other_save_bytes(&client(&server), "dev", "nds", "melonds", 8)
                .await
                .unwrap();
            assert_eq!(bytes, Some(body));
        }

        #[tokio::test]
        async fn an_older_romm_is_not_asked_to_convert() {
            let server = MockServer::start().await;
            heartbeat(&server, json!({"SYSTEM": {"VERSION": "5.4.0"}})).await;
            plain(&server, b"plain", 1).await;
            let bytes = other_save_bytes(&client(&server), "dev", "gba", GBA_CORE, 8)
                .await
                .unwrap();
            assert_eq!(bytes, adapt_other_save("gba", b"plain".to_vec()));
        }

        #[tokio::test]
        async fn a_save_romm_wont_convert_is_fetched_plain() {
            for status in [400, 409, 422, 500, 503] {
                let server = MockServer::start().await;
                romm_5_5(&server).await;
                converted(&server, GBA_CORE, ResponseTemplate::new(status)).await;
                plain(&server, b"plain", 1).await;
                let bytes = other_save_bytes(&client(&server), "dev", "gba", GBA_CORE, 8)
                    .await
                    .unwrap();
                assert_eq!(
                    bytes,
                    adapt_other_save("gba", b"plain".to_vec()),
                    "status {status}"
                );
            }
        }

        #[tokio::test]
        async fn a_converted_save_that_isnt_one_file_is_fetched_plain() {
            for body in [&b"PK\x03\x04zipped"[..], &b""[..]] {
                let server = MockServer::start().await;
                romm_5_5(&server).await;
                converted(
                    &server,
                    GBA_CORE,
                    ResponseTemplate::new(200).set_body_bytes(body.to_vec()),
                )
                .await;
                plain(&server, b"plain", 1).await;
                let bytes = other_save_bytes(&client(&server), "dev", "gba", GBA_CORE, 8)
                    .await
                    .unwrap();
                assert_eq!(bytes, adapt_other_save("gba", b"plain".to_vec()));
            }
        }

        #[tokio::test]
        async fn platforms_romm_doesnt_convert_are_fetched_plain() {
            let card = vec![7; PS1_CARD_BYTES];
            for (platform, core) in [("psx", "mednafen_psx_hw"), ("snes", "snes9x")] {
                let server = MockServer::start().await;
                romm_5_5(&server).await;
                plain(&server, &card, 1).await;
                let bytes = other_save_bytes(&client(&server), "dev", platform, core, 8)
                    .await
                    .unwrap();
                assert_eq!(bytes, adapt_other_save(platform, card.clone()));
            }
        }

        #[tokio::test]
        async fn a_heartbeat_out_of_reach_means_a_plain_download() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/api/heartbeat"))
                .respond_with(ResponseTemplate::new(500))
                .mount(&server)
                .await;
            plain(&server, b"plain", 1).await;
            let bytes = other_save_bytes(&client(&server), "dev", "gba", GBA_CORE, 8)
                .await
                .unwrap();
            assert_eq!(bytes, adapt_other_save("gba", b"plain".to_vec()));
        }

        #[tokio::test]
        async fn a_save_gone_from_romm_is_not_converted_or_fetched_plain() {
            let server = MockServer::start().await;
            romm_5_5(&server).await;
            converted(&server, GBA_CORE, ResponseTemplate::new(404)).await;
            plain(&server, b"plain", 0).await;
            let result = other_save_bytes(&client(&server), "dev", "gba", GBA_CORE, 8).await;
            assert!(matches!(result, Err(Error::Status(404))));
        }
    }

    mod states {
        use super::super::*;
        use crate::romm::client::tests::base_of;
        use crate::store::{StateRecord, Store};
        use serde_json::json;
        use std::sync::Mutex;
        use wiremock::matchers::{method, path, query_param};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        fn game(dir: &Path) -> GameSaves {
            GameSaves {
                rom_id: 5,
                dir: dir.to_path_buf(),
                title: "Zelda".into(),
                emulator: "snes9x".into(),
                save_file: SRAM_FILE.into(),
                save_emulator: "snes9x".into(),
                patched: false,
                playthrough: None,
                variant: None,
                states_core: None,
                state_base: "Zelda".into(),
                channel_file_id: None,
                platform_slug: String::new(),
                channel_file_name: None,
            }
        }

        fn state_json(id: i64, name: &str, updated: &str) -> serde_json::Value {
            json!({"id": id, "rom_id": 5, "file_name": name, "updated_at": updated, "emulator": "snes9x"})
        }

        async fn remote(server: &MockServer, states: serde_json::Value) {
            Mock::given(method("GET"))
                .and(path("/api/states"))
                .and(query_param("rom_id", "5"))
                .respond_with(ResponseTemplate::new(200).set_body_json(states))
                .mount(server)
                .await;
        }

        fn client(server: &MockServer) -> Client {
            Client::new(base_of(server, "/")).with_token("t".into())
        }

        fn store() -> Mutex<Store> {
            Mutex::new(Store::open_in_memory().unwrap())
        }

        #[tokio::test]
        async fn uploads_new_local_state_once() {
            let server = MockServer::start().await;
            remote(&server, json!([])).await;
            Mock::given(method("POST"))
                .and(path("/api/states"))
                .and(query_param("emulator", "snes9x"))
                .respond_with(ResponseTemplate::new(200).set_body_json(state_json(
                    3,
                    "slot-1.snes9x.1-63.state",
                    "2026-09-26T10:00:00+00:00",
                )))
                .expect(1)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("slot-1.state"), b"S1").unwrap();
            let store = store();
            let report = sync_states(&client(&server), &store, &game(dir.path()), None)
                .await
                .unwrap();
            assert_eq!(
                report,
                StateReport {
                    uploaded: 1,
                    downloaded: 0
                }
            );
            let record = store.lock().unwrap().state_record(5, "slot-1").unwrap();
            assert_eq!(record.remote_id, Some(3));
            assert_eq!(record.local_md5, md5_hex(b"S1"));
        }

        #[tokio::test]
        async fn unchanged_states_do_nothing() {
            let server = MockServer::start().await;
            remote(
                &server,
                json!([state_json(3, "slot-1.snes9x.1-63.state", "t1")]),
            )
            .await;
            Mock::given(method("POST"))
                .and(path("/api/states"))
                .respond_with(ResponseTemplate::new(500))
                .expect(0)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("slot-1.state"), b"S1").unwrap();
            let store = store();
            store.lock().unwrap().set_state_record(
                5,
                "slot-1",
                &StateRecord {
                    local_md5: md5_hex(b"S1"),
                    remote_id: Some(3),
                    remote_updated_at: Some("t1".into()),
                },
            );
            let report = sync_states(&client(&server), &store, &game(dir.path()), None)
                .await
                .unwrap();
            assert_eq!(report, StateReport::default());
        }

        #[tokio::test]
        async fn downloads_newer_remote_state() {
            let server = MockServer::start().await;
            remote(
                &server,
                json!([state_json(4, "slot-2.snes9x.1-63.state", "t2")]),
            )
            .await;
            Mock::given(method("GET"))
                .and(path("/api/states/4/content"))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(b"REMOTE".to_vec()))
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let store = store();
            let report = sync_states(&client(&server), &store, &game(dir.path()), None)
                .await
                .unwrap();
            assert_eq!(report.downloaded, 1);
            assert_eq!(
                std::fs::read(dir.path().join("slot-2.state")).unwrap(),
                b"REMOTE"
            );
        }

        #[tokio::test]
        async fn sync_downloads_another_cores_state_into_its_folder() {
            let server = MockServer::start().await;
            remote(
                &server,
                json!([named(
                    4,
                    "slot-2.swanstation.1-63.state",
                    "t2",
                    Some("swanstation")
                )]),
            )
            .await;
            Mock::given(method("GET"))
                .and(path("/api/states/4/content"))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(b"REMOTE".to_vec()))
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let other = GameSaves {
                emulator: "swanstation".into(),
                states_core: Some("swanstation".into()),
                ..game(dir.path())
            };
            let report = sync_states(&client(&server), &store(), &other, None)
                .await
                .unwrap();
            assert_eq!(report.downloaded, 1);
            assert_eq!(
                std::fs::read(dir.path().join("swanstation").join("slot-2.state")).unwrap(),
                b"REMOTE"
            );
            assert!(!dir.path().join("slot-2.state").exists());
        }

        #[tokio::test]
        async fn a_state_travels_with_its_picture() {
            use wiremock::matchers::body_string_contains;
            let server = MockServer::start().await;
            remote(&server, json!([])).await;
            Mock::given(method("POST"))
                .and(path("/api/states"))
                .and(body_string_contains(
                    "name=\"screenshotFile\"; filename=\"slot-1.png\"",
                ))
                .and(body_string_contains("PICTURE"))
                .respond_with(ResponseTemplate::new(200).set_body_json(state_json(
                    3,
                    "slot-1.snes9x.1-63.state",
                    "t1",
                )))
                .expect(1)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("slot-1.state"), b"S1").unwrap();
            std::fs::write(dir.path().join("slot-1.png"), b"PICTURE").unwrap();
            sync_states(&client(&server), &store(), &game(dir.path()), None)
                .await
                .unwrap();
        }

        #[tokio::test]
        async fn a_downloaded_state_brings_its_picture_or_drops_a_stale_one() {
            let server = MockServer::start().await;
            let mut with_picture = state_json(4, "slot-2.snes9x.1-63.state", "t2");
            with_picture["screenshot"] = json!({"id": 9});
            remote(
                &server,
                json!([
                    with_picture,
                    state_json(6, "slot-3.snes9x.1-63.state", "t3")
                ]),
            )
            .await;
            for (id, body) in [(4, "REMOTE2"), (6, "REMOTE3")] {
                Mock::given(method("GET"))
                    .and(path(format!("/api/states/{id}/content")))
                    .respond_with(
                        ResponseTemplate::new(200).set_body_bytes(body.as_bytes().to_vec()),
                    )
                    .mount(&server)
                    .await;
            }
            Mock::given(method("GET"))
                .and(path("/api/screenshots/9/content"))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(b"PNG".to_vec()))
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("slot-3.png"), b"OLD").unwrap();
            sync_states(&client(&server), &store(), &game(dir.path()), None)
                .await
                .unwrap();
            assert_eq!(
                std::fs::read(dir.path().join("slot-2.png")).unwrap(),
                b"PNG"
            );
            assert!(
                !dir.path().join("slot-3.png").exists(),
                "a picture of an older state would show the wrong moment"
            );
        }

        fn deleted_here(updated: &str) -> StateRecord {
            StateRecord {
                local_md5: DELETED.into(),
                remote_id: Some(3),
                remote_updated_at: Some(updated.into()),
            }
        }

        #[tokio::test]
        async fn a_state_deleted_here_is_deleted_on_romm() {
            use wiremock::matchers::body_string_contains;
            let server = MockServer::start().await;
            remote(
                &server,
                json!([state_json(3, "slot-1.snes9x.1-63.state", "t1")]),
            )
            .await;
            Mock::given(method("POST"))
                .and(path("/api/states/delete"))
                .and(body_string_contains("[3]"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!([3])))
                .expect(1)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let store = store();
            store
                .lock()
                .unwrap()
                .set_state_record(5, "slot-1", &deleted_here("t1"));
            let report = sync_states(&client(&server), &store, &game(dir.path()), None)
                .await
                .unwrap();
            assert_eq!(report, StateReport::default());
            assert!(!dir.path().join("slot-1.state").exists());
            assert!(store.lock().unwrap().state_record(5, "slot-1").is_none());
        }

        #[tokio::test]
        async fn a_state_saved_elsewhere_since_deleting_here_comes_down() {
            let server = MockServer::start().await;
            remote(
                &server,
                json!([state_json(3, "slot-1.snes9x.1-63.state", "t2")]),
            )
            .await;
            Mock::given(method("GET"))
                .and(path("/api/states/3/content"))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(b"NEWER".to_vec()))
                .mount(&server)
                .await;
            Mock::given(method("POST"))
                .and(path("/api/states/delete"))
                .respond_with(ResponseTemplate::new(200))
                .expect(0)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let store = store();
            store
                .lock()
                .unwrap()
                .set_state_record(5, "slot-1", &deleted_here("t1"));
            let report = sync_states(&client(&server), &store, &game(dir.path()), None)
                .await
                .unwrap();
            assert_eq!(report.downloaded, 1);
            assert_eq!(
                std::fs::read(dir.path().join("slot-1.state")).unwrap(),
                b"NEWER"
            );
        }

        #[tokio::test]
        async fn a_state_deleted_here_and_gone_from_romm_is_forgotten() {
            let server = MockServer::start().await;
            remote(&server, json!([])).await;
            let dir = tempfile::tempdir().unwrap();
            let store = store();
            store
                .lock()
                .unwrap()
                .set_state_record(5, "slot-1", &deleted_here("t1"));
            sync_states(&client(&server), &store, &game(dir.path()), None)
                .await
                .unwrap();
            assert!(store.lock().unwrap().state_record(5, "slot-1").is_none());
        }

        fn named(id: i64, name: &str, updated: &str, emulator: Option<&str>) -> serde_json::Value {
            json!({"id": id, "rom_id": 5, "file_name": name, "updated_at": updated, "emulator": emulator})
        }

        async fn content(server: &MockServer, id: i64, bytes: &[u8]) {
            Mock::given(method("GET"))
                .and(path(format!("/api/states/{id}/content")))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes.to_vec()))
                .mount(server)
                .await;
        }

        /// Matches a state uploaded as `<before><23 characters of time><after>`.
        fn uploaded_as(
            before: &'static str,
            after: &'static str,
        ) -> impl Fn(&wiremock::Request) -> bool + Send + Sync + 'static {
            move |request| {
                let body = String::from_utf8_lossy(&request.body);
                let Some((_, rest)) = body.split_once("name=\"stateFile\"; filename=\"") else {
                    return false;
                };
                let name = rest.split('"').next().unwrap_or_default();
                name.starts_with(before)
                    && name.ends_with(after)
                    && name.chars().count() == before.chars().count() + 23 + after.chars().count()
            }
        }

        fn no_downloads() -> Mock {
            Mock::given(method("GET"))
                .and(wiremock::matchers::path_regex(r"^/api/states/\d+/content$"))
                .respond_with(ResponseTemplate::new(200))
                .expect(0)
        }

        #[tokio::test]
        async fn a_new_state_uploads_under_the_shared_name() {
            let server = MockServer::start().await;
            remote(&server, json!([])).await;
            for (after, id) in [("].state0", 3), ("].state.auto", 4)] {
                Mock::given(method("POST"))
                    .and(path("/api/states"))
                    .and(query_param("emulator", "snes9x"))
                    .and(query_param("core", "snes9x"))
                    .and(uploaded_as("Zelda [", after))
                    .respond_with(
                        ResponseTemplate::new(200).set_body_json(state_json(id, "n", "t")),
                    )
                    .expect(1)
                    .mount(&server)
                    .await;
            }
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("slot-1.state"), b"S1").unwrap();
            std::fs::write(dir.path().join("auto.state"), b"A").unwrap();
            let report = sync_states(&client(&server), &store(), &game(dir.path()), None)
                .await
                .unwrap();
            assert_eq!(report.uploaded, 2);
        }

        #[tokio::test]
        async fn argosy_and_web_player_states_come_down_into_their_slots() {
            let server = MockServer::start().await;
            let snes = Some("snes9x");
            remote(
                &server,
                json!([
                    named(4, "Zelda [2026-11-06_00-14-31].state.auto", "t", snes),
                    named(5, "Zelda [2026-10-23 13-29-53-473].state", "t", snes),
                    named(6, "Zelda [2026-11-06_00-14-31].autosave.state2", "t", snes),
                ]),
            )
            .await;
            for (id, bytes) in [(4, b"AUTO"), (5, b"WEB1"), (6, b"ARG3")] {
                content(&server, id, bytes).await;
            }
            let dir = tempfile::tempdir().unwrap();
            let report = sync_states(&client(&server), &store(), &game(dir.path()), None)
                .await
                .unwrap();
            assert_eq!(report.downloaded, 3);
            for (file, bytes) in [
                ("auto.state", b"AUTO"),
                ("slot-1.state", b"WEB1"),
                ("slot-3.state", b"ARG3"),
            ] {
                assert_eq!(std::fs::read(dir.path().join(file)).unwrap(), bytes);
            }
        }

        #[tokio::test]
        async fn another_cores_or_unknown_cores_state_stays_on_romm() {
            let server = MockServer::start().await;
            remote(
                &server,
                json!([
                    named(4, "Zelda [2026-11-06_00-14-31].state0", "t", Some("mgba")),
                    named(5, "Zelda [2026-11-06_00-14-31].state1", "t", None),
                ]),
            )
            .await;
            no_downloads().mount(&server).await;
            let dir = tempfile::tempdir().unwrap();
            let report = sync_states(&client(&server), &store(), &game(dir.path()), None)
                .await
                .unwrap();
            assert_eq!(report, StateReport::default());
        }

        #[tokio::test]
        async fn the_newest_state_in_a_slot_wins_by_the_time_in_its_name() {
            let server = MockServer::start().await;
            let snes = Some("snes9x");
            remote(
                &server,
                json!([
                    named(
                        7,
                        "Zelda [2026-11-06_09-00-00].state0",
                        "2026-11-06T09:00:00Z",
                        snes
                    ),
                    named(
                        8,
                        "Zelda [2026-11-05_09-00-00].state0",
                        "2026-11-07T00:00:00Z",
                        snes
                    ),
                ]),
            )
            .await;
            content(&server, 7, b"SEVEN").await;
            content(&server, 8, b"EIGHT").await;
            let dir = tempfile::tempdir().unwrap();
            let store = store();
            sync_states(&client(&server), &store, &game(dir.path()), None)
                .await
                .unwrap();
            assert_eq!(
                std::fs::read(dir.path().join("slot-1.state")).unwrap(),
                b"SEVEN"
            );
            let record = store.lock().unwrap().state_record(5, "slot-1").unwrap();
            assert_eq!(record.remote_id, Some(7));
        }

        #[tokio::test]
        async fn other_playthroughs_and_slots_past_five_stay_on_romm() {
            let server = MockServer::start().await;
            let snes = Some("snes9x");
            remote(
                &server,
                json!([
                    named(4, "Zelda [2026-11-06_00-14-31].challenge.state0", "t", snes),
                    named(5, "Zelda [2026-11-06_00-14-31].state7", "t", snes),
                ]),
            )
            .await;
            no_downloads().mount(&server).await;
            let dir = tempfile::tempdir().unwrap();
            let report = sync_states(&client(&server), &store(), &game(dir.path()), None)
                .await
                .unwrap();
            assert_eq!(report, StateReport::default());
        }

        #[tokio::test]
        async fn a_variants_states_keep_to_that_file() {
            let server = MockServer::start().await;
            let snes = Some("snes9x");
            remote(
                &server,
                json!([
                    named(4, "Zelda [2026-11-06_00-14-31].state1", "t", snes),
                    named(5, "slot-2.snes9x.1-63.state", "t", snes),
                    named(6, "Zelda [2026-11-06_00-14-31].Disc 2.state2", "t", snes),
                    named(7, "Disc-2-slot-4.snes9x.1-63.state", "t", snes),
                ]),
            )
            .await;
            content(&server, 6, b"DISC2-3").await;
            content(&server, 7, b"DISC2-4").await;
            Mock::given(method("POST"))
                .and(path("/api/states"))
                .and(uploaded_as("Zelda [", "].Disc 2.state0"))
                .respond_with(ResponseTemplate::new(200).set_body_json(state_json(9, "n", "t")))
                .expect(1)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let disc = GameSaves {
                variant: Some("Disc 2".into()),
                ..game(dir.path())
            };
            std::fs::create_dir_all(disc.states_dir()).unwrap();
            std::fs::write(disc.states_dir().join("slot-1.state"), b"D1").unwrap();
            let report = sync_states(&client(&server), &store(), &disc, None)
                .await
                .unwrap();
            assert_eq!(
                report,
                StateReport {
                    uploaded: 1,
                    downloaded: 2
                }
            );
            assert!(!disc.states_dir().join("slot-2.state").exists());
            assert_eq!(
                std::fs::read(disc.states_dir().join("slot-4.state")).unwrap(),
                b"DISC2-4"
            );

            let main = tempfile::tempdir().unwrap();
            let server = MockServer::start().await;
            remote(
                &server,
                json!([
                    named(6, "Zelda [2026-11-06_00-14-31].Disc 2.state2", "t", snes),
                    named(7, "Disc-2-slot-4.snes9x.1-63.state", "t", snes),
                ]),
            )
            .await;
            no_downloads().mount(&server).await;
            let report = sync_states(&client(&server), &store(), &game(main.path()), None)
                .await
                .unwrap();
            assert_eq!(report, StateReport::default());
        }

        #[tokio::test]
        async fn a_variant_with_brackets_keeps_to_that_file() {
            let snes = Some("snes9x");
            let theirs = "Zelda [2026-11-06_00-14-31].Game (Disc 2) -!-.state0";
            let server = MockServer::start().await;
            remote(&server, json!([named(6, theirs, "t", snes)])).await;
            no_downloads().mount(&server).await;
            let main = tempfile::tempdir().unwrap();
            let report = sync_states(&client(&server), &store(), &game(main.path()), None)
                .await
                .unwrap();
            assert_eq!(report, StateReport::default());

            let server = MockServer::start().await;
            remote(&server, json!([named(6, theirs, "t", snes)])).await;
            content(&server, 6, b"DISC2").await;
            let dir = tempfile::tempdir().unwrap();
            let disc = GameSaves {
                variant: Some("Game (Disc 2) [!]".into()),
                ..game(dir.path())
            };
            let report = sync_states(&client(&server), &store(), &disc, None)
                .await
                .unwrap();
            assert_eq!(report.downloaded, 1);
        }

        #[tokio::test]
        async fn a_linked_state_another_core_wrote_is_left_alone() {
            let server = MockServer::start().await;
            remote(
                &server,
                json!([named(
                    3,
                    "Zelda [2026-11-01_00-00-00].state0",
                    "t1",
                    Some("bsnes")
                )]),
            )
            .await;
            expect(&server, "PUT", "/api/states/3", 200, 0).await;
            expect(&server, "POST", "/api/states", 200, 1).await;
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("slot-1.state"), b"AFTER").unwrap();
            let store = store();
            linked(&store, "t1");
            let report = sync_states(&client(&server), &store, &game(dir.path()), None)
                .await
                .unwrap();
            assert_eq!(report.uploaded, 1);
        }

        #[tokio::test]
        async fn a_state_from_another_core_version_comes_down() {
            let server = MockServer::start().await;
            remote(
                &server,
                json!([state_json(4, "slot-2.snes9x.1-62.state", "t2")]),
            )
            .await;
            content(&server, 4, b"OLDER CORE").await;
            let dir = tempfile::tempdir().unwrap();
            sync_states(&client(&server), &store(), &game(dir.path()), None)
                .await
                .unwrap();
            assert_eq!(
                std::fs::read(dir.path().join("slot-2.state")).unwrap(),
                b"OLDER CORE"
            );
        }

        fn linked(store: &Mutex<Store>, updated: &str) {
            store.lock().unwrap().set_state_record(
                5,
                "slot-1",
                &StateRecord {
                    local_md5: md5_hex(b"BEFORE"),
                    remote_id: Some(3),
                    remote_updated_at: Some(updated.into()),
                },
            );
        }

        async fn expect(server: &MockServer, verb: &str, at: &str, status: u16, times: u64) {
            Mock::given(method(verb))
                .and(path(at))
                .respond_with(ResponseTemplate::new(status).set_body_json(state_json(3, "n", "t2")))
                .expect(times)
                .mount(server)
                .await;
        }

        #[tokio::test]
        async fn a_linked_state_is_replaced_in_place_and_renamed() {
            let server = MockServer::start().await;
            remote(
                &server,
                json!([state_json(3, "Zelda [2026-11-01_00-00-00].state0", "t1")]),
            )
            .await;
            expect(&server, "PUT", "/api/states/3", 200, 1).await;
            expect(&server, "PUT", "/api/states/3/file-name", 200, 1).await;
            expect(&server, "POST", "/api/states", 200, 0).await;
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("slot-1.state"), b"AFTER").unwrap();
            let store = store();
            linked(&store, "t1");
            let report = sync_states(&client(&server), &store, &game(dir.path()), None)
                .await
                .unwrap();
            assert_eq!(report.uploaded, 1);
        }

        #[tokio::test]
        async fn a_state_romm_cannot_rename_is_replaced_by_a_new_upload() {
            use wiremock::matchers::body_string_contains;
            let server = MockServer::start().await;
            remote(
                &server,
                json!([state_json(3, "slot-1.snes9x.1-63.state", "t1")]),
            )
            .await;
            expect(&server, "PUT", "/api/states/3", 200, 1).await;
            expect(&server, "PUT", "/api/states/3/file-name", 405, 1).await;
            Mock::given(method("POST"))
                .and(path("/api/states"))
                .and(uploaded_as("Zelda [", "].state0"))
                .respond_with(ResponseTemplate::new(200).set_body_json(state_json(9, "n", "t3")))
                .expect(1)
                .mount(&server)
                .await;
            Mock::given(method("POST"))
                .and(path("/api/states/delete"))
                .and(body_string_contains("[3]"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!([3])))
                .expect(1)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("slot-1.state"), b"AFTER").unwrap();
            let store = store();
            linked(&store, "t1");
            sync_states(&client(&server), &store, &game(dir.path()), None)
                .await
                .unwrap();
            let record = store.lock().unwrap().state_record(5, "slot-1").unwrap();
            assert_eq!(record.remote_id, Some(9));
        }

        #[tokio::test]
        async fn a_linked_state_gone_from_romm_uploads_anew() {
            let server = MockServer::start().await;
            remote(&server, json!([])).await;
            expect(&server, "PUT", "/api/states/3", 200, 0).await;
            expect(&server, "POST", "/api/states", 200, 1).await;
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("slot-1.state"), b"AFTER").unwrap();
            let store = store();
            linked(&store, "t1");
            let report = sync_states(&client(&server), &store, &game(dir.path()), None)
                .await
                .unwrap();
            assert_eq!(report.uploaded, 1);
        }

        #[test]
        fn deleting_a_state_backs_it_up_and_marks_it_for_romm() {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("slot-2.state"), b"S2").unwrap();
            std::fs::write(dir.path().join("slot-2.png"), b"PNG").unwrap();
            std::fs::write(dir.path().join("slot-3.state"), b"S3").unwrap();
            let store = store();
            store.lock().unwrap().set_state_record(
                5,
                "slot-2",
                &StateRecord {
                    local_md5: md5_hex(b"S2"),
                    remote_id: Some(3),
                    remote_updated_at: Some("t1".into()),
                },
            );
            delete_state(&store, &game(dir.path()), "slot-2").unwrap();
            assert!(!dir.path().join("slot-2.state").exists());
            assert!(!dir.path().join("slot-2.png").exists());
            let backed_up: Vec<_> = walkdir(dir.path().join("backup"));
            assert!(backed_up.iter().any(|p| p.ends_with("slot-2.state")));
            assert_eq!(
                store.lock().unwrap().state_record(5, "slot-2"),
                Some(deleted_here("t1"))
            );

            delete_state(&store, &game(dir.path()), "slot-3").unwrap();
            assert!(!dir.path().join("slot-3.state").exists());
            assert!(
                store.lock().unwrap().state_record(5, "slot-3").is_none(),
                "a state RomM never had needs nothing from it"
            );
        }

        fn walkdir(dir: PathBuf) -> Vec<PathBuf> {
            std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .flat_map(|e| {
                    if e.path().is_dir() {
                        walkdir(e.path())
                    } else {
                        vec![e.path()]
                    }
                })
                .collect()
        }

        #[tokio::test]
        async fn another_cores_old_states_are_ignored() {
            let server = MockServer::start().await;
            remote(
                &server,
                json!([named(5, "slot-3.bsnes.1-63.state", "t2", Some("bsnes"))]),
            )
            .await;
            no_downloads().mount(&server).await;
            let dir = tempfile::tempdir().unwrap();
            let report = sync_states(&client(&server), &store(), &game(dir.path()), None)
                .await
                .unwrap();
            assert_eq!(report, StateReport::default());
        }

        fn in_channel(mut state: serde_json::Value) -> serde_json::Value {
            state["channel_id"] = json!("0193a1c2-0000-7000-8000-000000000001");
            state
        }

        #[test]
        fn a_state_romm_named_is_ranked_by_when_it_changed() {
            let dir = tempfile::tempdir().unwrap();
            let game = game(dir.path());
            let mut romms = in_channel(state_json(
                3,
                "Zelda [2026-12-06_23-00-00-000].state",
                "2026-12-06T12:00:00+00:00",
            ));
            let ours = state_json(
                4,
                "Zelda [2026-12-06_13-00-00-000].state0",
                "2026-12-06T13:00:01+00:00",
            );
            let newest = |states: serde_json::Value| {
                let remote: Vec<crate::romm::types::RemoteState> =
                    serde_json::from_value(states).unwrap();
                game.server_state(&remote, "slot-1").map(|s| s.id)
            };
            assert_eq!(newest(json!([romms, ours])), Some(4));
            romms["updated_at"] = json!("2026-12-06T14:00:00+00:00");
            assert_eq!(newest(json!([romms, ours])), Some(3));
        }

        #[tokio::test]
        async fn saving_over_a_state_romm_holds_uploads_a_new_one() {
            let server = MockServer::start().await;
            remote(
                &server,
                json!([in_channel(state_json(
                    3,
                    "Zelda [2026-11-01_00-00-00].state0",
                    "t1"
                ))]),
            )
            .await;
            expect(&server, "PUT", "/api/states/3", 409, 1).await;
            expect(&server, "PUT", "/api/states/3/file-name", 200, 0).await;
            expect(&server, "POST", "/api/states/delete", 200, 0).await;
            Mock::given(method("POST"))
                .and(path("/api/states"))
                .respond_with(ResponseTemplate::new(200).set_body_json(state_json(9, "n", "t3")))
                .expect(1)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("slot-1.state"), b"AFTER").unwrap();
            let store = store();
            linked(&store, "t1");
            let report = sync_states(&client(&server), &store, &game(dir.path()), None)
                .await
                .unwrap();
            assert_eq!(report.uploaded, 1);
            let record = store.lock().unwrap().state_record(5, "slot-1").unwrap();
            assert_eq!(record.remote_id, Some(9));
        }

        fn written_at(file: &Path, iso: &str) {
            let ms = crate::sync::parse_iso(iso).unwrap();
            let at = UNIX_EPOCH + std::time::Duration::from_millis(u64::try_from(ms).unwrap());
            std::fs::File::options()
                .write(true)
                .open(file)
                .unwrap()
                .set_modified(at)
                .unwrap();
        }

        #[tokio::test]
        async fn a_state_saved_over_romms_stays_ahead_of_it_when_this_clock_is_behind() {
            use wiremock::matchers::body_string_contains;
            const UPLOADED: &str = "Zelda [2026-12-06_12-00-05-001].state0";
            let server = MockServer::start().await;
            let held = in_channel(state_json(
                3,
                "Zelda [2026-12-06_13-00-00-000].state",
                "2026-12-06T12:00:05+00:00",
            ));
            remote(&server, json!([held])).await;
            expect(&server, "PUT", "/api/states/3", 409, 1).await;
            Mock::given(method("POST"))
                .and(path("/api/states"))
                .and(body_string_contains(format!("filename=\"{UPLOADED}\"")))
                .respond_with(ResponseTemplate::new(200).set_body_json(state_json(
                    9,
                    UPLOADED,
                    "2026-12-06T12:00:06+00:00",
                )))
                .expect(1)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("slot-1.state");
            std::fs::write(&file, b"AFTER").unwrap();
            written_at(&file, "2026-12-06T12:00:00+00:00");
            let store = store();
            linked(&store, "2026-12-06T12:00:05+00:00");
            let game = game(dir.path());
            sync_states(&client(&server), &store, &game, None)
                .await
                .unwrap();
            let after: Vec<crate::romm::types::RemoteState> = serde_json::from_value(json!([
                held,
                state_json(9, UPLOADED, "2026-12-06T12:00:06+00:00")
            ]))
            .unwrap();
            assert_eq!(game.server_state(&after, "slot-1").map(|s| s.id), Some(9));
        }

        #[tokio::test]
        async fn a_state_romm_holds_stays_deleted_here() {
            let server = MockServer::start().await;
            remote(
                &server,
                json!([in_channel(state_json(3, "slot-1.snes9x.1-63.state", "t1"))]),
            )
            .await;
            expect(&server, "POST", "/api/states/delete", 409, 1).await;
            expect(&server, "POST", "/api/states", 200, 1).await;
            no_downloads().mount(&server).await;
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("slot-2.state"), b"S2").unwrap();
            let store = store();
            store
                .lock()
                .unwrap()
                .set_state_record(5, "slot-1", &deleted_here("t1"));
            let report = sync_states(&client(&server), &store, &game(dir.path()), None)
                .await
                .unwrap();
            assert_eq!(report.uploaded, 1, "the other slots still sync");
            assert!(!dir.path().join("slot-1.state").exists());
            assert_eq!(
                store.lock().unwrap().state_record(5, "slot-1"),
                Some(deleted_here("t1"))
            );
        }

        fn from_device(mut state: serde_json::Value, device: &str) -> serde_json::Value {
            state["origin_device_id"] = json!(device);
            state
        }

        /// Slot 1 on RomM: the web player's held state 3 is the newest, beside this device's
        /// older uploads 4 and 5 and an older state 6 RomM also holds.
        fn superseded_beside_held() -> Vec<serde_json::Value> {
            vec![
                from_device(
                    state_json(4, "Zelda [2026-12-01_00-00-00-000].state0", "t"),
                    "dev",
                ),
                from_device(
                    state_json(5, "Zelda [2026-12-02_00-00-00-000].state0", "t"),
                    "dev",
                ),
                from_device(
                    in_channel(state_json(
                        6,
                        "Zelda [2026-12-03_00-00-00-000].state",
                        "2026-12-03T00:00:00+00:00",
                    )),
                    "dev",
                ),
                from_device(
                    in_channel(state_json(
                        3,
                        "Zelda [2026-12-06_00-00-00-000].state",
                        "2026-12-06T00:00:00+00:00",
                    )),
                    "dev",
                ),
            ]
        }

        async fn deletes(server: &MockServer, status: u16) {
            Mock::given(method("POST"))
                .and(path("/api/states/delete"))
                .respond_with(ResponseTemplate::new(status).set_body_json(json!([])))
                .mount(server)
                .await;
        }

        async fn deleted(server: &MockServer) -> Vec<serde_json::Value> {
            server
                .received_requests()
                .await
                .unwrap()
                .into_iter()
                .filter(|r| r.url.path() == "/api/states/delete")
                .map(|r| r.body_json().unwrap())
                .collect()
        }

        /// This computer saved over state 3 since it last synced, so RomM, which holds 3,
        /// gets a new state 9 beside it.
        async fn saved_over_held(server: &MockServer, dir: &Path, store: &Mutex<Store>) {
            expect(server, "PUT", "/api/states/3", 409, 1).await;
            Mock::given(method("POST"))
                .and(path("/api/states"))
                .respond_with(ResponseTemplate::new(201).set_body_json(state_json(9, "n", "t3")))
                .expect(1)
                .mount(server)
                .await;
            std::fs::write(dir.join("slot-1.state"), b"AFTER").unwrap();
            linked(store, "2026-12-06T00:00:00+00:00");
        }

        #[tokio::test]
        async fn this_devices_superseded_states_are_removed_once_it_saves_the_slot() {
            let server = MockServer::start().await;
            remote(&server, json!(superseded_beside_held())).await;
            deletes(&server, 200).await;
            no_downloads().mount(&server).await;
            let dir = tempfile::tempdir().unwrap();
            let store = store();
            saved_over_held(&server, dir.path(), &store).await;
            let report = sync_states(&client(&server), &store, &game(dir.path()), Some("dev"))
                .await
                .unwrap();
            assert_eq!(report.uploaded, 1);
            assert_eq!(deleted(&server).await, vec![json!({"states": [4, 5]})]);
        }

        #[tokio::test]
        async fn other_devices_and_unknown_devices_states_stay_on_romm() {
            let server = MockServer::start().await;
            let mut states = superseded_beside_held();
            states[1] = from_device(states[1].clone(), "other");
            states[2] = state_json(7, "Zelda [2026-12-02_12-00-00-000].state0", "t");
            remote(&server, json!(states)).await;
            deletes(&server, 200).await;
            let dir = tempfile::tempdir().unwrap();
            let store = store();
            saved_over_held(&server, dir.path(), &store).await;
            sync_states(&client(&server), &store, &game(dir.path()), Some("dev"))
                .await
                .unwrap();
            assert_eq!(deleted(&server).await, vec![json!({"states": [4]})]);
        }

        #[tokio::test]
        async fn a_failed_clean_up_still_syncs() {
            let server = MockServer::start().await;
            remote(&server, json!(superseded_beside_held())).await;
            deletes(&server, 500).await;
            let dir = tempfile::tempdir().unwrap();
            let store = store();
            saved_over_held(&server, dir.path(), &store).await;
            let report = sync_states(&client(&server), &store, &game(dir.path()), Some("dev"))
                .await
                .unwrap();
            assert_eq!(report.uploaded, 1);
            assert_eq!(deleted(&server).await, vec![json!({"states": [4, 5]})]);
            let record = store.lock().unwrap().state_record(5, "slot-1").unwrap();
            assert_eq!(record.remote_id, Some(9));
        }

        #[tokio::test]
        async fn without_a_device_no_state_is_removed() {
            let server = MockServer::start().await;
            remote(&server, json!(superseded_beside_held())).await;
            deletes(&server, 200).await;
            let dir = tempfile::tempdir().unwrap();
            let store = store();
            saved_over_held(&server, dir.path(), &store).await;
            sync_states(&client(&server), &store, &game(dir.path()), None)
                .await
                .unwrap();
            assert!(deleted(&server).await.is_empty());
        }

        /// Slot 1 on RomM: this device's 4 and 5 beside another device's 8, which ranks
        /// newest, perhaps only because that device's clock runs ahead.
        fn behind_another_devices() -> serde_json::Value {
            json!([
                from_device(
                    state_json(5, "Zelda [2026-11-30_00-00-00-000].state0", "t"),
                    "dev"
                ),
                from_device(
                    state_json(4, "Zelda [2026-12-01_00-00-00-000].state0", "t"),
                    "dev"
                ),
                from_device(
                    state_json(
                        8,
                        "Zelda [2026-12-05_00-00-00-000].state0",
                        "2026-12-05T00:00:00+00:00"
                    ),
                    "other"
                ),
            ])
        }

        fn linked_to_4(store: &Mutex<Store>) {
            store.lock().unwrap().set_state_record(
                5,
                "slot-1",
                &StateRecord {
                    local_md5: md5_hex(b"BEFORE"),
                    remote_id: Some(4),
                    remote_updated_at: Some("t".into()),
                },
            );
        }

        #[tokio::test]
        async fn a_slot_brought_down_from_romm_removes_nothing() {
            let server = MockServer::start().await;
            remote(&server, behind_another_devices()).await;
            content(&server, 8, b"OTHER").await;
            deletes(&server, 200).await;
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("slot-1.state"), b"BEFORE").unwrap();
            let store = store();
            linked_to_4(&store);
            let report = sync_states(&client(&server), &store, &game(dir.path()), Some("dev"))
                .await
                .unwrap();
            assert_eq!(report.downloaded, 1);
            assert!(deleted(&server).await.is_empty());
        }

        #[tokio::test]
        async fn a_slot_already_equal_to_romms_removes_nothing() {
            let server = MockServer::start().await;
            let mut states = behind_another_devices();
            states[2]["content_hash"] = json!(md5_hex(b"BEFORE"));
            remote(&server, states).await;
            no_downloads().mount(&server).await;
            deletes(&server, 200).await;
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("slot-1.state"), b"BEFORE").unwrap();
            let store = store();
            linked_to_4(&store);
            let report = sync_states(&client(&server), &store, &game(dir.path()), Some("dev"))
                .await
                .unwrap();
            assert_eq!(report, StateReport::default());
            assert!(deleted(&server).await.is_empty());
        }

        #[tokio::test]
        async fn the_state_this_device_just_saved_over_stays_on_romm() {
            let server = MockServer::start().await;
            remote(&server, behind_another_devices()).await;
            content(&server, 8, b"OTHER").await;
            Mock::given(method("PUT"))
                .and(path("/api/states/4"))
                .respond_with(ResponseTemplate::new(200).set_body_json(state_json(4, "n", "t2")))
                .expect(1)
                .mount(&server)
                .await;
            Mock::given(method("PUT"))
                .and(path("/api/states/4/file-name"))
                .respond_with(ResponseTemplate::new(200).set_body_json(state_json(4, "n", "t2")))
                .expect(1)
                .mount(&server)
                .await;
            expect(&server, "POST", "/api/states", 200, 0).await;
            deletes(&server, 200).await;
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("slot-1.state"), b"AFTER").unwrap();
            let store = store();
            linked_to_4(&store);
            let report = sync_states(&client(&server), &store, &game(dir.path()), Some("dev"))
                .await
                .unwrap();
            assert_eq!(report.uploaded, 1);
            assert_eq!(deleted(&server).await, vec![json!({"states": [5]})]);
        }

        /// Newer than any file written in a test, so that only the content can tell them apart.
        const LATER: &str = "2099-01-01T00:00:00+00:00";

        async fn a_state_also_here(server: &MockServer, hash: Option<&str>) {
            let mut state = state_json(3, "Zelda [2026-11-01_00-00-00].state0", LATER);
            if let Some(hash) = hash {
                state["content_hash"] = json!(hash);
            }
            remote(server, json!([state])).await;
        }

        #[tokio::test]
        async fn a_state_equal_to_romms_is_left_alone() {
            let server = MockServer::start().await;
            a_state_also_here(&server, Some(&md5_hex(b"S1"))).await;
            no_downloads().mount(&server).await;
            expect(&server, "POST", "/api/states", 200, 0).await;
            expect(&server, "PUT", "/api/states/3", 200, 0).await;
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("slot-1.state"), b"S1").unwrap();
            let store = store();
            let report = sync_states(&client(&server), &store, &game(dir.path()), None)
                .await
                .unwrap();
            assert_eq!(report, StateReport::default());
            assert_eq!(
                store.lock().unwrap().state_record(5, "slot-1"),
                Some(StateRecord {
                    local_md5: md5_hex(b"S1"),
                    remote_id: Some(3),
                    remote_updated_at: Some(LATER.into()),
                })
            );
        }

        #[tokio::test]
        async fn a_zipped_state_equal_to_romms_is_left_alone() {
            let local = super::zipped(&[("a.sav", b"A"), ("b.sav", b"B")]);
            let repacked = super::zipped(&[("b.sav", b"B"), ("a.sav", b"A")]);
            assert_ne!(md5_hex(&local), md5_hex(&repacked));
            let server = MockServer::start().await;
            a_state_also_here(&server, Some(&content_hash(&repacked))).await;
            no_downloads().mount(&server).await;
            expect(&server, "POST", "/api/states", 200, 0).await;
            expect(&server, "PUT", "/api/states/3", 200, 0).await;
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("slot-1.state"), &local).unwrap();
            let store = store();
            let report = sync_states(&client(&server), &store, &game(dir.path()), None)
                .await
                .unwrap();
            assert_eq!(report, StateReport::default());
            assert_eq!(
                store.lock().unwrap().state_record(5, "slot-1"),
                Some(StateRecord {
                    local_md5: md5_hex(&local),
                    remote_id: Some(3),
                    remote_updated_at: Some(LATER.into()),
                })
            );
        }

        #[tokio::test]
        async fn a_state_without_a_hash_syncs_by_time_as_before() {
            let server = MockServer::start().await;
            a_state_also_here(&server, None).await;
            content(&server, 3, b"S1").await;
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("slot-1.state"), b"S1").unwrap();
            let report = sync_states(&client(&server), &store(), &game(dir.path()), None)
                .await
                .unwrap();
            assert_eq!(report.downloaded, 1);
        }

        #[tokio::test]
        async fn a_state_uploads_without_the_device_when_romm_forgot_it() {
            use wiremock::matchers::query_param_is_missing;
            let server = MockServer::start().await;
            remote(&server, json!([])).await;
            Mock::given(method("POST"))
                .and(path("/api/states"))
                .and(query_param("device_id", "dev"))
                .respond_with(ResponseTemplate::new(404))
                .expect(1)
                .mount(&server)
                .await;
            Mock::given(method("POST"))
                .and(path("/api/states"))
                .and(query_param_is_missing("device_id"))
                .respond_with(ResponseTemplate::new(201).set_body_json(state_json(9, "n", "t")))
                .expect(1)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("slot-1.state"), b"S1").unwrap();
            let report = sync_states(&client(&server), &store(), &game(dir.path()), Some("dev"))
                .await
                .unwrap();
            assert_eq!(report.uploaded, 1);
        }

        #[tokio::test]
        async fn a_state_updates_without_the_device_when_romm_forgot_it() {
            use wiremock::matchers::query_param_is_missing;
            let server = MockServer::start().await;
            remote(
                &server,
                json!([state_json(3, "Zelda [2026-11-01_00-00-00].state0", "t1")]),
            )
            .await;
            Mock::given(method("PUT"))
                .and(path("/api/states/3"))
                .and(query_param("device_id", "dev"))
                .respond_with(ResponseTemplate::new(404))
                .expect(1)
                .mount(&server)
                .await;
            Mock::given(method("PUT"))
                .and(path("/api/states/3"))
                .and(query_param_is_missing("device_id"))
                .respond_with(ResponseTemplate::new(200).set_body_json(state_json(3, "n", "t2")))
                .expect(1)
                .mount(&server)
                .await;
            expect(&server, "PUT", "/api/states/3/file-name", 200, 1).await;
            expect(&server, "POST", "/api/states", 200, 0).await;
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("slot-1.state"), b"AFTER").unwrap();
            let store = store();
            linked(&store, "t1");
            let report = sync_states(&client(&server), &store, &game(dir.path()), Some("dev"))
                .await
                .unwrap();
            assert_eq!(report.uploaded, 1);
        }

        #[tokio::test]
        async fn states_name_their_device() {
            let server = MockServer::start().await;
            remote(&server, json!([])).await;
            Mock::given(method("POST"))
                .and(path("/api/states"))
                .and(query_param("device_id", "dev"))
                .respond_with(ResponseTemplate::new(201).set_body_json(state_json(9, "n", "t")))
                .expect(1)
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("slot-1.state"), b"S1").unwrap();
            let report = sync_states(&client(&server), &store(), &game(dir.path()), Some("dev"))
                .await
                .unwrap();
            assert_eq!(report.uploaded, 1);
        }
    }

    #[test]
    fn finds_game_folders_with_save_files() {
        let dir = tempfile::tempdir().unwrap();
        for (name, file) in [
            ("7", Some("game.srm")),
            ("9", Some("slot-1.state")),
            ("11", None),
            ("junk", Some("game.srm")),
        ] {
            std::fs::create_dir_all(dir.path().join(name)).unwrap();
            if let Some(file) = file {
                std::fs::write(dir.path().join(name).join(file), b"x").unwrap();
            }
        }
        let mut ids = games_with_saves(dir.path());
        ids.sort();
        assert_eq!(ids, [7, 9]);
        assert!(games_with_saves(&dir.path().join("missing")).is_empty());
    }
}
