use crate::sandbox::SandboxParams;
use std::path::Path;
use tracing::info;
use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, HANDLE};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, ConvertStringSidToSidW,
    SetNamedSecurityInfoW, SDDL_REVISION_1, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    GetLengthSid, GetSecurityDescriptorSacl, SetTokenInformation, TokenIntegrityLevel, ACL,
    LABEL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SID_AND_ATTRIBUTES,
    TOKEN_ADJUST_DEFAULT, TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicUIRestrictions,
    JobObjectExtendedLimitInformation, SetInformationJobObject, JOBOBJECT_BASIC_UI_RESTRICTIONS,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
    JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_UILIMIT_DESKTOP,
    JOB_OBJECT_UILIMIT_DISPLAYSETTINGS, JOB_OBJECT_UILIMIT_EXITWINDOWS,
    JOB_OBJECT_UILIMIT_GLOBALATOMS, JOB_OBJECT_UILIMIT_READCLIPBOARD,
    JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS, JOB_OBJECT_UILIMIT_WRITECLIPBOARD,
};
use windows_sys::Win32::System::SystemServices::SE_GROUP_INTEGRITY;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

const LOW_INTEGRITY_SID: &str = "S-1-16-4096";
const LOW_INTEGRITY_LABEL: &str = "S:(ML;OICI;NW;;;LW)";
const MEDIUM_INTEGRITY_LABEL: &str = "S:(ML;OICI;NW;;;ME)";
const LOW_FILE_LABEL: &str = "S:(ML;;NW;;;LW)";
const MEDIUM_FILE_LABEL: &str = "S:(ML;;NW;;;ME)";

pub fn apply(params: &SandboxParams<'_>) -> anyhow::Result<()> {
    let scratch = crate::archive::scratch_dir(&std::process::id().to_string());
    std::fs::create_dir_all(&scratch)?;
    // A core that keeps a cache in the system folder gets only its own subfolder writable.
    let cache = crate::sandbox::writable_system_dir(params);
    // A label outlives the run that set it, so every folder an earlier run of any core could
    // write to is closed, and so is what's in it: a file or folder made while it was open carries
    // the open label.
    for dir in crate::sandbox::closed_system_dirs(params) {
        if dir.is_dir() {
            label(&dir, MEDIUM_INTEGRITY_LABEL)?;
            label_tree(&dir, MEDIUM_INTEGRITY_LABEL, MEDIUM_FILE_LABEL);
        }
    }
    if let Some(dir) = params.disc_cache {
        for other in crate::sandbox::other_kept_discs(dir) {
            label(&other, MEDIUM_INTEGRITY_LABEL)?;
            label_tree(&other, MEDIUM_INTEGRITY_LABEL, MEDIUM_FILE_LABEL);
        }
    }
    for dir in [
        Some(params.save_dir),
        Some(scratch.as_path()),
        cache.as_deref(),
        params.disc_cache,
    ]
    .into_iter()
    .flatten()
    {
        label(dir, LOW_INTEGRITY_LABEL)?;
    }
    // What a run of another core closed in this core's folder is opened again, and so is what
    // another game's run closed of this game's kept disc.
    for dir in [cache.as_deref(), params.disc_cache].into_iter().flatten() {
        label_tree(dir, LOW_INTEGRITY_LABEL, LOW_FILE_LABEL);
    }
    // In a run that installs a system the core may change the disks made on this computer, and
    // not the ones from RomM, which are marked read-only: a mark the core could otherwise lift.
    if let (Some(dir), true) = (cache.as_deref(), params.installs_system) {
        label_files(dir, |read_only| {
            if read_only {
                MEDIUM_FILE_LABEL
            } else {
                LOW_FILE_LABEL
            }
        });
    }
    confine_to_job()?;
    lower_integrity()?;
    info!("low integrity sandbox enforced");
    Ok(())
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Labels everything inside a folder, however deep. A link is left alone, as labelling it would
/// label whatever it points to, and so is anything that can't be labelled, such as a file in use,
/// which is said in the log.
fn label_tree(dir: &Path, folder: &'static str, file: &'static str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_symlink() {
            continue;
        }
        let path = entry.path();
        let labelled = label(&path, if kind.is_dir() { folder } else { file });
        if let Err(e) = labelled {
            tracing::warn!("{e}");
        }
        if kind.is_dir() {
            label_tree(&path, folder, file);
        }
    }
}

/// Labels each file at the top of a folder by whether it's marked read-only. A file that can't be
/// labelled, such as one in use, is left as it is and said in the log.
fn label_files(dir: &Path, pick: impl Fn(bool) -> &'static str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        if let Err(e) = label(&entry.path(), pick(meta.permissions().readonly())) {
            tracing::warn!("{e}");
        }
    }
}

/// Sets who may write in a folder and what is made in it: the low label lets the sandboxed
/// core, the medium one keeps it out.
fn label(dir: &Path, label: &str) -> anyhow::Result<()> {
    let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    let converted = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            wide(label).as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            std::ptr::null_mut(),
        )
    };
    if converted == 0 {
        anyhow::bail!("integrity label: {}", std::io::Error::last_os_error());
    }
    let mut present = 0;
    let mut defaulted = 0;
    let mut sacl: *mut ACL = std::ptr::null_mut();
    unsafe { GetSecurityDescriptorSacl(descriptor, &mut present, &mut sacl, &mut defaulted) };
    let path = wide(&dir.to_string_lossy());
    let status = unsafe {
        SetNamedSecurityInfoW(
            path.as_ptr(),
            SE_FILE_OBJECT,
            LABEL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
            sacl,
        )
    };
    unsafe { LocalFree(descriptor) };
    if status != 0 {
        anyhow::bail!(
            "label {}: {}",
            dir.display(),
            std::io::Error::from_raw_os_error(status as i32)
        );
    }
    Ok(())
}

fn confine_to_job() -> anyhow::Result<()> {
    let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if job.is_null() {
        anyhow::bail!("job object: {}", std::io::Error::last_os_error());
    }
    // SAFETY: the limit structs are plain data; zero means no limit for the fields left unset.
    let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    limits.BasicLimitInformation.LimitFlags =
        JOB_OBJECT_LIMIT_ACTIVE_PROCESS | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
    limits.BasicLimitInformation.ActiveProcessLimit = 1;
    let ui = JOBOBJECT_BASIC_UI_RESTRICTIONS {
        UIRestrictionsClass: JOB_OBJECT_UILIMIT_DESKTOP
            | JOB_OBJECT_UILIMIT_DISPLAYSETTINGS
            | JOB_OBJECT_UILIMIT_EXITWINDOWS
            | JOB_OBJECT_UILIMIT_GLOBALATOMS
            | JOB_OBJECT_UILIMIT_READCLIPBOARD
            | JOB_OBJECT_UILIMIT_WRITECLIPBOARD
            | JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS,
    };
    let confined = unsafe {
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&limits) as u32,
        ) != 0
            && SetInformationJobObject(
                job,
                JobObjectBasicUIRestrictions,
                (&ui as *const JOBOBJECT_BASIC_UI_RESTRICTIONS).cast(),
                std::mem::size_of_val(&ui) as u32,
            ) != 0
            && AssignProcessToJobObject(job, GetCurrentProcess()) != 0
    };
    if !confined {
        let err = std::io::Error::last_os_error();
        unsafe { CloseHandle(job) };
        anyhow::bail!("job object: {err}");
    }
    Ok(())
}

fn lower_integrity() -> anyhow::Result<()> {
    let mut token: HANDLE = std::ptr::null_mut();
    if unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_DEFAULT | TOKEN_QUERY,
            &mut token,
        )
    } == 0
    {
        anyhow::bail!("process token: {}", std::io::Error::last_os_error());
    }
    let mut sid: PSID = std::ptr::null_mut();
    if unsafe { ConvertStringSidToSidW(wide(LOW_INTEGRITY_SID).as_ptr(), &mut sid) } == 0 {
        let err = std::io::Error::last_os_error();
        unsafe { CloseHandle(token) };
        anyhow::bail!("low integrity SID: {err}");
    }
    let label = TOKEN_MANDATORY_LABEL {
        Label: SID_AND_ATTRIBUTES {
            Sid: sid,
            Attributes: SE_GROUP_INTEGRITY as u32,
        },
    };
    let lowered = unsafe {
        SetTokenInformation(
            token,
            TokenIntegrityLevel,
            (&label as *const TOKEN_MANDATORY_LABEL).cast(),
            std::mem::size_of::<TOKEN_MANDATORY_LABEL>() as u32 + GetLengthSid(sid),
        )
    } != 0;
    let err = std::io::Error::last_os_error();
    unsafe {
        LocalFree(sid);
        CloseHandle(token);
    }
    if !lowered {
        anyhow::bail!("lower integrity: {err}");
    }
    Ok(())
}
