use anyhow::{anyhow, Context, Result};
use romp_proto::frame::FrameReader;
use romp_proto::msg::{AppMsg, RunnerMsg};
use romp_proto::socket::{UnixListener, UnixStream};
use romp_proto::wire;
use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const LOG_TAIL: usize = 40;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const STOP_GRACE: Duration = Duration::from_secs(3);
const WRITE_TIMEOUT: Duration = Duration::from_millis(50);

pub struct SessionConfig {
    /// The game's name, for the lines that mark where it starts and ends in the log.
    pub title: String,
    pub runner: PathBuf,
    pub core: PathBuf,
    pub rom: PathBuf,
    pub system_dir: PathBuf,
    pub save_dir: PathBuf,
    pub states_dir: PathBuf,
    pub jit: bool,
    pub vulkan: bool,
    /// A run in which the emulator may install a system, which the sandbox lets it write.
    pub install_system: bool,
    pub load_slot: Option<u8>,
    pub volume: u8,
    pub auto_state: bool,
    /// Where the game's disc is kept once unpacked from an archive, when the player keeps them.
    pub disc_cache: Option<PathBuf>,
    pub options: Vec<(String, String)>,
}

#[derive(Debug)]
pub enum SessionEvent {
    Runner(RunnerMsg),
    Ended {
        code: Option<i32>,
        log_tail: Vec<String>,
    },
}

pub struct Session {
    stream: UnixStream,
    pub frames: FrameReader,
    events: Receiver<SessionEvent>,
    child: Arc<Mutex<Child>>,
}

pub fn runner_args(cfg: &SessionConfig, socket: &Path, frames: &str) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![
        "--core".into(),
        cfg.core.clone().into_os_string(),
        "--rom".into(),
        cfg.rom.clone().into_os_string(),
        "--system-dir".into(),
        cfg.system_dir.clone().into_os_string(),
        "--save-dir".into(),
        cfg.save_dir.clone().into_os_string(),
        "--states-dir".into(),
        cfg.states_dir.clone().into_os_string(),
        "--socket".into(),
        socket.as_os_str().to_owned(),
        "--frames".into(),
        frames.into(),
    ];
    if let Some(slot) = cfg.load_slot {
        args.push("--load-slot".into());
        args.push(slot.to_string().into());
    }
    if cfg.jit {
        args.push("--jit".into());
    }
    if cfg.vulkan {
        args.push("--vulkan".into());
    }
    if cfg.install_system {
        args.push("--install-system".into());
    }
    if !cfg.auto_state {
        args.push("--no-auto-state".into());
    }
    if let Some(dir) = &cfg.disc_cache {
        args.push("--disc-cache".into());
        args.push(dir.clone().into_os_string());
    }
    if cfg.volume < 100 {
        args.push("--volume".into());
        args.push(cfg.volume.to_string().into());
    }
    for (key, value) in &cfg.options {
        args.push("--option".into());
        args.push(format!("{key}={value}").into());
    }
    args
}

impl Session {
    pub fn start(cfg: &SessionConfig) -> Result<Self> {
        let core = cfg
            .core
            .file_stem()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        tracing::info!("{}", crate::logs::game_started(&cfg.title, &core));
        let id = unique_id();
        let frames_name = format!("/romp-{id}");
        let frames = FrameReader::create(&frames_name).context("create frame buffer")?;
        let socket = std::env::temp_dir().join(format!("romp-{id}.sock"));
        let listener = UnixListener::bind(&socket).context("bind runner socket")?;
        listener.set_nonblocking(true)?;
        let mut command = Command::new(&cfg.runner);
        command
            .args(runner_args(cfg, &socket, &frames_name))
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
        }
        let spawned = command.spawn();
        let mut child = match spawned {
            Ok(c) => c,
            Err(e) => {
                let _ = std::fs::remove_file(&socket);
                return Err(e).with_context(|| format!("start {}", cfg.runner.display()));
            }
        };
        let tail = Arc::new(Mutex::new(VecDeque::new()));
        let cemu = core == "cemu_libretro";
        let log_thread = spawn_log_reader(
            child.stderr.take().expect("stderr is piped"),
            tail.clone(),
            cemu,
        );
        let accepted = accept(&listener, &mut child);
        let _ = std::fs::remove_file(&socket);
        let stream = match accepted {
            Ok(s) => s,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = log_thread.join();
                let log = tail
                    .lock()
                    .unwrap()
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n");
                return Err(e.context(log));
            }
        };

        stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
        let child = Arc::new(Mutex::new(child));
        let (tx, events) = mpsc::channel();
        let mut reader = stream.try_clone()?;
        let wait_child = child.clone();
        let title = cfg.title.clone();
        std::thread::spawn(move || {
            while let Ok(mut msg) = wire::read_msg::<_, RunnerMsg>(&mut reader) {
                if cemu {
                    if let RunnerMsg::Exited { error: Some(error) } = &mut msg {
                        crate::cemu::redact(error);
                    }
                }
                if tx.send(SessionEvent::Runner(msg)).is_err() {
                    break;
                }
            }
            let code = loop {
                match wait_child.lock().unwrap().try_wait() {
                    Ok(Some(status)) => break status.code(),
                    Ok(None) => {}
                    Err(_) => break None,
                }
                std::thread::sleep(Duration::from_millis(20));
            };
            let _ = log_thread.join();
            tracing::info!("{}", crate::logs::game_ended(&title, code));
            let log_tail = tail.lock().unwrap().iter().cloned().collect();
            let _ = tx.send(SessionEvent::Ended { code, log_tail });
        });
        Ok(Self {
            stream,
            frames,
            events,
            child,
        })
    }

    pub fn send(&mut self, msg: &AppMsg) {
        if let Err(e) = wire::write_msg(&mut self.stream, msg) {
            tracing::warn!("send to runner: {e}");
        }
    }

    pub fn poll_events(&self) -> Vec<SessionEvent> {
        self.events.try_iter().collect()
    }

    pub fn request_stop(&mut self) {
        self.send(&AppMsg::Shutdown);
        let child = self.child.clone();
        std::thread::spawn(move || {
            std::thread::sleep(STOP_GRACE);
            let mut child = child.lock().unwrap();
            if matches!(child.try_wait(), Ok(None)) {
                let _ = child.kill();
            }
        });
    }

    pub fn wait_exit(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if !matches!(self.child.lock().unwrap().try_wait(), Ok(None)) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }
}

fn unique_id() -> String {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    format!(
        "{:x}{:x}{:x}",
        std::process::id(),
        nanos,
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

/// What macOS's OpenGL prints for every shader an emulator links, hundreds of times a game,
/// about names the shader simply doesn't use.
fn is_shader_chatter(line: &str) -> bool {
    line.starts_with("WARNING: Could not find")
        && (line.ends_with("to match BindAttributeLocation request.")
            || line.ends_with("to match FragDataBinding request."))
}

fn spawn_log_reader(
    stderr: ChildStderr,
    tail: Arc<Mutex<VecDeque<String>>>,
    cemu: bool,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stderr);
        let mut raw = Vec::new();
        let mut chatter: u32 = 0;
        while matches!(reader.read_until(b'\n', &mut raw), Ok(n) if n > 0) {
            let mut line = String::from_utf8_lossy(&raw).trim_end().to_string();
            if cemu {
                crate::cemu::redact(&mut line);
            }
            raw.clear();
            if is_shader_chatter(&line) {
                chatter += 1;
                if chatter > 1 {
                    continue;
                }
            }
            tracing::info!(target: "runner", "{line}");
            let mut tail = tail.lock().unwrap();
            if tail.len() == LOG_TAIL {
                tail.pop_front();
            }
            tail.push_back(line);
        }
        if chatter > 1 {
            tracing::info!(
                target: "runner",
                "left out {} more OpenGL shader warnings like the first",
                chatter - 1
            );
        }
    })
}

fn accept(listener: &UnixListener, child: &mut Child) -> Result<UnixStream> {
    let deadline = Instant::now() + CONNECT_TIMEOUT;
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false)?;
                return Ok(stream);
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) => return Err(e.into()),
        }
        if let Some(status) = child.try_wait()? {
            return Err(anyhow!("the emulator exited before starting ({status})"));
        }
        if Instant::now() > deadline {
            return Err(anyhow!("the emulator did not start in time"));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_opengl_shader_warnings_count_as_chatter() {
        assert!(is_shader_chatter(
            "WARNING: Could not find vertex shader attribute 'rawtex4' to match BindAttributeLocation request."
        ));
        assert!(is_shader_chatter(
            "WARNING: Could not find fragment shader output 'ocol1' to match FragDataBinding request."
        ));
        assert!(!is_shader_chatter("WARNING: Could not find the game"));
        assert!(!is_shader_chatter(
            "[core L2] Suppressed popup: Warning - Failed to load Vulkan library."
        ));
    }

    fn config(runner: PathBuf) -> SessionConfig {
        SessionConfig {
            title: "Pokémon Blue".into(),
            runner,
            core: "/cores/snes9x_libretro.dylib".into(),
            rom: "/roms/Pokémon \"Blue\" (USA).gb".into(),
            system_dir: "/data/system".into(),
            save_dir: "/data/saves/7".into(),
            states_dir: "/data/saves/7".into(),
            jit: false,
            install_system: false,
            vulkan: false,
            load_slot: None,
            volume: 100,
            auto_state: true,
            disc_cache: None,
            options: Vec::new(),
        }
    }

    #[test]
    fn runner_args_preserve_unicode_paths() {
        let mut cfg = config("/bin/runner".into());
        cfg.jit = true;
        cfg.load_slot = Some(2);
        cfg.options = vec![("puae_kickstart".into(), "auto".into())];
        let args = runner_args(&cfg, Path::new("/tmp/c.sock"), "/romp-1");
        let expected: Vec<OsString> = [
            "--core",
            "/cores/snes9x_libretro.dylib",
            "--rom",
            "/roms/Pokémon \"Blue\" (USA).gb",
            "--system-dir",
            "/data/system",
            "--save-dir",
            "/data/saves/7",
            "--states-dir",
            "/data/saves/7",
            "--socket",
            "/tmp/c.sock",
            "--frames",
            "/romp-1",
            "--load-slot",
            "2",
            "--jit",
            "--option",
            "puae_kickstart=auto",
        ]
        .iter()
        .map(OsString::from)
        .collect();
        assert_eq!(args, expected);
    }

    #[test]
    fn states_dir_is_passed_to_the_runner() {
        let mut cfg = config("/bin/runner".into());
        cfg.states_dir = "/data/saves/7/swanstation".into();
        let args = runner_args(&cfg, Path::new("/tmp/c.sock"), "/romp-1");
        let at = args.iter().position(|a| a == "--states-dir").unwrap();
        assert_eq!(args[at + 1], OsString::from("/data/saves/7/swanstation"));
    }

    #[test]
    fn only_a_run_that_installs_a_system_tells_the_runner_so() {
        let mut cfg = config("/bin/runner".into());
        let asks = |cfg: &SessionConfig| {
            runner_args(cfg, Path::new("/tmp/c.sock"), "/romp-1")
                .iter()
                .any(|a| a == "--install-system")
        };
        assert!(!asks(&cfg));
        cfg.install_system = true;
        assert!(asks(&cfg));
    }

    #[test]
    fn a_kept_disc_folder_is_passed_to_the_runner_only_when_there_is_one() {
        let mut cfg = config("/bin/runner".into());
        let kept = |cfg: &SessionConfig| {
            let args = runner_args(cfg, Path::new("/tmp/c.sock"), "/romp-1");
            args.iter()
                .position(|a| a == "--disc-cache")
                .map(|i| args[i + 1].clone())
        };
        assert_eq!(kept(&cfg), None);
        cfg.disc_cache = Some("/data/unpacked/7".into());
        assert_eq!(kept(&cfg), Some("/data/unpacked/7".into()));
    }

    #[test]
    fn automatic_saves_can_be_turned_off() {
        let mut cfg = config("/bin/runner".into());
        let has_flag = |cfg: &SessionConfig| {
            runner_args(cfg, Path::new("/tmp/c.sock"), "/romp-1")
                .iter()
                .any(|a| a == "--no-auto-state")
        };
        assert!(!has_flag(&cfg));
        cfg.auto_state = false;
        assert!(has_flag(&cfg));
    }

    #[test]
    fn lowered_volume_is_passed_to_the_runner() {
        let mut cfg = config("/bin/runner".into());
        let volume = |cfg: &SessionConfig| {
            let args = runner_args(cfg, Path::new("/tmp/c.sock"), "/romp-1");
            args.iter()
                .position(|a| a == "--volume")
                .map(|i| args[i + 1].clone())
        };
        assert_eq!(volume(&cfg), None);
        cfg.volume = 40;
        assert_eq!(volume(&cfg), Some("40".into()));
    }

    #[cfg(unix)]
    #[test]
    fn start_reports_runner_stderr_when_runner_exits_early() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("fake-runner");
        std::fs::write(&script, "#!/bin/sh\necho 'core exploded' >&2\nexit 3\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let err = Session::start(&config(script))
            .err()
            .expect("start should fail");
        let text = format!("{err:#}");
        assert!(text.contains("core exploded"), "{text}");
    }

    #[cfg(unix)]
    #[test]
    fn log_survives_non_utf8_stderr_lines() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("fake-runner");
        std::fs::write(
            &script,
            "#!/bin/sh\nprintf 'title \\377\\376\\n' >&2\necho 'still logging' >&2\nexit 3\n",
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let err = Session::start(&config(script)).err().unwrap();
        let text = format!("{err:#}");
        assert!(text.contains("still logging"), "{text}");
    }

    #[test]
    fn start_fails_cleanly_for_missing_runner() {
        let err = Session::start(&config("/nonexistent/romp-runner".into()))
            .err()
            .unwrap();
        assert!(format!("{err:#}").contains("/nonexistent/romp-runner"));
    }
}
