use super::PAGES;
use crate::councils::is_agent;
use crate::system::{registry_text, wide};
use crate::versions;
use std::ffi::c_void;
use std::path::Path;
use std::ptr::{copy_nonoverlapping, null};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::System::Diagnostics::Debug::{
    IMAGE_DIRECTORY_ENTRY_IAT, ImageDirectoryEntryToData,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;
use windows_sys::Win32::System::Threading::{
    PROCESS_INFORMATION, STARTF_TITLEISAPPID, STARTUPINFOEXW, STARTUPINFOW,
};
use windows_sys::core::{BOOL, PCWSTR, PWSTR};
use windows_sys::{s, w};

const RUNTIME: &str =
    r"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\ClientState\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
const TURNED_OFF: &str = "--disable-features=";

type Start = unsafe extern "system" fn(
    PCWSTR,
    PWSTR,
    *const SECURITY_ATTRIBUTES,
    *const SECURITY_ATTRIBUTES,
    BOOL,
    u32,
    *const c_void,
    PCWSTR,
    *const STARTUPINFOW,
    *mut PROCESS_INFORMATION,
) -> BOOL;

pub static NAMES_PAGES: AtomicBool = AtomicBool::new(false);
static KNOWN: OnceLock<(Start, Vec<u16>)> = OnceLock::new();

pub fn name_agents() {
    redirect(unsafe { GetModuleHandleW(null()) });
}

pub fn name_pages() {
    if !NAMES_PAGES.load(Ordering::Relaxed) {
        return;
    }
    if let Some(folder) = registry_text(HKEY_LOCAL_MACHINE, RUNTIME, Some("EBWebView")) {
        let library = format!(r"{folder}\EBWebView\x64\EmbeddedBrowserWebView.dll");
        redirect(unsafe { LoadLibraryW(wide(&library).as_ptr()) });
    }
}

fn redirect(module: HMODULE) {
    let Some(real) = real().filter(|_| !module.is_null()) else {
        return;
    };
    let mut size = 0;
    let table =
        unsafe { ImageDirectoryEntryToData(module, true, IMAGE_DIRECTORY_ENTRY_IAT, &mut size) };
    if table.is_null() {
        return;
    }
    for at in 0..size as usize / size_of::<usize>() {
        let mut access = 0;
        unsafe {
            let slot = table.cast::<usize>().add(at);
            if *slot == real as usize
                && VirtualProtect(slot.cast(), size_of::<usize>(), PAGE_READWRITE, &mut access) != 0
            {
                AtomicUsize::from_ptr(slot).store(start as *const () as usize, Ordering::Release);
                VirtualProtect(slot.cast(), size_of::<usize>(), access, &mut access);
            }
        }
    }
}

fn real() -> Option<Start> {
    if let Some((real, _)) = KNOWN.get() {
        return Some(*real);
    }
    let own = wide(&versions::program().ok()?.to_string_lossy());
    let real = unsafe {
        let found = GetProcAddress(GetModuleHandleW(w!("kernel32.dll")), s!("CreateProcessW"))?;
        std::mem::transmute::<unsafe extern "system" fn() -> isize, Start>(found)
    };
    Some(KNOWN.get_or_init(|| (real, own)).0)
}

unsafe extern "system" fn start(
    program: PCWSTR,
    line: PWSTR,
    process: *const SECURITY_ATTRIBUTES,
    thread: *const SECURITY_ATTRIBUTES,
    inherits: BOOL,
    flags: u32,
    environment: *const c_void,
    folder: PCWSTR,
    startup: *const STARTUPINFOW,
    made: *mut PROCESS_INFORMATION,
) -> BOOL {
    let Some((real, own)) = KNOWN.get() else {
        return 0;
    };
    let mut named = STARTUPINFOEXW::default();
    let (size, title) = unsafe { ((*startup).cb as usize, (*startup).lpTitle) };
    let fits = [size_of::<STARTUPINFOW>(), size_of::<STARTUPINFOEXW>()].contains(&size);
    let ours = (fits && title.is_null() && !line.is_null())
        .then(|| unsafe { windows_core::PCWSTR(line).to_string() }.ok())
        .flatten()
        .and_then(|line| as_ours(&line));
    let mut ours = ours.as_deref().map(wide);
    let (line, startup) = match &mut ours {
        Some(ours) => {
            unsafe { copy_nonoverlapping(startup.cast::<u8>(), (&raw mut named).cast(), size) };
            named.StartupInfo.lpTitle = own.as_ptr().cast_mut();
            named.StartupInfo.dwFlags |= STARTF_TITLEISAPPID;
            (ours.as_mut_ptr(), &raw const named.StartupInfo)
        }
        None => (line, startup),
    };
    unsafe {
        real(
            program,
            line,
            process,
            thread,
            inherits,
            flags,
            environment,
            folder,
            startup,
            made,
        )
    }
}

fn as_ours(line: &str) -> Option<String> {
    let end = line.to_ascii_lowercase().find(".exe")? + ".exe".len();
    let name = Path::new(line[..end].trim_start_matches('"')).file_name()?;
    if name == PAGES {
        let inside = format!("{TURNED_OFF}AudioServiceOutOfProcess,");
        return line
            .contains(TURNED_OFF)
            .then(|| line.replacen(TURNED_OFF, &inside, 1));
    }
    is_agent(name.to_str()?).then(|| line.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agents_and_pages_start_as_lattice() {
        for line in [
            r"C:\Users\me\.local\bin\claude.exe --resume abc",
            r#""C:\Users\me and you\.codex\bin\codex.exe" app-server"#,
            r"C:\Users\me and you\agy.exe",
        ] {
            assert_eq!(as_ours(line).as_deref(), Some(line));
        }
        assert_eq!(
            as_ours(
                r#""C:\WebView\msedgewebview2.exe" --noerrdialogs --disable-features=a,b --lang=en"#
            )
            .as_deref(),
            Some(
                r#""C:\WebView\msedgewebview2.exe" --noerrdialogs --disable-features=AudioServiceOutOfProcess,a,b --lang=en"#
            )
        );
    }

    #[test]
    fn other_programs_start_as_themselves() {
        for line in [
            "",
            "git status",
            r"C:\Windows\System32\cmd.exe /c C:\npm\claude.cmd",
            r"pwsh.exe -NoLogo",
            r"wsl.exe -d Ubuntu --exec bash -lic claude",
            r"C:\tools\not-claude.exe",
            r#""C:\WebView\msedgewebview2.exe" --type=crashpad-handler"#,
        ] {
            assert_eq!(as_ours(line), None, "{line}");
        }
    }
}
