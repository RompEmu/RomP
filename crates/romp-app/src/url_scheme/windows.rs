//! Only write per-user entries. When another app handles the scheme, let
//! Windows make the change through Default Apps, keeping that app available.
use super::{command, ours, registration, Registration, PROG_ID};
use std::io;
use std::path::Path;
use windows_registry::{Key, CLASSES_ROOT, CURRENT_USER};
use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

const CHOICE: &str =
    r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\romm\UserChoice";
const CAPABILITIES: &str = r"Software\RomP\Capabilities";

// Treat only HRESULT_FROM_WIN32(ERROR_FILE_NOT_FOUND) as an absent key.
fn optional<T>(result: windows_registry::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(e) if e.code().0 == 0x80070002_u32 as i32 => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn handler(classes: &Key, id: &str) -> io::Result<Option<String>> {
    let Some(key) = optional(classes.open(id))? else {
        return Ok(None);
    };
    // A handler without a plain command may use another activation mechanism.
    let cmd = key
        .open(r"shell\open\command")
        .and_then(|k| k.get_string(""));
    Ok(Some(optional(cmd)?.unwrap_or_default()))
}

fn install(classes: &Key, id: &str, exe: &Path) -> io::Result<()> {
    let wanted = command(exe);
    if let Some(current) = handler(classes, id)? {
        if current == wanted {
            return Ok(());
        }
        if !ours(&current, exe) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "another app owns the registration",
            ));
        }
    }
    let scheme = classes.create(id)?;
    scheme.set_string("", "URL:RomM")?;
    scheme.set_string("URL Protocol", "")?;
    scheme
        .create("DefaultIcon")?
        .set_string("", format!("\"{}\",0", exe.display()))?;
    scheme
        .create(r"shell\open\command")?
        .set_string("", wanted)?;
    Ok(())
}

/// Returns whether to offer the player a choice. ClassesRoot includes both
/// machine-wide and per-user handlers. UserChoice belongs to Windows.
pub fn register() -> io::Result<bool> {
    let exe = std::env::current_exe()?;
    let choice = optional(
        CURRENT_USER
            .open(CHOICE)
            .and_then(|key| key.get_string("ProgId")),
    )?;
    let current = handler(CLASSES_ROOT, "romm")?;
    let plan = registration(current.as_deref(), choice.as_deref(), &exe);
    let classes = CURRENT_USER.create(r"Software\Classes")?;
    if plan == Registration::Direct {
        install(&classes, "romm", &exe)?;
    }
    if plan == Registration::Selected || optional(classes.open(PROG_ID))?.is_some() {
        install(&classes, PROG_ID, &exe)?;
    }
    Ok(plan == Registration::Ask)
}

fn add_candidate(user: &Key, exe: &Path) -> io::Result<()> {
    install(&user.create(r"Software\Classes")?, PROG_ID, exe)?;
    let capabilities = user.create(CAPABILITIES)?;
    capabilities.set_string("ApplicationName", "RomP")?;
    capabilities.set_string("ApplicationDescription", "Open RomM game pages in RomP")?;
    capabilities
        .create("URLAssociations")?
        .set_string("romm", PROG_ID)?;
    user.create(r"Software\RegisteredApplications")?
        .set_string("RomP", CAPABILITIES)?;
    Ok(())
}

pub fn choose() -> io::Result<()> {
    add_candidate(CURRENT_USER, &std::env::current_exe()?)?;
    // SAFETY: SHCNE_ASSOCCHANGED takes no item pointers.
    unsafe {
        SHChangeNotify(
            SHCNE_ASSOCCHANGED as i32,
            SHCNF_IDLIST,
            std::ptr::null(),
            std::ptr::null(),
        );
    }
    open::that_detached("ms-settings:defaultapps?registeredAppUser=RomP")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_can_offer_romp_without_replacing_the_existing_handler() {
        let key = format!(r"Software\romp-test-{}", std::process::id());
        let user = CURRENT_USER.create(&key).unwrap();
        let classes = user.create(r"Software\Classes").unwrap();
        let other = r#""C:\Another app\other.exe" "%1""#;
        classes
            .create(r"romm\shell\open\command")
            .unwrap()
            .set_string("", other)
            .unwrap();
        for exe in [r"C:\RomP\romp.exe", r"D:\My Games\romp.exe"] {
            let exe = Path::new(exe);
            assert!(install(&classes, "romm", exe).is_err());
            add_candidate(&user, exe).unwrap();
            assert_eq!(handler(&classes, PROG_ID).unwrap(), Some(command(exe)));
            assert_eq!(handler(&classes, "romm").unwrap().as_deref(), Some(other));
        }
        let path = user
            .open(r"Software\RegisteredApplications")
            .unwrap()
            .get_string("RomP")
            .unwrap();
        assert_eq!(
            user.open(path)
                .unwrap()
                .open("URLAssociations")
                .unwrap()
                .get_string("romm")
                .unwrap(),
            PROG_ID
        );
        CURRENT_USER.remove_tree(&key).unwrap();
    }
}
