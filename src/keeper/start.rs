use super::wire::LEVEL;
use crate::files;
use crate::system::{self, wide};
use std::cmp::Reverse;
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
const ELEVATED: &str = ".admin";

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub data: PathBuf,
    pub level: u32,
    is_elevated: bool,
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
        Self::at(data, LEVEL, is_elevated())
    }

    pub fn at(data: &Path, level: u32, is_elevated: bool) -> Self {
        Self {
            data: data.components().collect(),
            level,
            is_elevated,
        }
    }

    pub fn all_held(data: &Path) -> Vec<Self> {
        let known = files::entries(data).filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let mark = name.strip_prefix("keeper.")?;
            let level = mark.strip_suffix(ELEVATED).unwrap_or(mark);
            let is_elevated = level != mark;
            Some(Self::at(data, level.parse().ok()?, is_elevated))
        });
        let mut places = known.collect::<Vec<_>>();
        places.sort_by_key(|place| Reverse(place.level));
        let own = Self::new(data);
        places.retain(|place| *place != own);
        places.insert(0, own);
        places.retain(Self::is_held);
        places
    }

    pub fn is_ours(&self) -> bool {
        self.is_elevated == is_elevated()
    }

    fn mark(&self) -> String {
        format!(
            "{}{}",
            self.level,
            if self.is_elevated { ELEVATED } else { "" }
        )
    }

    pub fn file(&self) -> PathBuf {
        self.data.join(format!("keeper.{}", self.mark()))
    }

    pub fn pid(&self) -> io::Result<u32> {
        let known = std::fs::read_to_string(self.file())?;
        let pid = known.lines().nth(2).and_then(|pid| pid.parse().ok());
        pid.ok_or(io::ErrorKind::InvalidData.into())
    }

    pub fn end(&self) -> io::Result<()> {
        let pid = self.pid()?;
        let is_keeper = self.is_held()
            && pid != std::process::id()
            && system::lineage(pid)
                .first()
                .is_some_and(|(_, name)| name.to_lowercase().starts_with("lattice"));
        if !is_keeper {
            return Err(io::ErrorKind::NotFound.into());
        }
        system::end_now(pid)?;
        std::fs::remove_file(self.file())
    }

    pub fn lock(&self) -> String {
        let data = self.data.to_string_lossy().to_lowercase();
        let hash = system::sha256(data.as_bytes());
        let mark = hash[..12].iter().map(|byte| format!("{byte:02x}"));
        format!(
            "Local\\Project-Graphite.Lattice.keeper.{}.{}",
            self.mark(),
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
        create_apart(&line, DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
    }
}

pub fn create_apart(line: &str, flags: u32) -> io::Result<()> {
    create(line, flags | CREATE_BREAKAWAY_FROM_JOB).or_else(|_| create(line, flags))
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
