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

pub struct StateManager {
    save_dir: PathBuf,
    states_dir: PathBuf,
    last_saved_sram: Option<Vec<u8>>,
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
    ) -> anyhow::Result<()> {
        let region = unsafe { core.memory_region(lr::RETRO_MEMORY_SAVE_RAM, frontend) };
        self.load_sram(region)
    }

    fn load_sram(&mut self, region: Option<&mut [u8]>) -> anyhow::Result<()> {
        let Some(region) = region else {
            // Some cores manage their own files. If save RAM appears later, only
            // allow a new save when there was no existing file to load.
            if !self.sram_path().try_exists().unwrap_or(true) {
                self.last_saved_sram = Some(Vec::new());
            } else {
                warn!("Save RAM unavailable at launch, leaving game.srm alone");
            }
            return Ok(());
        };
        match std::fs::read(self.sram_path()) {
            Ok(bytes) => {
                ensure!(
                    bytes.len() == region.len(),
                    "The in-game save is {} bytes, but the emulator expects {} bytes. Your save was left untouched.",
                    bytes.len(), region.len()
                );
                region.copy_from_slice(&bytes);
                info!(len = bytes.len(), "SRAM loaded");
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).context("Could not read the in-game save"),
        }
        self.last_saved_sram = Some(region.to_vec());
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
        if previous == region {
            return false;
        }
        let snapshot = region.to_vec();
        match write_atomic(&self.sram_path(), &snapshot) {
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
        match write_atomic(&self.states_dir.join(slot_file_name(slot)), trimmed(&data)) {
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

// Some cores report a fixed maximum size and leave the rest zeroed; the zeros are
// not stored, and come back as padding when the state is loaded.
fn trimmed(data: &[u8]) -> &[u8] {
    let end = data.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    &data[..end.max(1).min(data.len())]
}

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
    fn incompatible_saves_are_left_untouched() {
        let dir = tempfile::tempdir().unwrap();
        for size in [2, 8] {
            let mut saves = StateManager::new(dir.path(), dir.path());
            std::fs::write(saves.sram_path(), [7; 4]).unwrap();
            assert!(saves.load_sram(Some(&mut vec![0; size])).is_err());
            assert!(!saves.flush_region(&[1; 4]));
            assert_eq!(std::fs::read(saves.sram_path()).unwrap(), [7; 4]);
        }
    }

    #[test]
    fn a_read_error_is_not_a_missing_save() {
        let dir = tempfile::tempdir().unwrap();
        let mut saves = StateManager::new(dir.path(), dir.path());
        std::fs::create_dir(saves.sram_path()).unwrap();
        assert!(saves.load_sram(Some(&mut [0; 4])).is_err());
        std::fs::remove_dir(saves.sram_path()).unwrap();
        assert!(!saves.flush_region(&[1; 4]));
    }

    #[test]
    fn late_save_ram_can_create_a_save_but_cannot_replace_one_it_never_loaded() {
        let dir = tempfile::tempdir().unwrap();
        let mut saves = StateManager::new(dir.path(), dir.path());
        saves.load_sram(None).unwrap();
        assert!(saves.flush_region(&[7; 4]));
        let mut saves = StateManager::new(dir.path(), dir.path());
        saves.load_sram(None).unwrap();
        assert!(!saves.flush_region(&[1; 4]));
        assert_eq!(std::fs::read(saves.sram_path()).unwrap(), [7; 4]);
    }

    #[test]
    fn trailing_zeros_are_not_stored_and_come_back_on_load() {
        let state = [7, 0, 3, 0, 0, 0, 0, 0];
        let stored = trimmed(&state);
        assert_eq!(stored, [7, 0, 3]);
        assert_eq!(padded(stored.to_vec(), state.len()), state);
        assert_eq!(padded(state.to_vec(), 4), state);
        assert_eq!(trimmed(&[0, 0]), [0]);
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
