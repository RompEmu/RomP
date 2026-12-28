use crate::frontend::Frontend;
use anyhow::{ensure, Context};
use romp_libretro as lr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tracing::{info, warn};

const SRAM_CHECK: Duration = Duration::from_secs(2);

pub fn slot_file_name(slot: u8) -> String {
    if (1..=5).contains(&slot) {
        format!("slot-{slot}.state")
    } else {
        "auto.state".to_string()
    }
}

/// DOSBox Pure names its save after the file it is given, which for a game unpacked from a 7z
/// or a CD-only zip is the file inside, while RomP brings the save down under the archive's name.
pub fn hand_dos_save_over(save_dir: &Path, rom: &Path, effective: &Path) {
    let save = |path: &Path| {
        path.file_stem()
            .map(|stem| save_dir.join(format!("{}.pure.zip", stem.to_string_lossy())))
    };
    let (Some(from), Some(to)) = (save(rom), save(effective)) else {
        return;
    };
    if from == to || !from.exists() || to.exists() {
        return;
    }
    match std::fs::rename(&from, &to) {
        Ok(()) => info!(from = %from.display(), to = %to.display(), "DOS save moved"),
        Err(e) => warn!("move DOS save: {e}"),
    }
}

pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SramLayout {
    Fixed,
    Gba,
    GenesisPlusGx,
    PicoDrive,
}

impl SramLayout {
    pub fn for_game(core: &str, rom: &Path) -> Self {
        let ext = rom.extension().unwrap_or_default();
        match core {
            "mGBA" if ext.eq_ignore_ascii_case("gba") => Self::Gba,
            "Genesis Plus GX" => Self::GenesisPlusGx,
            "PicoDrive" => Self::PicoDrive,
            _ => Self::Fixed,
        }
    }

    fn accepts(self, len: usize, capacity: usize) -> bool {
        if len >= capacity {
            return len == capacity;
        }
        match self {
            Self::Gba => matches!(len, 512 | 8192 | 32768 | 65536),
            Self::GenesisPlusGx => len > 0 && capacity == 65536,
            Self::Fixed | Self::PicoDrive => false,
        }
    }

    // Genesis Plus GX omits trailing erased bytes. PicoDrive reports zero
    // length only when the entire save is zero. Other cores can temporarily
    // hide bytes that are still part of the save, e.g. mGBA detecting EEPROM.
    fn erased_tail(self, len: usize) -> Option<u8> {
        match self {
            Self::GenesisPlusGx => Some(0xff),
            Self::PicoDrive if len == 0 => Some(0),
            _ => None,
        }
    }
}

struct Sram {
    layout: SramLayout,
    baseline: Vec<u8>,
    file_len: usize,
}

impl Sram {
    fn updated(&self, region: &[u8]) -> Option<Self> {
        let erased = self.layout.erased_tail(region.len());
        if region.is_empty() && (erased.is_none() || self.file_len == 0) {
            return None;
        }
        let tail = self.baseline.get(region.len()..).unwrap_or_default();
        if self.baseline.starts_with(region)
            && erased.is_none_or(|byte| tail.iter().all(|&b| b == byte))
        {
            return None;
        }

        let capacity = self.baseline.len().max(region.len());
        let mut baseline = Vec::with_capacity(capacity);
        baseline.extend_from_slice(region);
        if let Some(byte) = erased {
            baseline.resize(capacity, byte);
        } else {
            baseline.extend_from_slice(tail);
        }
        Some(Self {
            layout: self.layout,
            baseline,
            // Cores expecting an exact size must be able to reload even the
            // first save if they temporarily expose a shorter region.
            file_len: match self.layout {
                SramLayout::Fixed | SramLayout::PicoDrive => capacity,
                SramLayout::GenesisPlusGx | SramLayout::Gba => self.file_len.max(region.len()),
            },
        })
    }

    fn file_bytes(&self) -> &[u8] {
        &self.baseline[..self.file_len]
    }
}

pub struct StateManager {
    save_dir: PathBuf,
    states_dir: PathBuf,
    last_saved_sram: Option<Sram>,
    last_check: Instant,
}

impl StateManager {
    pub fn new(save_dir: &Path, states_dir: &Path) -> Self {
        Self {
            save_dir: save_dir.to_path_buf(),
            states_dir: states_dir.to_path_buf(),
            last_saved_sram: None,
            last_check: Instant::now(),
        }
    }

    fn sram_path(&self) -> PathBuf {
        self.save_dir.join("game.srm")
    }

    pub fn load_initial_sram(
        &mut self,
        core: &mut lr::Core,
        frontend: &mut Frontend,
        layout: SramLayout,
    ) -> anyhow::Result<()> {
        let region = unsafe { core.memory_region(lr::RETRO_MEMORY_SAVE_RAM, frontend) };
        self.load_sram(region, layout)
    }

    fn load_sram(&mut self, region: Option<&mut [u8]>, layout: SramLayout) -> anyhow::Result<()> {
        let Some(region) = region.filter(|r| !r.is_empty()) else {
            // Some cores manage their own files. If save RAM appears later, only
            // allow a new save when there was no existing file to load.
            if !self.sram_path().try_exists().unwrap_or(true) {
                self.last_saved_sram = Some(Sram {
                    baseline: Vec::new(),
                    layout,
                    file_len: 0,
                });
            } else {
                warn!("Save RAM unavailable at launch, leaving game.srm alone");
            }
            return Ok(());
        };
        let file_len = match std::fs::read(self.sram_path()) {
            Ok(bytes) => {
                ensure!(
                    layout.accepts(bytes.len(), region.len()),
                    "The in-game save is {} bytes, but the emulator expects {} bytes. Your save was left untouched.",
                    bytes.len(), region.len()
                );
                region[..bytes.len()].copy_from_slice(&bytes);
                if layout == SramLayout::GenesisPlusGx {
                    region[bytes.len()..].fill(0xff);
                }
                info!(len = bytes.len(), "SRAM loaded");
                bytes.len()
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
            Err(e) => return Err(e).context("Could not read the in-game save"),
        };
        self.last_saved_sram = Some(Sram {
            baseline: region.to_vec(),
            layout,
            file_len,
        });
        Ok(())
    }

    pub fn tick_sram(&mut self, core: &mut lr::Core, frontend: &mut Frontend) -> bool {
        if self.last_check.elapsed() < SRAM_CHECK {
            return false;
        }
        self.last_check = Instant::now();
        self.flush_sram(core, frontend)
    }

    pub fn flush_sram(&mut self, core: &mut lr::Core, frontend: &mut Frontend) -> bool {
        let Some(region) = (unsafe { core.memory_region(lr::RETRO_MEMORY_SAVE_RAM, frontend) })
        else {
            return false;
        };
        self.flush_region(region)
    }

    fn flush_region(&mut self, region: &[u8]) -> bool {
        let Some(previous) = &self.last_saved_sram else {
            return false;
        };
        let Some(snapshot) = previous.updated(region) else {
            return false;
        };
        match write_atomic(&self.sram_path(), snapshot.file_bytes()) {
            Ok(()) => {
                self.last_saved_sram = Some(snapshot);
                true
            }
            Err(e) => {
                warn!("write SRAM: {e}");
                false
            }
        }
    }

    pub fn save_state(&self, slot: u8, core: &mut lr::Core, frontend: &mut Frontend) -> bool {
        let data = match core.serialize(frontend) {
            Ok(d) => d,
            Err(e) => {
                warn!("serialize: {e}");
                return false;
            }
        };
        self.write_state(slot, &data)
    }

    fn write_state(&self, slot: u8, data: &[u8]) -> bool {
        // Other players pass the file straight to the core. Genesis Plus GX, for
        // example, rejects a state if even one trailing zero is missing.
        match write_atomic(&self.states_dir.join(slot_file_name(slot)), data) {
            Ok(()) => true,
            Err(e) => {
                warn!("write state: {e}");
                false
            }
        }
    }

    pub fn load_state(&self, slot: u8, core: &mut lr::Core, frontend: &mut Frontend) -> bool {
        match self.try_load_state(slot, core, frontend) {
            Ok(()) => true,
            Err(e) => {
                warn!("{e}");
                false
            }
        }
    }

    pub fn try_load_state(
        &self,
        slot: u8,
        core: &mut lr::Core,
        frontend: &mut Frontend,
    ) -> Result<(), String> {
        let data = std::fs::read(self.states_dir.join(slot_file_name(slot)))
            .map_err(|e| format!("read state: {e}"))?;
        let data = padded(data, core.serialize_size(frontend));
        core.unserialize(&data, frontend)
            .map_err(|e| format!("unserialize: {e}"))
    }

    pub fn save_on_shutdown(
        &mut self,
        core: &mut lr::Core,
        frontend: &mut Frontend,
        auto_state: bool,
    ) {
        self.flush_sram(core, frontend);
        if auto_state {
            self.save_state(0, core, frontend);
        }
    }
}

// Older RomP releases removed trailing zeros from save states.
fn padded(mut data: Vec<u8>, size: usize) -> Vec<u8> {
    if data.len() < size {
        data.resize(size, 0);
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_layout_follows_the_core_and_the_unpacked_game() {
        use SramLayout::*;
        for (core, file, expected) in [
            ("Genesis Plus GX", "test.md", GenesisPlusGx),
            ("Genesis Plus GX", "test.sms", GenesisPlusGx),
            ("Genesis Plus GX", "test.gg", GenesisPlusGx),
            ("Genesis Plus GX", "test.sg", GenesisPlusGx),
            ("PicoDrive", "test.32x", PicoDrive),
            ("mGBA", "test.GBA", Gba),
            ("mGBA", "test.gbc", Fixed),
            ("melonDS DS", "test.nds", Fixed),
        ] {
            assert_eq!(SramLayout::for_game(core, Path::new(file)), expected);
        }
    }

    #[test]
    fn genesis_plus_gx_reopens_short_saves_and_leaves_padding_alone() {
        let dir = tempfile::tempdir().unwrap();
        for len in [1, 258, 65536] {
            let mut saves = StateManager::new(dir.path(), dir.path());
            let mut ram = vec![0; 65536];
            let mut original = vec![0xff; len];
            original[0] = 7;
            std::fs::write(saves.sram_path(), &original).unwrap();
            saves
                .load_sram(Some(&mut ram), SramLayout::GenesisPlusGx)
                .unwrap();
            assert_eq!(ram[0], 7);
            assert!(ram[1..].iter().all(|&b| b == 0xff));
            assert!(!saves.flush_region(&ram[..1]));
            assert_eq!(std::fs::read(saves.sram_path()).unwrap(), original);
        }
        assert!(!SramLayout::GenesisPlusGx.accepts(0, 65536));
        assert!(!SramLayout::GenesisPlusGx.accepts(65537, 65536));
        assert!(!SramLayout::Fixed.accepts(258, 65536));
    }

    #[test]
    fn genesis_plus_gx_persists_partial_and_complete_erases() {
        let dir = tempfile::tempdir().unwrap();
        let mut saves = StateManager::new(dir.path(), dir.path());
        let mut ram = vec![0xff; 65536];
        saves
            .load_sram(Some(&mut ram), SramLayout::GenesisPlusGx)
            .unwrap();
        assert!(!saves.flush_region(&[]));
        assert!(!saves.sram_path().exists());
        assert!(saves.flush_region(&[1, 2, 3]));
        assert_eq!(std::fs::read(saves.sram_path()).unwrap(), [1, 2, 3]);
        assert!(saves.flush_region(&[1]));
        assert_eq!(std::fs::read(saves.sram_path()).unwrap(), [1, 0xff, 0xff]);
        assert!(saves.flush_region(&[]));
        assert_eq!(std::fs::read(saves.sram_path()).unwrap(), [0xff; 3]);
        assert!(!saves.flush_region(&[]));
    }

    #[test]
    fn picodrive_reports_a_zeroed_save_as_an_empty_region() {
        let dir = tempfile::tempdir().unwrap();
        let mut saves = StateManager::new(dir.path(), dir.path());
        saves
            .load_sram(Some(&mut [0; 4]), SramLayout::PicoDrive)
            .unwrap();
        assert!(!saves.flush_region(&[]));
        assert!(saves.flush_region(&[1, 2, 3, 4]));
        assert!(saves.flush_region(&[]));
        assert_eq!(std::fs::read(saves.sram_path()).unwrap(), [0; 4]);
        assert!(!saves.flush_region(&[]));
        assert!(!SramLayout::PicoDrive.accepts(2, 4));
    }

    #[test]
    fn a_temporary_shrink_keeps_the_rest_of_a_fixed_size_save() {
        let dir = tempfile::tempdir().unwrap();
        let mut saves = StateManager::new(dir.path(), dir.path());
        saves
            .load_sram(Some(&mut [1, 2, 3, 4]), SramLayout::Fixed)
            .unwrap();
        assert!(!saves.flush_region(&[1, 2]));
        assert!(saves.flush_region(&[1, 9]));
        assert!(!saves.flush_region(&[]));
        assert_eq!(std::fs::read(saves.sram_path()).unwrap(), [1, 9, 3, 4]);
        assert!(!saves.flush_region(&[1, 9, 3, 4]));
    }

    #[test]
    fn gba_detection_leaves_the_file_and_unused_memory_alone() {
        let dir = tempfile::tempdir().unwrap();
        for size in [512, 8192, 32768, 65536, 131072] {
            let mut saves = StateManager::new(dir.path(), dir.path());
            let original = vec![7; size];
            std::fs::write(saves.sram_path(), &original).unwrap();
            let mut ram = vec![0xff; 131072];
            saves.load_sram(Some(&mut ram), SramLayout::Gba).unwrap();
            assert_eq!(ram[..size], original);
            assert!(ram[size..].iter().all(|&b| b == 0xff));
            assert!(!saves.flush_region(&ram[..512]));
            assert!(!saves.flush_region(&ram[..8192]));
            assert_eq!(std::fs::read(saves.sram_path()).unwrap(), original);
        }
    }

    #[test]
    fn an_early_eeprom_write_preserves_bytes_the_game_can_access_later() {
        let dir = tempfile::tempdir().unwrap();
        let mut saves = StateManager::new(dir.path(), dir.path());
        let mut expected = vec![7; 8192];
        expected[1024] = 42;
        std::fs::write(saves.sram_path(), &expected).unwrap();
        let mut ram = vec![0xff; 131072];
        saves.load_sram(Some(&mut ram), SramLayout::Gba).unwrap();
        ram[0] = 1;
        expected[0] = 1;
        assert!(saves.flush_region(&ram[..512]));
        assert_eq!(std::fs::read(saves.sram_path()).unwrap(), expected);
        assert!(!saves.flush_region(&ram[..8192]));
        ram[1024] = 2;
        expected[1024] = 2;
        assert!(saves.flush_region(&ram[..8192]));
        assert_eq!(std::fs::read(saves.sram_path()).unwrap(), expected);
    }

    #[test]
    fn a_new_gba_save_grows_only_after_a_write() {
        let dir = tempfile::tempdir().unwrap();
        let mut saves = StateManager::new(dir.path(), dir.path());
        let mut ram = vec![0xff; 131072];
        saves.load_sram(Some(&mut ram), SramLayout::Gba).unwrap();
        assert!(!saves.flush_region(&ram[..512]));
        assert!(!saves.sram_path().exists());
        ram[1] = 1;
        assert!(saves.flush_region(&ram[..512]));
        assert!(!saves.flush_region(&ram[..8192]));
        assert_eq!(std::fs::read(saves.sram_path()).unwrap(), ram[..512]);
        ram[1024] = 2;
        assert!(saves.flush_region(&ram[..8192]));
        assert_eq!(std::fs::read(saves.sram_path()).unwrap(), ram[..8192]);
    }

    #[test]
    fn only_known_gba_sizes_can_load_into_a_larger_region() {
        let dir = tempfile::tempdir().unwrap();
        for (size, layout) in [
            (512, SramLayout::Fixed),
            (513, SramLayout::Gba),
            (131073, SramLayout::Gba),
        ] {
            let mut saves = StateManager::new(dir.path(), dir.path());
            std::fs::write(saves.sram_path(), vec![7; size]).unwrap();
            assert!(saves.load_sram(Some(&mut vec![0; 131072]), layout).is_err());
        }
    }

    #[test]
    fn a_failed_write_leaves_the_change_pending() {
        let dir = tempfile::tempdir().unwrap();
        let mut saves = StateManager::new(dir.path(), dir.path());
        std::fs::write(saves.sram_path(), [7; 4]).unwrap();
        let mut ram = [0; 4];
        saves.load_sram(Some(&mut ram), SramLayout::Fixed).unwrap();
        assert_eq!(ram, [7; 4]);
        ram[0] = 9;
        let tmp = saves.sram_path().with_extension("tmp");
        std::fs::create_dir(&tmp).unwrap();
        assert!(!saves.flush_region(&ram));
        assert_eq!(std::fs::read(saves.sram_path()).unwrap(), [7; 4]);
        std::fs::remove_dir(tmp).unwrap();
        assert!(saves.flush_region(&ram));
        assert_eq!(std::fs::read(saves.sram_path()).unwrap(), ram);
        assert!(!saves.flush_region(&ram));
    }

    #[test]
    fn incompatible_saves_are_left_untouched() {
        let dir = tempfile::tempdir().unwrap();
        for size in [2, 8] {
            let mut saves = StateManager::new(dir.path(), dir.path());
            std::fs::write(saves.sram_path(), [7; 4]).unwrap();
            assert!(saves
                .load_sram(Some(&mut vec![0; size]), SramLayout::Fixed)
                .is_err());
            assert!(!saves.flush_region(&[1; 4]));
            assert_eq!(std::fs::read(saves.sram_path()).unwrap(), [7; 4]);
        }
    }

    #[test]
    fn a_read_error_is_not_a_missing_save() {
        let dir = tempfile::tempdir().unwrap();
        let mut saves = StateManager::new(dir.path(), dir.path());
        std::fs::create_dir(saves.sram_path()).unwrap();
        assert!(saves
            .load_sram(Some(&mut [0; 4]), SramLayout::Fixed)
            .is_err());
        std::fs::remove_dir(saves.sram_path()).unwrap();
        assert!(!saves.flush_region(&[1; 4]));
    }

    #[test]
    fn late_save_ram_can_create_a_save_but_cannot_replace_one_it_never_loaded() {
        let dir = tempfile::tempdir().unwrap();
        let mut saves = StateManager::new(dir.path(), dir.path());
        saves.load_sram(None, SramLayout::Fixed).unwrap();
        assert!(saves.flush_region(&[7; 4]));
        let mut saves = StateManager::new(dir.path(), dir.path());
        saves.load_sram(None, SramLayout::Fixed).unwrap();
        assert!(!saves.flush_region(&[1; 4]));
        assert_eq!(std::fs::read(saves.sram_path()).unwrap(), [7; 4]);
    }

    #[test]
    fn manual_and_auto_states_keep_the_full_buffer_for_other_players() {
        let dir = tempfile::tempdir().unwrap();
        let saves = StateManager::new(dir.path(), dir.path());
        for (slot, file) in [(0, "auto.state"), (1, "slot-1.state")] {
            let state = [slot, 0, 0, 0];
            assert!(saves.write_state(slot, &state));
            assert_eq!(std::fs::read(dir.path().join(file)).unwrap(), state);
        }
    }

    #[test]
    fn older_trimmed_states_still_load_without_shortening_larger_states() {
        let state = [7, 0, 3, 0, 0, 0, 0, 0];
        assert_eq!(padded(vec![7, 0, 3], state.len()), state);
        assert_eq!(padded(state.to_vec(), 4), state);
    }

    #[test]
    fn a_dos_save_follows_the_file_unpacked_from_its_archive() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Stonekeep.pure.zip"), b"from romm").unwrap();
        hand_dos_save_over(
            dir.path(),
            Path::new("/roms/Stonekeep.zip"),
            Path::new("/tmp/1/STONEKEEP (CD).cue"),
        );
        assert_eq!(
            std::fs::read(dir.path().join("STONEKEEP (CD).pure.zip")).unwrap(),
            b"from romm"
        );
        assert!(!dir.path().join("Stonekeep.pure.zip").exists());
    }

    #[test]
    fn a_dos_save_already_under_the_unpacked_name_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Stonekeep.pure.zip"), b"old").unwrap();
        std::fs::write(dir.path().join("SK.pure.zip"), b"played").unwrap();
        hand_dos_save_over(
            dir.path(),
            Path::new("/r/Stonekeep.7z"),
            Path::new("/t/SK.zip"),
        );
        assert_eq!(
            std::fs::read(dir.path().join("SK.pure.zip")).unwrap(),
            b"played"
        );
        assert!(dir.path().join("Stonekeep.pure.zip").exists());
    }

    #[test]
    fn a_dos_game_started_from_its_own_file_needs_no_move() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Doom.pure.zip"), b"save").unwrap();
        hand_dos_save_over(
            dir.path(),
            Path::new("/r/Doom.zip"),
            Path::new("/r/Doom.zip"),
        );
        assert_eq!(
            std::fs::read(dir.path().join("Doom.pure.zip")).unwrap(),
            b"save"
        );
    }

    #[test]
    fn slot_names() {
        assert_eq!(slot_file_name(0), "auto.state");
        assert_eq!(slot_file_name(1), "slot-1.state");
        assert_eq!(slot_file_name(5), "slot-5.state");
        assert_eq!(slot_file_name(9), "auto.state");
    }

    #[test]
    fn write_atomic_replaces_and_leaves_no_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game.srm");
        write_atomic(&path, b"one").unwrap();
        write_atomic(&path, b"two").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
