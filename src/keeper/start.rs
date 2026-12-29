use super::wire::LEVEL;
use crate::system::{self, wide};
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr;
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GetLastError};
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use windows_sys::Win32::System::JobObjects::{
    IsProcessInJob, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, QueryInformationJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, CreateMutexW, CreateProcessW,
    DETACHED_PROCESS, GetCurrentProcess, OpenMutexW, OpenProcessToken, PROCESS_INFORMATION,
    STARTUPINFOW, SYNCHRONIZATION_SYNCHRONIZE,
};

pub const HELPER: &str = "--start-keeper";
pub const KEEPER: &str = "--keeper";

#[derive(Clone)]
pub struct Place {
    data: PathBuf,
    level: String,
}

fn is_elevated() -> bool {
    let mut token = ptr::null_mut();
    let mut elevation = TOKEN_ELEVATION::default();
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let token = OwnedHandle::from_raw_handle(token);
        GetTokenInformation(
            token.as_raw_handle(),
            TokenElevation,
            (&raw mut elevation).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut 0,
        );
    }
    elevation.TokenIsElevated != 0
}

impl Place {
    pub fn new(data: &Path) -> Self {
        Self {
            data: data.components().collect(),
            level: if is_elevated() {
                format!("{LEVEL}.admin")
            } else {
                LEVEL.to_string()
            },
        }
    }

    pub fn file(&self) -> PathBuf {
        self.data.join(format!("keeper.{}", self.level))
    }

    pub fn lock(&self) -> String {
        let data = self.data.to_string_lossy().to_lowercase();
        let hash = system::sha256(data.as_bytes());
        let mark = hash[..12].iter().map(|byte| format!("{byte:02x}"));
        format!(
            "Local\\Project-Graphite.Lattice.keeper.{}.{}",
            self.level,
            mark.collect::<String>()
        )
    }

    pub fn hold(&self) -> io::Result<Option<OwnedHandle>> {
        unsafe {
            let held = CreateMutexW(ptr::null(), 0, wide(&self.lock()).as_ptr());
            let is_known = GetLastError() == ERROR_ALREADY_EXISTS;
            if held.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok((!is_known).then_some(OwnedHandle::from_raw_handle(held)))
        }
    }

    pub fn is_held(&self) -> bool {
        let name = wide(&self.lock());
        unsafe {
            let held = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, name.as_ptr());
            if held.is_null() {
                return GetLastError() == ERROR_ACCESS_DENIED;
            }
            drop(OwnedHandle::from_raw_handle(held));
        }
        true
    }

    pub fn start(&self, form: &str) -> io::Result<()> {
        let program = crate::versions::program()?;
        let line = format!(
            "\"{}\" {form} \"{}\"",
            program.display(),
            self.data.display()
        );
        let apart = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
        create(&line, apart | CREATE_BREAKAWAY_FROM_JOB).or_else(|_| create(&line, apart))
    }
}

fn create(line: &str, flags: u32) -> io::Result<()> {
    let home = system::home().unwrap_or_default();
    let start = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut made = PROCESS_INFORMATION::default();
    unsafe {
        if CreateProcessW(
            ptr::null(),
            wide(line).as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            0,
            flags,
            ptr::null(),
            wide(&home.to_string_lossy()).as_ptr(),
            &start,
            &mut made,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        drop(OwnedHandle::from_raw_handle(made.hThread));
        drop(OwnedHandle::from_raw_handle(made.hProcess));
    }
    Ok(())
}

pub fn outlives() -> bool {
    let mut is_in = 0;
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    unsafe {
        let asked = IsProcessInJob(GetCurrentProcess(), ptr::null_mut(), &mut is_in);
        if asked != 0 && is_in == 0 {
            return true;
        }
        QueryInformationJobObject(
            ptr::null_mut(),
            JobObjectExtendedLimitInformation,
            (&raw mut limits).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            ptr::null_mut(),
        ) != 0
            && limits.BasicLimitInformation.LimitFlags & JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE == 0
    }
}
