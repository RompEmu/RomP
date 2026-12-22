#[cfg(target_os = "macos")]
pub fn set_icon() {
    use objc2::AnyThread;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let data = NSData::with_bytes(include_bytes!("../assets/icon-macos.png"));
    let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    unsafe { app.setApplicationIconImage(Some(&image)) };
}

#[cfg(not(target_os = "macos"))]
pub fn set_icon() {}

/// AppKit's answer to quitting: now, or not while saves are syncing. Cancelling every time
/// would also call off the user's log out or shut down.
#[cfg(any(target_os = "macos", test))]
pub fn terminate_reply(quits: bool) -> usize {
    usize::from(quits)
}

/// The class of winit's app delegate, for adding the methods winit leaves out.
#[cfg(target_os = "macos")]
fn delegate_class() -> Option<&'static objc2::runtime::AnyClass> {
    use objc2::runtime::AnyObject;
    use objc2::{msg_send, MainThreadMarker};
    use objc2_app_kit::NSApplication;

    let app = NSApplication::sharedApplication(MainThreadMarker::new()?);
    let delegate: *mut AnyObject = unsafe { msg_send![&app, delegate] };
    Some(unsafe { delegate.as_ref() }?.class())
}

/// Asks `ask` before Quit from the app menu or Cmd+Q ends RomP, as winit lets AppKit end the
/// process at once, before RomP can wait for saves or keep its window's place. `ask` says
/// whether RomP may quit now.
#[cfg(target_os = "macos")]
pub fn route_quit(ask: fn() -> bool) {
    use objc2::runtime::{AnyObject, Imp, Sel};
    use objc2::sel;
    use std::sync::OnceLock;

    static ASK: OnceLock<fn() -> bool> = OnceLock::new();

    extern "C-unwind" fn should_terminate(_: *mut AnyObject, _: Sel, _: *mut AnyObject) -> usize {
        terminate_reply(ASK.get().is_none_or(|ask| ask()))
    }

    let Some(class) = delegate_class() else {
        return;
    };
    if ASK.set(ask).is_err() {
        return;
    }
    let imp: Imp = unsafe {
        std::mem::transmute::<extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize, Imp>(
            should_terminate,
        )
    };
    unsafe {
        objc2::ffi::class_addMethod(
            std::ptr::from_ref(class).cast_mut(),
            sel!(applicationShouldTerminate:),
            imp,
            c"Q@:@".as_ptr(),
        );
    }
}

#[cfg(not(target_os = "macos"))]
pub fn route_quit(_: fn() -> bool) {}

/// Hands `romm://` links to `open`. macOS sends them to the running app instead of starting
/// another with the link as an argument, and winit doesn't pass them on.
#[cfg(target_os = "macos")]
pub fn route_links(open: fn(String)) {
    use objc2::runtime::{AnyObject, Imp, Sel};
    use objc2::sel;
    use objc2_foundation::{NSArray, NSURL};
    use std::sync::OnceLock;

    static OPEN: OnceLock<fn(String)> = OnceLock::new();

    extern "C-unwind" fn open_urls(
        _: *mut AnyObject,
        _: Sel,
        _: *mut AnyObject,
        urls: *mut NSArray<NSURL>,
    ) {
        let (Some(open), Some(urls)) = (OPEN.get(), unsafe { urls.as_ref() }) else {
            return;
        };
        for link in urls.iter().filter_map(|url| url.absoluteString()) {
            open(link.to_string());
        }
    }

    let Some(class) = delegate_class() else {
        return;
    };
    if OPEN.set(open).is_err() {
        return;
    }
    let imp: Imp = unsafe {
        std::mem::transmute::<
            extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut NSArray<NSURL>),
            Imp,
        >(open_urls)
    };
    unsafe {
        objc2::ffi::class_addMethod(
            std::ptr::from_ref(class).cast_mut(),
            sel!(application:openURLs:),
            imp,
            c"v@:@@".as_ptr(),
        );
    }
}

#[cfg(not(target_os = "macos"))]
pub fn route_links(_: fn(String)) {}

#[cfg(test)]
mod tests {
    #[test]
    fn appkit_quits_at_once_unless_saves_are_syncing() {
        assert_eq!(super::terminate_reply(true), 1, "NSTerminateNow");
        assert_eq!(super::terminate_reply(false), 0, "NSTerminateCancel");
    }
}
