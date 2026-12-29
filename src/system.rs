use crate::agents::launch::{on_path, powershell_quoted};
use std::collections::HashMap;
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows_sys::Wdk::Storage::FileSystem::{
    FileProcessIdsUsingFileInformation, NtQueryInformationFile,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, FILETIME, INVALID_HANDLE_VALUE, STILL_ACTIVE,
    SYSTEMTIME, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_SHA256_ALG_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom, BCryptHash,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_READ_ATTRIBUTES, GetDriveTypeW};
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;
use windows_sys::Win32::System::LibraryLoader::{
    LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, SetDefaultDllDirectories,
};
use windows_sys::Win32::System::Power::{
    ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ, RRF_RT_REG_SZ, RegCloseKey, RegDeleteKeyValueW,
    RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, RegSetKeyValueW,
};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, GetCurrentThread, GetExitCodeProcess, GetProcessTimes, OpenMutexW,
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    SYNCHRONIZATION_SYNCHRONIZE, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL, TerminateProcess,
    WaitForSingleObject,
};
use windows_sys::Win32::System::Time::{
    FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_SHIFT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetSystemMetrics, GetWindowTextW, MB_ICONASTERISK, MB_ICONERROR,
    MB_ICONEXCLAMATION, MB_OK, MessageBoxW, SM_SHUTTINGDOWN,
};
use windows_sys::w;

pub const NAME: &str = "Windows";
pub const BIN: &str = "recycle bin";
pub const REVEAL: &str = "Show in Explorer";
pub const CHOOSE_FOLDER: &str = "Choose a folder on this PC…";
pub const ADD_FOLDER: &str = "Add a folder from this PC…";
pub const AT_SIGN_IN: &str = "At sign-in";
pub const LIKE_IT: &str = "System";
pub const USUAL_BROWSER: &str = "Windows default";
pub const KEEPS_SECRETS: &str = "Windows keeps it in Credential Manager.";
pub const WEB_ENGINE: &str = "Microsoft Edge WebView2 Runtime";
pub const GET_GIT: &str = "https://git-scm.com/downloads/win";
pub const RUNS_SLATE_AND_DUET: bool = true;
pub const SHELL_RUN: [&str; 3] = ["cmd.exe", "/d", "/c"];
pub const USUAL_SHELL: &str = "PowerShell";
pub const FONT: &str = "Segoe UI Variable Text";
pub const DISPLAY_FONT: &str = "Segoe UI Variable Display";
pub const MONO_FONT: &str = "Cascadia Mono";
pub const WINDOW_BUTTONS: f32 = 102.;

const DRIVE_REMOTE: u32 = 4;
const FILETIME_AT_1970_MS: u64 = 11_644_473_600_000;
const DAY: u64 = 864_000_000_000;
const TIME_TO_END: u32 = 5_000;
const MOST_USERS: usize = 256;
const BEACON: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Beacon";
const WSL: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "Lattice";

pub trait Quietly {
    fn quietly(&mut self) -> &mut Self;
}

impl Quietly for Command {
    fn quietly(&mut self) -> &mut Self {
        self.creation_flags(CREATE_NO_WINDOW)
    }
}

pub fn load_only_known_libraries() -> io::Result<()> {
    match unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_DEFAULT_DIRS) } {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

pub fn quoted(text: &str) -> String {
    powershell_quoted(text)
}

pub fn shell() -> String {
    on_path("pwsh").map_or_else(
        || "powershell.exe".to_owned(),
        |path| path.to_string_lossy().into_owned(),
    )
}

pub fn is_remote(path: &Path) -> bool {
    let drive = path.ancestors().last().unwrap_or(path);
    unsafe { GetDriveTypeW(wide(&drive.to_string_lossy()).as_ptr()) == DRIVE_REMOTE }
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
    let (path, name) = (wide(path), name.map(wide));
    let read = |into: *mut u16, size: &mut u32| unsafe {
        RegGetValueW(
            root,
            path.as_ptr(),
            name.as_ref().map_or(std::ptr::null(), |name| name.as_ptr()),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            into.cast(),
            size,
        )
    };
    let mut size = 0;
    if read(std::ptr::null_mut(), &mut size) != ERROR_SUCCESS {
        return None;
    }
    let mut text = vec![0u16; size as usize / 2 + 1];
    size = size_of_val(&*text) as u32;
    let read = read(text.as_mut_ptr(), &mut size);
    (read == ERROR_SUCCESS).then(|| {
        String::from_utf16_lossy(&text[..(size as usize / 2).saturating_sub(1)]).to_owned()
    })
}

pub fn registry_keys(root: HKEY, path: &str) -> Vec<String> {
    let mut key: HKEY = std::ptr::null_mut();
    let mut found = Vec::new();
    unsafe {
        if RegOpenKeyExW(root, wide(path).as_ptr(), 0, KEY_READ, &mut key) != ERROR_SUCCESS {
            return found;
        }
        for index in 0.. {
            let mut name = [0u16; 256];
            let mut length = name.len() as u32;
            if RegEnumKeyExW(
                key,
                index,
                name.as_mut_ptr(),
                &mut length,
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            ) != ERROR_SUCCESS
            {
                break;
            }
            found.push(String::from_utf16_lossy(&name[..length as usize]));
        }
        RegCloseKey(key);
    }
    found
}

pub fn keep_in_registry(path: &str, name: &str, text: &str) -> io::Result<()> {
    let text = wide(text);
    answer(unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            wide(path).as_ptr(),
            wide(name).as_ptr(),
            REG_SZ,
            text.as_ptr().cast(),
            size_of_val(text.as_slice()) as u32,
        )
    })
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

fn open(pid: u32, access: u32) -> Option<OwnedHandle> {
    let process = unsafe { OpenProcess(access, 0, pid) };
    (!process.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(process) })
}

pub fn is_running(pid: u32) -> bool {
    open(pid, PROCESS_QUERY_LIMITED_INFORMATION).is_some_and(|process| {
        let mut code = 0;
        let read = unsafe { GetExitCodeProcess(process.as_raw_handle(), &mut code) };
        read != 0 && code == STILL_ACTIVE as u32
    })
}

pub fn end_if_it_stays(pid: u32) {
    if let Some(process) = open(pid, PROCESS_SYNCHRONIZE | PROCESS_TERMINATE) {
        std::thread::spawn(move || unsafe {
            if WaitForSingleObject(process.as_raw_handle(), TIME_TO_END) == WAIT_TIMEOUT {
                TerminateProcess(process.as_raw_handle(), 1);
            }
        });
    }
}

pub fn end_now(pid: u32) -> io::Result<()> {
    let process =
        open(pid, PROCESS_SYNCHRONIZE | PROCESS_TERMINATE).ok_or_else(io::Error::last_os_error)?;
    unsafe {
        if TerminateProcess(process.as_raw_handle(), 1) == 0 {
            return Err(io::Error::last_os_error());
        }
        WaitForSingleObject(process.as_raw_handle(), TIME_TO_END);
    }
    Ok(())
}

pub fn created(pid: u32) -> Option<u64> {
    let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let mut times = [FILETIME::default(); 4];
    let [made, ended, kernel, user] = &mut times;
    let read = unsafe { GetProcessTimes(process.as_raw_handle(), made, ended, kernel, user) };
    (read != 0)
        .then(|| u64::from(times[0].dwHighDateTime) << 32 | u64::from(times[0].dwLowDateTime))
}

fn processes() -> Vec<PROCESSENTRY32W> {
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Vec::new();
    }
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut processes = Vec::new();
    let mut more = unsafe { Process32FirstW(snapshot, &mut entry) };
    while more != 0 {
        processes.push(entry);
        more = unsafe { Process32NextW(snapshot, &mut entry) };
    }
    unsafe { CloseHandle(snapshot) };
    processes
}

fn name(entry: &PROCESSENTRY32W) -> String {
    let name = entry.szExeFile.split(|&unit| unit == 0).next();
    String::from_utf16_lossy(name.unwrap_or_default())
}

pub fn lineage(pid: u32) -> Vec<(u32, String)> {
    climbed(pid, processes())
}

pub fn lineages(named: impl Fn(&str) -> bool) -> Vec<Vec<(u32, String)>> {
    let processes = processes();
    processes
        .iter()
        .filter(|entry| named(&name(entry)))
        .map(|entry| climbed(entry.th32ProcessID, processes.clone()))
        .collect()
}

fn climbed(pid: u32, processes: Vec<PROCESSENTRY32W>) -> Vec<(u32, String)> {
    let mut processes = processes
        .into_iter()
        .map(|entry| (entry.th32ProcessID, entry))
        .collect::<HashMap<_, _>>();
    let mut lineage = Vec::new();
    let mut child = pid;
    while let Some(entry) = processes.remove(&child) {
        lineage.push((child, name(&entry)));
        let parent = entry.th32ParentProcessID;
        if created(parent) > created(child) {
            break;
        }
        child = parent;
    }
    lineage
}

pub fn users_of(file: &Path) -> Vec<u32> {
    let mut asking = std::fs::OpenOptions::new();
    let Ok(file) = asking.access_mode(FILE_READ_ATTRIBUTES).open(file) else {
        return Vec::new();
    };
    let mut told = [0usize; MOST_USERS + 1];
    let status = unsafe {
        NtQueryInformationFile(
            file.as_raw_handle(),
            &mut IO_STATUS_BLOCK::default(),
            told.as_mut_ptr().cast(),
            size_of_val(&told) as u32,
            FileProcessIdsUsingFileInformation,
        )
    };
    let count = if status < 0 { 0 } else { told[0] as u32 };
    let users = told[1..].iter().take(count as usize);
    users.map(|pid| *pid as u32).collect()
}

pub fn has_children(pid: u32) -> bool {
    processes()
        .iter()
        .any(|entry| entry.th32ParentProcessID == pid)
}

pub fn distributions() -> Vec<String> {
    let text = |path: &str, name| registry_text(HKEY_CURRENT_USER, path, Some(name));
    let usual = text(WSL, "DefaultDistribution");
    let mut keys = registry_keys(HKEY_CURRENT_USER, WSL);
    keys.sort_by_key(|key| usual.as_ref() != Some(key));
    keys.iter()
        .filter_map(|key| text(&format!(r"{WSL}\{key}"), "DistributionName"))
        .collect()
}

pub fn named(start: &str) -> Vec<u32> {
    let start = start.encode_utf16().collect::<Vec<_>>();
    processes()
        .iter()
        .filter(|entry| entry.szExeFile.starts_with(&start))
        .map(|entry| entry.th32ProcessID)
        .collect()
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

fn local(ms: u64) -> SYSTEMTIME {
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        FileTimeToSystemTime(&ticks((ms + FILETIME_AT_1970_MS) * 10_000), &mut utc);
        SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local);
    }
    local
}

pub fn local_date(ms: u64) -> (i64, i64, i64) {
    date(&local(ms))
}

pub fn local_time(ms: u64) -> String {
    let at = local(ms);
    format!("{:02}:{:02}", at.wHour, at.wMinute)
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

pub fn is_ending() -> bool {
    unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) != 0 }
}

pub fn stay_awake(is_needed: bool) {
    let needs = if is_needed { ES_SYSTEM_REQUIRED } else { 0 };
    unsafe { SetThreadExecutionState(ES_CONTINUOUS | needs) };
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

pub fn front_title() -> String {
    let mut title = [0; 512];
    let length = unsafe {
        GetWindowTextW(
            GetForegroundWindow(),
            title.as_mut_ptr(),
            title.len() as i32,
        )
    };
    String::from_utf16_lossy(&title[..length.max(0) as usize])
}

pub fn shift_is_held() -> bool {
    unsafe { GetAsyncKeyState(i32::from(VK_SHIFT)) < 0 }
}

pub fn starts_at_sign_in() -> bool {
    registry_text(HKEY_CURRENT_USER, RUN, Some(RUN_NAME)).is_some()
}

pub fn start_at_sign_in(command: Option<(&Path, &str)>) -> io::Result<()> {
    match command {
        Some((program, argument)) => {
            let command = format!("\"{}\" {argument}", program.display());
            keep_in_registry(RUN, RUN_NAME, &command)
        }
        None => removed(unsafe {
            RegDeleteKeyValueW(
                HKEY_CURRENT_USER,
                wide(RUN).as_ptr(),
                wide(RUN_NAME).as_ptr(),
            )
        }),
    }
}

pub fn removed(code: u32) -> io::Result<()> {
    match code {
        ERROR_FILE_NOT_FOUND => Ok(()),
        code => answer(code),
    }
}

pub fn answer(code: u32) -> io::Result<()> {
    match code {
        ERROR_SUCCESS => Ok(()),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}
