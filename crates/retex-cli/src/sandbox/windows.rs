//! The worker's sandbox on Windows: an AppContainer, which the worker's
//! children (`retex --serve`) are started in, and the grants of the
//! directories of the rules in their access control lists.
//!
//! A process in an AppContainer is checked twice when it opens a file:
//! as the user, and as the container, which needs an entry for its own
//! SID, for `ALL APPLICATION PACKAGES` or for one of its capabilities.
//! Windows' and `Program Files`' lists have the second; the user's
//! files have none. The processes a contained process starts are in the
//! same container.

#![allow(unsafe_code)] // audited: see ARCHITECTURE.md

use std::collections::BTreeMap;
use std::ffi::{OsStr, c_void};
use std::io::{PipeReader, PipeWriter, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::process::Command;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    ERROR_SUCCESS, HANDLE, HANDLE_FLAG_INHERIT, LocalFree, SetHandleInformation, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSidToSidW, EXPLICIT_ACCESS_W, GRANT_ACCESS,
    GetNamedSecurityInfoW, NO_MULTIPLE_TRUSTEE, SE_FILE_OBJECT, SetEntriesInAclW,
    SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
};
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, ACL_SIZE_INFORMATION, AclSizeInformation,
    DACL_SECURITY_INFORMATION, EqualSid, FreeSid, GetAce, GetAclInformation, INHERIT_ONLY_ACE,
    NO_INHERITANCE, PSECURITY_DESCRIPTOR, PSID, SECURITY_CAPABILITIES, SID_AND_ATTRIBUTES,
    SUB_CONTAINERS_AND_OBJECTS_INHERIT,
};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, INFINITE, InitializeProcThreadAttributeList,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
    PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess,
    UpdateProcThreadAttribute, WaitForSingleObject,
};

use super::{Grant, Trustee};

/// `ALL APPLICATION PACKAGES`.
const ALL_PACKAGES: &str = "S-1-15-2-1";
/// The capability `internetClient`: outgoing connections to the
/// internet (not to the local network or this machine).
const INTERNET_CLIENT: &str = "S-1-15-3-1";
/// `HRESULT_FROM_WIN32(ERROR_ALREADY_EXISTS)`.
const ALREADY_EXISTS: i32 = 0x8007_00B7_u32 as i32;
/// An access-allowed entry (`ACCESS_ALLOWED_ACE_TYPE`).
const ACCESS_ALLOWED: u8 = 0;
/// `SE_GROUP_ENABLED`, for a capability.
const ENABLED: u32 = 4;
/// Reading and running.
const READ: u32 = FILE_GENERIC_READ | FILE_GENERIC_EXECUTE;
/// Reading, writing, running and deleting (`Modify`).
const MODIFY: u32 = READ | FILE_GENERIC_WRITE | DELETE;

/// `s` as a NUL-terminated UTF-16 string.
fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(Some(0)).collect()
}

/// A SID the system allocated.
struct Sid {
    ptr: PSID,
    /// Freed with `LocalFree` (from `ConvertStringSidToSidW`), not
    /// `FreeSid` (from the AppContainer functions).
    local: bool,
}

impl Drop for Sid {
    fn drop(&mut self) {
        // SAFETY: a SID allocated by the function `local` names, freed
        // once, with the function its documentation names.
        unsafe {
            if self.local {
                LocalFree(self.ptr);
            } else {
                FreeSid(self.ptr);
            }
        }
    }
}

impl Sid {
    /// The SID of `s` (`S-1-...`).
    fn parse(s: &str) -> Result<Sid, String> {
        let w = wide(OsStr::new(s));
        let mut ptr = null_mut();
        // SAFETY: `w` is NUL-terminated; `ptr` receives a SID the caller
        // frees with `LocalFree`.
        if unsafe { ConvertStringSidToSidW(w.as_ptr(), &mut ptr) } == 0 {
            return Err(format!("{s}: {}", std::io::Error::last_os_error()));
        }
        Ok(Sid { ptr, local: true })
    }

    /// The SID as text (`S-1-...`).
    fn text(&self) -> String {
        let mut p = null_mut();
        // SAFETY: `self.ptr` is a valid SID; `p` receives a NUL-terminated
        // string, read up to its NUL and freed with `LocalFree`.
        unsafe {
            if ConvertSidToStringSidW(self.ptr, &mut p) == 0 {
                return "?".to_owned();
            }
            let len = (0..).take_while(|&i| *p.add(i) != 0).count();
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
            LocalFree(p.cast());
            s
        }
    }
}

/// The worker's AppContainer.
pub struct Container {
    sid: Sid,
    capabilities: Vec<Sid>,
}

impl Container {
    /// The AppContainer `name`, created if it does not exist; with the
    /// capability `internetClient` if `network`.
    pub fn create(name: &str, network: bool) -> Result<Container, String> {
        let n = wide(OsStr::new(name));
        let display = wide(OsStr::new("retex worker"));
        let mut ptr = null_mut();
        // SAFETY: NUL-terminated strings, no capabilities; `ptr` receives
        // a SID freed with `FreeSid`.
        let mut hr = unsafe {
            CreateAppContainerProfile(
                n.as_ptr(),
                display.as_ptr(),
                display.as_ptr(),
                null(),
                0,
                &mut ptr,
            )
        };
        if hr == ALREADY_EXISTS {
            // SAFETY: as above.
            hr = unsafe { DeriveAppContainerSidFromAppContainerName(n.as_ptr(), &mut ptr) };
        }
        if hr < 0 || ptr.is_null() {
            return Err(format!(
                "AppContainer {name}: error {:#010x}",
                hr.cast_unsigned()
            ));
        }
        let sid = Sid { ptr, local: false };
        let capabilities = if network {
            vec![Sid::parse(INTERNET_CLIENT)?]
        } else {
            Vec::new()
        };
        Ok(Container { sid, capabilities })
    }

    /// Makes `grants`, those not made already, and appends each one made
    /// to `log` (the SID, `read` or `write`, the path), from which they
    /// can be undone (`icacls <path> /remove <SID>`).
    pub fn apply(&self, grants: &[Grant], log: &Path) -> Result<(), String> {
        let all = Sid::parse(ALL_PACKAGES)?;
        for g in grants {
            let sid = match g.trustee {
                Trustee::AllPackages => &all,
                Trustee::Container => &self.sid,
            };
            match grant(&g.path, sid, g.write) {
                Ok(false) => {}
                Ok(true) => {
                    let line = format!(
                        "{}\t{}\t{}\n",
                        sid.text(),
                        if g.write { "write" } else { "read" },
                        g.path.display()
                    );
                    let _ = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(log)
                        .and_then(|mut f| f.write_all(line.as_bytes()));
                }
                Err(e) => {
                    return Err(format!(
                        "{}: {e}; it can be granted with `icacls \"{0}\" /grant \"*{}:(OI)(CI){}\"`",
                        g.path.display(),
                        sid.text(),
                        if g.write { "M" } else { "RX" }
                    ));
                }
            }
        }
        Ok(())
    }

    /// Starts `cmd` in the container, with its stdin and stdout piped and
    /// its stderr discarded: the program, the arguments, the variables
    /// set or removed, and the directory of `cmd`.
    pub fn spawn(&self, cmd: &Command) -> std::io::Result<(Contained, PipeWriter, PipeReader)> {
        let mut capabilities: Vec<SID_AND_ATTRIBUTES> = self
            .capabilities
            .iter()
            .map(|s| SID_AND_ATTRIBUTES {
                Sid: s.ptr,
                Attributes: ENABLED,
            })
            .collect();
        let security = SECURITY_CAPABILITIES {
            AppContainerSid: self.sid.ptr,
            Capabilities: if capabilities.is_empty() {
                null_mut()
            } else {
                capabilities.as_mut_ptr()
            },
            CapabilityCount: capabilities.len() as u32,
            Reserved: 0,
        };
        start(cmd, Some(&security))
    }
}

/// Starts `cmd` (in the container of `security`, if given), with its
/// stdin and stdout piped and its stderr discarded.
fn start(
    cmd: &Command,
    security: Option<&SECURITY_CAPABILITIES>,
) -> std::io::Result<(Contained, PipeWriter, PipeReader)> {
    let (child_in, stdin) = std::io::pipe()?;
    let (stdout, child_out) = std::io::pipe()?;
    let null_dev = std::fs::OpenOptions::new().write(true).open("NUL")?;
    let handles: [HANDLE; 3] = [
        child_in.as_raw_handle(),
        child_out.as_raw_handle(),
        null_dev.as_raw_handle(),
    ];
    for h in handles {
        // SAFETY: a handle this frame owns. Only the child started
        // below inherits it: the handle list names it alone, and the
        // worker starts its processes from one thread.
        if unsafe { SetHandleInformation(h, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
    }

    let mut size = 0usize;
    // SAFETY: a null list asks for the size of a list of two
    // attributes.
    unsafe { InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut size) };
    let mut buffer = vec![0u64; size.div_ceil(8)];
    let list = buffer.as_mut_ptr().cast::<c_void>();
    // SAFETY: `buffer` has `size` bytes, aligned for pointers.
    if unsafe { InitializeProcThreadAttributeList(list, 2, 0, &mut size) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    struct List(*mut c_void);
    impl Drop for List {
        fn drop(&mut self) {
            // SAFETY: a list initialized above, deleted once, before
            // its buffer is freed (`buffer` is declared first).
            unsafe { DeleteProcThreadAttributeList(self.0) };
        }
    }
    let _list = List(list);
    // SAFETY: the attributes point to `security` (and the SIDs it
    // names), which the caller keeps alive, and `handles`, which
    // lives in this frame until the process is created.
    unsafe {
        if security.is_some_and(|security| {
            UpdateProcThreadAttribute(
                list,
                0,
                PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES as usize,
                std::ptr::from_ref(security).cast(),
                size_of::<SECURITY_CAPABILITIES>(),
                null_mut(),
                null(),
            ) == 0
        }) || UpdateProcThreadAttribute(
            list,
            0,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
            handles.as_ptr().cast(),
            size_of_val(&handles),
            null_mut(),
            null(),
        ) == 0
        {
            return Err(std::io::Error::last_os_error());
        }
    }

    let mut info = STARTUPINFOEXW::default();
    info.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    info.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    info.StartupInfo.hStdInput = handles[0];
    info.StartupInfo.hStdOutput = handles[1];
    info.StartupInfo.hStdError = handles[2];
    info.lpAttributeList = list;
    let mut line = Vec::new();
    super::push_arg(
        &mut line,
        &cmd.get_program().encode_wide().collect::<Vec<_>>(),
    );
    for a in cmd.get_args() {
        super::push_arg(&mut line, &a.encode_wide().collect::<Vec<_>>());
    }
    line.push(0);
    let env = environment(cmd);
    let dir = cmd.get_current_dir().map(|d| wide(d.as_os_str()));
    let mut process = PROCESS_INFORMATION::default();
    // SAFETY: every pointer is to a buffer of this frame that outlives
    // the call: the command line (which the function may change,
    // hence mutable), the environment block, the directory, the
    // startup information with its attribute list.
    let ok = unsafe {
        CreateProcessW(
            null(),
            line.as_mut_ptr(),
            null(),
            null(),
            1,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW,
            env.as_ptr().cast(),
            dir.as_ref().map_or(null(), |d| d.as_ptr()),
            &info.StartupInfo,
            &mut process,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: handles the call returned, owned by nothing else.
    let (handle, _thread) = unsafe {
        (
            OwnedHandle::from_raw_handle(process.hProcess),
            OwnedHandle::from_raw_handle(process.hThread),
        )
    };
    Ok((
        Contained {
            handle,
            pid: process.dwProcessId,
        },
        stdin,
        stdout,
    ))
}

/// The environment block of `cmd`: this process's variables with those
/// `cmd` sets or removes, sorted by name without case.
fn environment(cmd: &Command) -> Vec<u16> {
    let mut vars: BTreeMap<String, (Vec<u16>, Vec<u16>)> = BTreeMap::new();
    let key = |k: &OsStr| k.to_string_lossy().to_uppercase();
    for (k, v) in std::env::vars_os() {
        vars.insert(
            key(&k),
            (k.encode_wide().collect(), v.encode_wide().collect()),
        );
    }
    for (k, v) in cmd.get_envs() {
        match v {
            Some(v) => {
                vars.insert(
                    key(k),
                    (k.encode_wide().collect(), v.encode_wide().collect()),
                );
            }
            None => {
                vars.remove(&key(k));
            }
        }
    }
    let mut block = Vec::new();
    for (k, v) in vars.values() {
        block.extend_from_slice(k);
        block.push(u16::from(b'='));
        block.extend_from_slice(v);
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    block
}

/// Grants `sid` reading (or `write`, modifying) on `path` and what is
/// below it; `false` if it has that already.
fn grant(path: &Path, sid: &Sid, write: bool) -> Result<bool, String> {
    let name = wide(path.as_os_str());
    let mask = if write { MODIFY } else { READ };
    let mut dacl: *mut ACL = null_mut();
    let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: `name` is NUL-terminated; `dacl` points into `descriptor`,
    // which the call allocates and `Local` frees.
    let e = unsafe {
        GetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &mut dacl,
            null_mut(),
            &mut descriptor,
        )
    };
    if e != ERROR_SUCCESS {
        return Err(std::io::Error::from_raw_os_error(e as i32).to_string());
    }
    let _descriptor = Local(descriptor);
    if allows(dacl, sid, mask) {
        return Ok(false);
    }
    let access = EXPLICIT_ACCESS_W {
        grfAccessPermissions: mask,
        grfAccessMode: GRANT_ACCESS,
        grfInheritance: if path.is_dir() {
            SUB_CONTAINERS_AND_OBJECTS_INHERIT
        } else {
            NO_INHERITANCE
        },
        Trustee: TRUSTEE_W {
            pMultipleTrustee: null_mut(),
            MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_UNKNOWN,
            ptstrName: sid.ptr.cast(),
        },
    };
    let mut new: *mut ACL = null_mut();
    // SAFETY: `access` names a valid SID; `dacl` is the object's list
    // (or null); `new` receives a list freed by `Local`.
    let e = unsafe { SetEntriesInAclW(1, &access, dacl, &mut new) };
    if e != ERROR_SUCCESS {
        return Err(std::io::Error::from_raw_os_error(e as i32).to_string());
    }
    let _new = Local(new.cast());
    // SAFETY: `name` is NUL-terminated and `new` a valid list.
    let e = unsafe {
        SetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            new,
            null(),
        )
    };
    if e != ERROR_SUCCESS {
        return Err(std::io::Error::from_raw_os_error(e as i32).to_string());
    }
    Ok(true)
}

/// Memory to free with `LocalFree`.
struct Local(*mut c_void);

impl Drop for Local {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: memory a function allocated for the caller to free
            // with `LocalFree`, freed once.
            unsafe { LocalFree(self.0) };
        }
    }
}

/// Whether `dacl` has an entry that allows `sid` `mask` on the object
/// itself (its own or inherited). A null list allows everything.
fn allows(dacl: *const ACL, sid: &Sid, mask: u32) -> bool {
    if dacl.is_null() {
        return true;
    }
    let mut info = ACL_SIZE_INFORMATION::default();
    // SAFETY: `dacl` is a valid list; `info` is a structure of the size
    // given.
    if unsafe {
        GetAclInformation(
            dacl,
            (&raw mut info).cast(),
            size_of::<ACL_SIZE_INFORMATION>() as u32,
            AclSizeInformation,
        )
    } == 0
    {
        return false;
    }
    (0..info.AceCount).any(|i| {
        let mut ace = null_mut();
        // SAFETY: `i` is below the list's count; an entry starts with its
        // header, and an access-allowed entry is an `ACCESS_ALLOWED_ACE`
        // whose SID starts at `SidStart`.
        unsafe {
            if GetAce(dacl, i, &mut ace) == 0 {
                return false;
            }
            let header = &*ace.cast::<ACE_HEADER>();
            if header.AceType != ACCESS_ALLOWED
                || u32::from(header.AceFlags) & INHERIT_ONLY_ACE != 0
            {
                return false;
            }
            let entry = ace.cast::<ACCESS_ALLOWED_ACE>();
            (*entry).Mask & mask == mask
                && EqualSid((&raw mut (*entry).SidStart).cast(), sid.ptr) != 0
        }
    })
}

/// A process started in the container.
pub struct Contained {
    handle: OwnedHandle,
    pid: u32,
}

impl Contained {
    /// Its process id.
    pub fn id(&self) -> u32 {
        self.pid
    }

    /// Whether it ended.
    pub fn ended(&self) -> bool {
        // SAFETY: a process handle this structure owns.
        unsafe { WaitForSingleObject(self.handle.as_raw_handle(), 0) == WAIT_OBJECT_0 }
    }

    /// Ends it and waits for its end.
    pub fn kill(&self) {
        // SAFETY: a process handle this structure owns.
        unsafe {
            TerminateProcess(self.handle.as_raw_handle(), 1);
            WaitForSingleObject(self.handle.as_raw_handle(), INFINITE);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, Write};

    /// A process started without a container (which Wine lacks): its
    /// command line, environment, directory and pipes.
    #[test]
    fn a_process_and_its_pipes() {
        let dir = std::env::temp_dir();
        let mut cmd = std::process::Command::new("cmd.exe");
        cmd.args(["/c", "echo %RETEX_SANDBOX_TEST%& cd& findstr stdin"])
            .env("RETEX_SANDBOX_TEST", "a \"quoted\" value")
            .current_dir(&dir);
        let (child, mut stdin, stdout) = super::start(&cmd, None).unwrap();
        writeln!(stdin, "from stdin").unwrap();
        drop(stdin);
        let lines: Vec<String> = std::io::BufReader::new(stdout)
            .lines()
            .map_while(Result::ok)
            .map(|l| l.trim_end().to_owned())
            .collect();
        child.kill();
        assert!(child.ended());
        assert_eq!(lines[0], "a \"quoted\" value", "{lines:?}");
        assert!(
            lines[1]
                .to_lowercase()
                .starts_with(&dir.to_string_lossy().trim_end_matches('\\').to_lowercase()),
            "{lines:?}"
        );
        assert_eq!(lines[2], "from stdin", "{lines:?}");
    }
}
