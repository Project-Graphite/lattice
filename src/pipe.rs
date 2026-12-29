use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::Path;
use std::ptr;
use windows_sys::Win32::Foundation::{
    ERROR_NO_DATA, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE, LocalFree,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_UNLIMITED_INSTANCES, PeekNamedPipe,
};
use windows_sys::w;

pub type Pipe = File;

pub struct Listener {
    name: String,
    waiting: File,
}

pub fn name(_: &Path, random: &str) -> String {
    format!(r"\\.\pipe\lattice-{random}")
}

impl Listener {
    pub fn new(name: &str) -> io::Result<Self> {
        Ok(Self {
            name: name.to_owned(),
            waiting: instance(name, FILE_FLAG_FIRST_PIPE_INSTANCE, 4 * 1024)?,
        })
    }

    pub fn accept(&mut self) -> io::Result<Pipe> {
        opened(&self.waiting)?;
        Ok(std::mem::replace(
            &mut self.waiting,
            instance(&self.name, 0, 4 * 1024)?,
        ))
    }
}

pub fn connect(name: &str) -> io::Result<Pipe> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(SECURITY_IDENTIFICATION)
        .open(name)
}

pub fn of_discord() -> Vec<String> {
    (0..10)
        .map(|number| format!(r"\\.\pipe\discord-ipc-{number}"))
        .collect()
}

pub fn finish(pipe: &Pipe) -> io::Result<()> {
    pipe.sync_all()
}

pub fn is_gone(pipe: &Pipe) -> bool {
    unsafe {
        PeekNamedPipe(
            pipe.as_raw_handle(),
            ptr::null_mut(),
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        ) == 0
    }
}

pub fn peer(pipe: &Pipe) -> io::Result<u32> {
    let mut pid = 0;
    if unsafe { GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut pid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(pid)
}

pub fn instance(name: &str, flags: u32, takes: u32) -> io::Result<File> {
    let name = name.encode_utf16().chain([0]).collect::<Vec<_>>();
    unsafe {
        let mut only_the_owner = ptr::null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            w!("D:P(A;;GA;;;OW)"),
            SDDL_REVISION_1,
            &mut only_the_owner,
            ptr::null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let pipe = CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | flags,
            PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            64 * 1024,
            takes,
            0,
            &SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: only_the_owner,
                bInheritHandle: 0,
            },
        );
        let problem = io::Error::last_os_error();
        LocalFree(only_the_owner);
        if pipe == INVALID_HANDLE_VALUE {
            Err(problem)
        } else {
            Ok(File::from_raw_handle(pipe))
        }
    }
}

fn opened(pipe: &File) -> io::Result<()> {
    if unsafe { ConnectNamedPipe(pipe.as_raw_handle(), ptr::null_mut()) } != 0 {
        return Ok(());
    }
    let problem = io::Error::last_os_error();
    match problem.raw_os_error().map(|code| code as u32) {
        Some(ERROR_PIPE_CONNECTED | ERROR_NO_DATA) => Ok(()),
        _ => Err(problem),
    }
}
