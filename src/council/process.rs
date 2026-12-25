use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessBasicInformation};
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
};

const PARAMETERS: usize = 0x20;
const COMMAND_LINE: usize = 0x70;
const ENVIRONMENT: usize = 0x80;
const ENVIRONMENT_BYTES: usize = 0x3F0;
const TO_1970_MS: u64 = 11_644_473_600_000;

pub struct Process {
    pub pid: u32,
    pub parent: u32,
    pub name: String,
}

pub struct Details {
    pub command_line: String,
    pub environment: Vec<(String, String)>,
    pub started_ms: u64,
}

pub fn all() -> Vec<Process> {
    let mut found = Vec::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return found;
        }
        let mut entry = std::mem::zeroed::<PROCESSENTRY32W>();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry) != 0;
        while more {
            let length = entry.szExeFile.iter().position(|unit| *unit == 0);
            found.push(Process {
                pid: entry.th32ProcessID,
                parent: entry.th32ParentProcessID,
                name: String::from_utf16_lossy(&entry.szExeFile[..length.unwrap_or(0)])
                    .to_ascii_lowercase()
                    .trim_end_matches(".exe")
                    .to_owned(),
            });
            more = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
    }
    found
}

pub fn details(pid: u32) -> Option<Details> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid);
        if process.is_null() {
            return None;
        }
        let details = read(process);
        CloseHandle(process);
        details
    }
}

unsafe fn read(process: HANDLE) -> Option<Details> {
    let mut basic = [0usize; 6];
    let status = unsafe {
        NtQueryInformationProcess(
            process,
            ProcessBasicInformation,
            basic.as_mut_ptr().cast(),
            size_of_val(&basic) as u32,
            std::ptr::null_mut(),
        )
    };
    if status < 0 {
        return None;
    }
    let parameters = pointer(process, basic[1] + PARAMETERS)?;
    let length = bytes(process, parameters + COMMAND_LINE, 2)?;
    let command_line = bytes(
        process,
        pointer(process, parameters + COMMAND_LINE + 8)?,
        u16::from_le_bytes([length[0], length[1]]) as usize,
    )?;
    let environment = bytes(
        process,
        pointer(process, parameters + ENVIRONMENT)?,
        pointer(process, parameters + ENVIRONMENT_BYTES)?,
    )?;
    let mut times = [FILETIME::default(); 4];
    let [created, exited, kernel, user] = &mut times;
    if unsafe { GetProcessTimes(process, created, exited, kernel, user) } == 0 {
        return None;
    }
    let ticks = u64::from(times[0].dwHighDateTime) << 32 | u64::from(times[0].dwLowDateTime);
    Some(Details {
        command_line: String::from_utf16_lossy(&wide(&command_line)),
        environment: wide(&environment)
            .split(|unit| *unit == 0)
            .filter_map(|pair| {
                let pair = String::from_utf16_lossy(pair);
                let (name, value) = pair.split_once('=')?;
                Some((name.to_owned(), value.to_owned()))
            })
            .collect(),
        started_ms: (ticks / 10_000).saturating_sub(TO_1970_MS),
    })
}

fn wide(bytes: &[u8]) -> Vec<u16> {
    bytes
        .as_chunks()
        .0
        .iter()
        .copied()
        .map(u16::from_le_bytes)
        .collect()
}

fn pointer(process: HANDLE, at: usize) -> Option<usize> {
    let read = bytes(process, at, size_of::<usize>())?;
    Some(usize::from_le_bytes(read.try_into().ok()?))
}

fn bytes(process: HANDLE, at: usize, count: usize) -> Option<Vec<u8>> {
    let mut buffer = vec![0u8; count];
    let read = unsafe {
        ReadProcessMemory(
            process,
            at as *const _,
            buffer.as_mut_ptr().cast(),
            count,
            std::ptr::null_mut(),
        )
    };
    (read != 0).then_some(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_process_tells_how_it_was_started() {
        let own = std::process::id();
        assert!(all().iter().any(|process| process.pid == own));
        let details = details(own).unwrap();
        assert!(details.command_line.contains("lattice"));
        assert!(details.environment.contains(&(
            "USERPROFILE".to_owned(),
            std::env::var("USERPROFILE").unwrap()
        )));
        assert!(details.started_ms > 1_700_000_000_000);
    }
}
