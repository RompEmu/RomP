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

/// Sends Quit from the app menu and Cmd+Q through `ask`, as winit lets AppKit end the process
/// at once, before RomP can wait for saves or keep its window's place.
#[cfg(target_os = "macos")]
pub fn route_quit(ask: fn()) {
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2::{msg_send, sel, MainThreadMarker};
    use objc2_app_kit::NSApplication;
    use std::sync::OnceLock;

    static ASK: OnceLock<fn()> = OnceLock::new();
    const CANCEL: usize = 0;

    extern "C-unwind" fn should_terminate(_: *mut AnyObject, _: Sel, _: *mut AnyObject) -> usize {
        if let Some(ask) = ASK.get() {
            ask();
        }
        CANCEL
    }

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    if ASK.set(ask).is_err() {
        return;
    }
    let app = NSApplication::sharedApplication(mtm);
    let delegate: *mut AnyObject = unsafe { msg_send![&app, delegate] };
    let Some(delegate) = (unsafe { delegate.as_ref() }) else {
        return;
    };
    let class: *const AnyClass = delegate.class();
    let imp: Imp = unsafe {
        std::mem::transmute::<extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize, Imp>(
            should_terminate,
        )
    };
    unsafe {
        objc2::ffi::class_addMethod(
            class.cast_mut(),
            sel!(applicationShouldTerminate:),
            imp,
            c"Q@:@".as_ptr(),
        );
    }
}

#[cfg(not(target_os = "macos"))]
pub fn route_quit(_: fn()) {}
