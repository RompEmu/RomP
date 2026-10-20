#![allow(dead_code)]

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Sleep,
    Restart,
    ShutDown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Mac,
    Windows,
    Linux,
}

pub fn current_os() -> Os {
    if cfg!(target_os = "macos") {
        Os::Mac
    } else if cfg!(windows) {
        Os::Windows
    } else {
        Os::Linux
    }
}

pub fn command(action: Action, os: Os) -> (&'static str, &'static [&'static str]) {
    match (os, action) {
        (Os::Linux, Action::Sleep) => ("systemctl", &["suspend"]),
        (Os::Linux, Action::Restart) => ("systemctl", &["reboot"]),
        (Os::Linux, Action::ShutDown) => ("systemctl", &["poweroff"]),
        (Os::Mac, Action::Sleep) => ("pmset", &["sleepnow"]),
        (Os::Mac, Action::Restart) => (
            "osascript",
            &["-e", "tell application \"System Events\" to restart"],
        ),
        (Os::Mac, Action::ShutDown) => (
            "osascript",
            &["-e", "tell application \"System Events\" to shut down"],
        ),
        // Sleeps rather than hibernates as long as hibernation is off, which is Windows' default.
        (Os::Windows, Action::Sleep) => {
            ("rundll32.exe", &["powrprof.dll,SetSuspendState", "0,1,0"])
        }
        (Os::Windows, Action::Restart) => ("shutdown", &["/r", "/t", "0"]),
        (Os::Windows, Action::ShutDown) => ("shutdown", &["/s", "/t", "0"]),
    }
}

pub fn failure(program: &str, status: Option<i32>, stderr: &str) -> String {
    let stderr = stderr.trim();
    match status {
        _ if !stderr.is_empty() => format!("{program}: {stderr}"),
        Some(code) => format!("{program} stopped with code {code}"),
        None => format!("{program} was stopped"),
    }
}

pub fn run(action: Action) -> Result<(), String> {
    let (program, args) = command(action, current_os());
    let output = std::process::Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(failure(
            program,
            output.status.code(),
            &String::from_utf8_lossy(&output.stderr),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_system_uses_its_own_power_commands() {
        assert_eq!(
            command(Action::Sleep, Os::Linux),
            ("systemctl", &["suspend"][..])
        );
        assert_eq!(
            command(Action::Restart, Os::Linux),
            ("systemctl", &["reboot"][..])
        );
        assert_eq!(
            command(Action::ShutDown, Os::Linux),
            ("systemctl", &["poweroff"][..])
        );
        assert_eq!(
            command(Action::Sleep, Os::Mac),
            ("pmset", &["sleepnow"][..])
        );
        assert_eq!(
            command(Action::Restart, Os::Mac),
            (
                "osascript",
                &["-e", "tell application \"System Events\" to restart"][..]
            )
        );
        assert_eq!(
            command(Action::ShutDown, Os::Mac),
            (
                "osascript",
                &["-e", "tell application \"System Events\" to shut down"][..]
            )
        );
        assert_eq!(
            command(Action::Restart, Os::Windows),
            ("shutdown", &["/r", "/t", "0"][..])
        );
        assert_eq!(
            command(Action::ShutDown, Os::Windows),
            ("shutdown", &["/s", "/t", "0"][..])
        );
        assert_eq!(
            command(Action::Sleep, Os::Windows),
            (
                "rundll32.exe",
                &["powrprof.dll,SetSuspendState", "0,1,0"][..]
            )
        );
    }

    #[test]
    fn a_refused_power_action_reports_why() {
        assert_eq!(
            failure("systemctl", Some(1), "Access denied\n"),
            "systemctl: Access denied"
        );
        assert_eq!(failure("pmset", Some(2), ""), "pmset stopped with code 2");
        assert_eq!(failure("osascript", None, ""), "osascript was stopped");
    }
}
