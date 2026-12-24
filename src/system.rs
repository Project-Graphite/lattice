use crate::agents::launch::{on_path, powershell_quoted};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, FILETIME, HANDLE, INVALID_HANDLE_VALUE,
    NO_ERROR, STILL_ACTIVE, SYSTEMTIME, WAIT_TIMEOUT,
};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCP_STATE_LISTEN, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID,
    TCP_TABLE_OWNER_PID_LISTENER,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_SHA256_ALG_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom, BCryptHash,
};
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
    RegSetKeyValueW,
};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::{
    CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, GetCurrentThread, GetExitCodeProcess,
    GetProcessTimes, OpenMutexW, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, SYNCHRONIZATION_SYNCHRONIZE, SetThreadPriority,
    THREAD_PRIORITY_BELOW_NORMAL, TerminateProcess, WaitForSingleObject,
};
use windows_sys::Win32::System::Time::{
    FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_SHIFT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MB_ICONASTERISK, MB_ICONERROR, MB_ICONEXCLAMATION, MB_OK, MessageBoxW,
};
use windows_sys::core::PCWSTR;
use windows_sys::w;

pub const NAME: &str = "Windows";
pub const BIN: &str = "recycle bin";
pub const REVEAL: &str = "Show in Explorer";
pub const AT_SIGN_IN: &str = "With Windows";
pub const LIKE_IT: &str = "Like Windows";
pub const USUAL_BROWSER: &str = "Windows default";
pub const KEEPS_SECRETS: &str = "Windows keeps it in Credential Manager.";
pub const WEB_ENGINE: &str = "The WebView2 runtime of Windows";
pub const GET_GIT: &str = "https://git-scm.com/downloads/win";
pub const RUNS_SLATE: bool = true;
pub const POWERSHELL: &str = "powershell.exe";
pub const SHELL_RUN: [&str; 3] = ["cmd.exe", "/d", "/c"];
pub const USUAL_SHELL: &str = "PowerShell";
pub const FONT: &str = "Segoe UI Variable Text";
pub const DISPLAY_FONT: &str = "Segoe UI Variable Display";
pub const MONO_FONT: &str = "Cascadia Mono";
pub const WINDOW_BUTTONS: f32 = 102.;

const FILETIME_AT_1970_MS: u64 = 11_644_473_600_000;
const DAY: u64 = 864_000_000_000;
const SHARE_ALL: u32 = 7;
const TIME_TO_END: u32 = 5_000;
const BEACON: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Beacon";
const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const RUN_NAME: PCWSTR = w!("Lattice");

pub trait Quietly {
    fn quietly(&mut self) -> &mut Self;
    fn on_its_own(&mut self) -> &mut Self;
}

impl Quietly for Command {
    fn quietly(&mut self) -> &mut Self {
        self.creation_flags(CREATE_NO_WINDOW)
    }

    fn on_its_own(&mut self) -> &mut Self {
        self.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP)
    }
}

pub fn quoted(text: &str) -> String {
    powershell_quoted(text)
}

pub fn shell() -> String {
    on_path("pwsh").map_or_else(
        || POWERSHELL.to_owned(),
        |path| path.to_string_lossy().into_owned(),
    )
}

pub fn beacon_is_open() -> bool {
    let separate = ["LATTICE_DATA", "BEACON_HOME"]
        .iter()
        .all(|name| std::env::var_os(name).is_some());
    if separate {
        return false;
    }
    unsafe {
        let running = OpenMutexW(
            SYNCHRONIZATION_SYNCHRONIZE,
            0,
            w!("com.project-graphite.beacon-sim"),
        );
        !running.is_null() && CloseHandle(running) != 0
    }
}

pub fn beacon_is_installed() -> bool {
    registry_text(HKEY_CURRENT_USER, BEACON, Some("InstallLocation")).is_some_and(|folder| {
        Path::new(folder.trim_matches('"'))
            .join("beacon-app.exe")
            .is_file()
    })
}

pub fn registry_text(root: HKEY, path: &str, name: Option<&str>) -> Option<String> {
    let mut text = [0u16; 1024];
    let mut size = size_of_val(&text) as u32;
    let name = name.map(wide);
    let read = unsafe {
        RegGetValueW(
            root,
            wide(path).as_ptr(),
            name.as_ref().map_or(std::ptr::null(), |name| name.as_ptr()),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            text.as_mut_ptr().cast(),
            &mut size,
        )
    };
    (read == ERROR_SUCCESS).then(|| {
        String::from_utf16_lossy(&text[..(size as usize / 2).saturating_sub(1)]).to_owned()
    })
}

pub fn open_shared(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .share_mode(SHARE_ALL)
        .open(path)
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub fn candidates(folder: &Path, name: &str, endings: &[&str]) -> Vec<PathBuf> {
    endings
        .iter()
        .map(|end| folder.join(format!("{name}.{end}")))
        .collect()
}

pub fn is_program(path: &Path) -> bool {
    path.is_file()
}

pub fn folded(name: &str) -> String {
    name.to_lowercase()
}

pub fn data(name: &str) -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(name))
}

pub fn home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(PathBuf::from)
}

pub fn editor(home: &Path) -> PathBuf {
    ["AppData", "Roaming", "Code", "User"]
        .iter()
        .fold(home.to_owned(), |path, part| path.join(part))
}

pub fn run_at_low_priority() {
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
}

pub fn is_running(pid: u32) -> bool {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return false;
        }
        let mut code = 0;
        let read = GetExitCodeProcess(process, &mut code) != 0;
        CloseHandle(process);
        read && code == STILL_ACTIVE as u32
    }
}

pub fn end(pid: u32) {
    unsafe {
        let process = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if !process.is_null() {
            TerminateProcess(process, 1);
            CloseHandle(process);
        }
    }
}

pub fn end_if_it_stays(pid: u32) {
    let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, 0, pid) } as usize;
    if process == 0 {
        return;
    }
    std::thread::spawn(move || {
        let process = process as HANDLE;
        unsafe {
            if WaitForSingleObject(process, TIME_TO_END) == WAIT_TIMEOUT {
                TerminateProcess(process, 1);
            }
            CloseHandle(process);
        }
    });
}

fn created(pid: u32) -> Option<u64> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut times = [FILETIME::default(); 4];
        let [made, ended, kernel, user] = &mut times;
        let read = GetProcessTimes(process, made, ended, kernel, user) != 0;
        CloseHandle(process);
        read.then(|| u64::from(times[0].dwHighDateTime) << 32 | u64::from(times[0].dwLowDateTime))
    }
}

pub fn lineage(pid: u32) -> Vec<(u32, String)> {
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Vec::new();
    }
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut processes = HashMap::new();
    let mut more = unsafe { Process32FirstW(snapshot, &mut entry) };
    while more != 0 {
        let name = entry.szExeFile.split(|&unit| unit == 0).next();
        processes.insert(
            entry.th32ProcessID,
            (
                entry.th32ParentProcessID,
                String::from_utf16_lossy(name.unwrap_or_default()),
            ),
        );
        more = unsafe { Process32NextW(snapshot, &mut entry) };
    }
    unsafe { CloseHandle(snapshot) };
    let mut lineage = Vec::new();
    let mut child = pid;
    while let Some((parent, name)) = processes.remove(&child) {
        lineage.push((child, name));
        if !matches!((created(parent), created(child)), (Some(first), Some(then)) if first <= then)
        {
            break;
        }
        child = parent;
    }
    lineage
}

pub fn has_children(pid: u32) -> bool {
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return false;
    }
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut more = unsafe { Process32FirstW(snapshot, &mut entry) };
    let mut found = false;
    while more != 0 && !found {
        found = entry.th32ParentProcessID == pid;
        more = unsafe { Process32NextW(snapshot, &mut entry) };
    }
    unsafe { CloseHandle(snapshot) };
    found
}

pub fn listeners() -> HashMap<u16, u32> {
    let mut found = HashMap::new();
    for (family, row) in [
        (AF_INET, size_of::<MIB_TCPROW_OWNER_PID>()),
        (AF_INET6, size_of::<MIB_TCP6ROW_OWNER_PID>()),
    ] {
        let mut size = 0;
        let mut table = Vec::<u32>::new();
        loop {
            let result = unsafe {
                GetExtendedTcpTable(
                    table.as_mut_ptr().cast(),
                    &mut size,
                    0,
                    family.into(),
                    TCP_TABLE_OWNER_PID_LISTENER,
                    0,
                )
            };
            if result == NO_ERROR || table.len() * 4 >= size as usize {
                break;
            }
            table.resize(size as usize / 4 + 64, 0);
            size = (table.len() * 4) as u32;
        }
        let Some(&count) = table.first() else {
            continue;
        };
        for index in 0..count as usize {
            let start = unsafe { table.as_ptr().cast::<u8>().add(4 + index * row) };
            let (state, port, pid) = unsafe {
                if family == AF_INET {
                    let row = start.cast::<MIB_TCPROW_OWNER_PID>().read_unaligned();
                    (row.dwState, row.dwLocalPort, row.dwOwningPid)
                } else {
                    let row = start.cast::<MIB_TCP6ROW_OWNER_PID>().read_unaligned();
                    (row.dwState, row.dwLocalPort, row.dwOwningPid)
                }
            };
            if state == MIB_TCP_STATE_LISTEN as u32 {
                found.insert((port as u16).swap_bytes(), pid);
            }
        }
    }
    found
}

pub fn random(bytes: &mut [u8]) -> io::Result<()> {
    let filled = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            bytes.as_mut_ptr(),
            bytes.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if filled == 0 {
        Ok(())
    } else {
        Err(io::Error::other("Windows gave no random bytes"))
    }
}

pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    let mut hash = [0u8; 32];
    let status = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            std::ptr::null(),
            0,
            bytes.as_ptr(),
            bytes.len() as u32,
            hash.as_mut_ptr(),
            hash.len() as u32,
        )
    };
    assert_eq!(status, 0, "Windows can hash");
    hash
}

fn ticks(ticks: u64) -> FILETIME {
    FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    }
}

fn date(time: &SYSTEMTIME) -> (i64, i64, i64) {
    (
        i64::from(time.wYear),
        i64::from(time.wMonth),
        i64::from(time.wDay),
    )
}

pub fn local_date(ms: u64) -> (i64, i64, i64) {
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        FileTimeToSystemTime(&ticks((ms + FILETIME_AT_1970_MS) * 10_000), &mut utc);
        SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local);
    }
    date(&local)
}

pub fn date_in(days: u64) -> (i64, i64, i64) {
    let mut now = SYSTEMTIME::default();
    let mut file = FILETIME::default();
    unsafe {
        GetLocalTime(&mut now);
        SystemTimeToFileTime(&now, &mut file);
    }
    let later = (u64::from(file.dwHighDateTime) << 32 | u64::from(file.dwLowDateTime)) + days * DAY;
    unsafe { FileTimeToSystemTime(&ticks(later), &mut now) };
    date(&now)
}

pub fn beep(waiting: bool) {
    unsafe {
        MessageBeep(if waiting {
            MB_ICONEXCLAMATION
        } else {
            MB_ICONASTERISK
        })
    };
}

pub fn tell(problem: &str) {
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            wide(problem).as_ptr(),
            w!("Lattice"),
            MB_OK | MB_ICONERROR,
        )
    };
}

pub fn shift_is_held() -> bool {
    unsafe { GetAsyncKeyState(i32::from(VK_SHIFT)) < 0 }
}

pub fn starts_at_sign_in() -> bool {
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            RUN_NAME,
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        ) == ERROR_SUCCESS
    }
}

pub fn start_at_sign_in(command: Option<(&Path, &str)>) -> io::Result<()> {
    let code = unsafe {
        if let Some((program, argument)) = command {
            let command = wide(&format!("\"{}\" {argument}", program.display()));
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN,
                RUN_NAME,
                REG_SZ,
                command.as_ptr().cast(),
                size_of_val(command.as_slice()) as u32,
            )
        } else {
            match RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, RUN_NAME) {
                ERROR_FILE_NOT_FOUND => ERROR_SUCCESS,
                code => code,
            }
        }
    };
    answer(code)
}

pub fn answer(code: u32) -> io::Result<()> {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32))
    }
}
