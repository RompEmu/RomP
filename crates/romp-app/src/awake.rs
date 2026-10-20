/// Keeps the Mac from napping the game or idling to sleep while a game is open. macOS throttles
/// the timers of a window it thinks nobody is using, and a controller doesn't count as using it.
#[cfg(target_os = "macos")]
pub struct Awake(
    objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn objc2::runtime::NSObjectProtocol>>,
);

#[cfg(target_os = "macos")]
impl Awake {
    pub fn begin() -> Self {
        use objc2_foundation::{ns_string, NSActivityOptions, NSProcessInfo};
        let activity = NSProcessInfo::processInfo().beginActivityWithOptions_reason(
            NSActivityOptions::UserInitiated | NSActivityOptions::LatencyCritical,
            ns_string!("Playing a game"),
        );
        Self(activity)
    }
}

#[cfg(target_os = "macos")]
impl Drop for Awake {
    fn drop(&mut self) {
        unsafe { objc2_foundation::NSProcessInfo::processInfo().endActivity(&self.0) };
    }
}

#[cfg(windows)]
pub struct Awake;

#[cfg(windows)]
impl Awake {
    pub fn begin() -> Self {
        use windows_sys::Win32::System::Power::{
            SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
        };
        unsafe {
            SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED)
        };
        Self
    }
}

#[cfg(windows)]
impl Drop for Awake {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS};
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    }
}

/// A controller doesn't count as using the computer, so desktops would dim and lock mid-game.
#[cfg(target_os = "linux")]
pub struct Awake(Option<(zbus::blocking::Connection, u32)>);

#[cfg(target_os = "linux")]
const SCREENSAVER: &str = "org.freedesktop.ScreenSaver";

#[cfg(target_os = "linux")]
impl Awake {
    pub fn begin() -> Self {
        let inhibit = || -> zbus::Result<(zbus::blocking::Connection, u32)> {
            let bus = zbus::blocking::Connection::session()?;
            let cookie: u32 = bus
                .call_method(
                    Some(SCREENSAVER),
                    "/org/freedesktop/ScreenSaver",
                    Some(SCREENSAVER),
                    "Inhibit",
                    &("RomP", "Playing a game"),
                )?
                .body()
                .deserialize()?;
            Ok((bus, cookie))
        };
        Self(
            inhibit()
                .inspect_err(|e| tracing::debug!("keeping the screen on: {e}"))
                .ok(),
        )
    }
}

#[cfg(target_os = "linux")]
impl Drop for Awake {
    fn drop(&mut self) {
        if let Some((bus, cookie)) = self.0.take() {
            let _ = bus.call_method(
                Some(SCREENSAVER),
                "/org/freedesktop/ScreenSaver",
                Some(SCREENSAVER),
                "UnInhibit",
                &(cookie,),
            );
        }
    }
}

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
pub struct Awake;

#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
impl Awake {
    pub fn begin() -> Self {
        Self
    }
}
