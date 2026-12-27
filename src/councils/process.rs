use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessBasicInformation};
use windows_sys::Win32::Foundation::{FILETIME, HANDLE, LocalFree};
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
};
use windows_sys::Win32::UI::Shell::CommandLineToArgvW;

const PARAMETERS: usize = 0x20;
const FOLDER: usize = 0x38;
const COMMAND_LINE: usize = 0x70;
const ENVIRONMENT: usize = 0x80;
const ENVIRONMENT_BYTES: usize = 0x3F0;
const TO_1970_MS: u64 = 11_644_473_600_000;

pub struct Process(OwnedHandle, usize);

impl Process {
    pub fn open(pid: u32) -> Option<Self> {
        let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ;
        let process = unsafe { OpenProcess(access, 0, pid) };
        if process.is_null() {
            return None;
        }
        let process = unsafe { OwnedHandle::from_raw_handle(process) };
        let mut basic = [0usize; 6];
        let status = unsafe {
            NtQueryInformationProcess(
                process.as_raw_handle(),
                ProcessBasicInformation,
                basic.as_mut_ptr().cast(),
                size_of_val(&basic) as u32,
                std::ptr::null_mut(),
            )
        };
        if status < 0 {
            return None;
        }
        let parameters = pointer(process.as_raw_handle(), basic[1] + PARAMETERS)?;
        Some(Self(process, parameters))
    }

    pub fn started_ms(&self) -> Option<u64> {
        let mut times = [FILETIME::default(); 4];
        let [made, ended, kernel, user] = &mut times;
        let read = unsafe { GetProcessTimes(self.0.as_raw_handle(), made, ended, kernel, user) };
        let ticks = u64::from(times[0].dwHighDateTime) << 32 | u64::from(times[0].dwLowDateTime);
        (read != 0).then_some((ticks / 10_000).saturating_sub(TO_1970_MS))
    }

    pub fn words(&self) -> Option<Vec<String>> {
        let mut line = self.text(COMMAND_LINE)?;
        line.push(0);
        let mut count = 0;
        let words = unsafe { CommandLineToArgvW(line.as_ptr(), &mut count) };
        if words.is_null() {
            return None;
        }
        let split = (0..count as usize)
            .map(|at| unsafe {
                let word = *words.add(at);
                let length = (0..).take_while(|&unit| *word.add(unit) != 0).count();
                String::from_utf16_lossy(std::slice::from_raw_parts(word, length))
            })
            .collect();
        unsafe { LocalFree(words.cast()) };
        Some(split)
    }

    pub fn folder(&self) -> Option<PathBuf> {
        let folder = PathBuf::from(OsString::from_wide(&self.text(FOLDER)?));
        Some(folder.components().collect())
    }

    pub fn environment(&self) -> Option<Vec<String>> {
        let (process, parameters) = (self.0.as_raw_handle(), self.1);
        let environment = wide(
            process,
            pointer(process, parameters + ENVIRONMENT)?,
            pointer(process, parameters + ENVIRONMENT_BYTES)?,
        )?;
        let pairs = environment.split(|unit| *unit == 0);
        Some(pairs.map(String::from_utf16_lossy).collect())
    }

    fn text(&self, at: usize) -> Option<Vec<u16>> {
        let process = self.0.as_raw_handle();
        let length = wide(process, self.1 + at, 2)?[0];
        wide(process, pointer(process, self.1 + at + 8)?, length.into())
    }
}

fn pointer(process: HANDLE, at: usize) -> Option<usize> {
    let mut found = 0usize;
    read(process, at, (&raw mut found).cast(), size_of::<usize>()).then_some(found)
}

fn wide(process: HANDLE, at: usize, bytes: usize) -> Option<Vec<u16>> {
    let mut units = vec![0u16; bytes / 2];
    read(process, at, units.as_mut_ptr().cast(), units.len() * 2).then_some(units)
}

fn read(process: HANDLE, at: usize, into: *mut std::ffi::c_void, bytes: usize) -> bool {
    let read = unsafe { ReadProcessMemory(process, at as *const _, into, bytes, &mut 0) };
    read != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_process_tells_how_it_was_started() {
        let own = Process::open(std::process::id()).unwrap();
        assert_eq!(own.words().unwrap(), std::env::args().collect::<Vec<_>>());
        assert_eq!(own.folder(), std::env::current_dir().ok());
        assert!(own.started_ms().unwrap() > 1_700_000_000_000);
        let path = std::env::var("PATH").unwrap();
        let path = format!("PATH={path}").to_lowercase();
        let environment = own.environment().unwrap();
        assert!(environment.iter().any(|pair| pair.to_lowercase() == path));
    }
}
