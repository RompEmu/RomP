#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod achievements;
mod app;
mod avatar;
mod awake;
mod azahar_saves;
mod bios;
mod cemu;
mod channels;
mod collections;
mod console_settings;
mod controller_photos;
mod controllers;
mod cores;
mod covers;
mod credentials;
mod details;
mod dock;
mod download;
mod external;
mod fetch;
mod gamepads;
mod grid;
mod i18n;
mod identity;
mod input;
mod installs;
mod instance;
mod keyboard;
mod layout;
mod library;
mod licenses;
mod logs;
mod looks;
mod mapping;
mod mouse;
mod navigation;
mod notifications;
mod pad_labels;
mod paths;
mod pico8;
mod play;
mod play_stats;
mod players;
mod ports;
mod prefs;
mod qr;
mod restore;
mod romm;
mod rotation;
mod rpcs3;
mod rumble;
mod saves;
mod scale;
mod screenshot;
mod self_update;
mod session;
mod shading;
mod slots;
mod smoke;
mod state_names;
mod storage;
mod store;
mod sync;
mod title_saves;
mod updates;
mod url_scheme;
mod versions;
mod vulkan;
mod whats_new;
mod xemu;

use clap::Parser;
use std::path::PathBuf;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;

slint::include_modules!();

#[derive(Parser)]
#[command(name = "romp")]
struct Args {
    #[arg(long, requires = "rom")]
    core: Option<PathBuf>,
    #[arg(long, requires = "core")]
    rom: Option<PathBuf>,
    #[arg(long)]
    jit: bool,
    #[arg(long)]
    vulkan: bool,
    /// Plays the game briefly as a test, writing a frame to this folder, and exits with an error
    /// if it doesn't play.
    #[arg(long, requires = "core")]
    smoke: Option<PathBuf>,
    /// A `romm://play/<game id>` link to open.
    #[arg(conflicts_with = "core")]
    link: Option<String>,
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let game = match args.link.as_deref() {
        Some(link) => {
            let Some(id) = url_scheme::game_in(link) else {
                eprintln!("Ignoring an invalid RomM link");
                return Ok(());
            };
            Some(id)
        }
        None => None,
    };
    // The old data folder only moves into a data folder that isn't there yet, so the lock and
    // the log folder inside it come after. An open RomP has its folder, so nothing moves then.
    let adopted = paths::adopt_legacy_data(&paths::data_dir());
    // Trying a core doesn't touch the library, so it can run beside an open RomP.
    let instance = if args.core.is_some() {
        None
    } else {
        match instance::claim(&paths::data_dir(), game) {
            Ok(instance::Launch::First(instance)) => Some(Ok(instance)),
            Ok(instance::Launch::HandedOver) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::ResourceBusy => {
                return Err(anyhow::anyhow!(
                    "RomP is already open but isn't answering: {e}"
                ));
            }
            // Some network and removable drives can't lock files. RomP still runs there.
            Err(e) => Some(Err(e)),
        }
    };
    let (log, log_error) = match logs::open(&paths::logs_dir()) {
        Ok(file) => (Some(file), None),
        Err(e) => (None, Some(e)),
    };
    tracing_subscriber::registry()
        .with(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .with(tracing_subscriber::fmt::layer().with_writer(std::io::stderr))
        .with(log.map(|file| {
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(std::sync::Mutex::new(file))
        }))
        .init();
    tracing::info!(
        "RomP {} on {} {}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    if let Some(e) = log_error {
        tracing::warn!("opening the log file: {e}");
    }
    if let Err(e) = adopted {
        tracing::warn!("moving the old data folder: {e}");
    }
    slint::BackendSelector::new()
        .with_winit_custom_application_handler(mouse::RawMouse)
        .select()?;
    match (args.core, args.rom) {
        (Some(core), Some(rom)) => play::run(core, rom, args.jit, args.vulkan, args.smoke),
        _ => {
            let mut instance = instance.and_then(|claimed| {
                claimed
                    .inspect_err(|e| tracing::warn!("can't tell whether RomP is already open: {e}"))
                    .ok()
            });
            let updated = app::run(game, instance.as_mut())?;
            // Or the updated RomP would hand over to this one.
            drop(instance);
            // Started only now, with this RomP's window, store and background work all gone.
            if let Some(program) = updated {
                if let Err(e) = self_update::start(&program) {
                    tracing::error!("starting the updated RomP at {}: {e}", program.display());
                }
            }
            Ok(())
        }
    }
}

#[cfg(test)]
fn test_display() {
    struct Display;
    impl slint::platform::Platform for Display {
        fn create_window_adapter(
            &self,
        ) -> Result<std::rc::Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
            Ok(slint::platform::software_renderer::MinimalSoftwareWindow::new(Default::default()))
        }
    }
    slint::platform::set_platform(Box::new(Display)).unwrap();
}
