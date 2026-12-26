use std::io;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
};
#[cfg(test)]
use windows_sys::Win32::System::Threading::GetCurrentProcess;
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME,
};

pub struct Tree(HANDLE);

unsafe impl Send for Tree {}

impl Tree {
    pub fn end(&self) {
        unsafe { TerminateJobObject(self.0, 1) };
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

pub struct Running {
    child: Child,
    tree: Tree,
}

impl Running {
    pub fn errors(&mut self) -> Option<ChildStderr> {
        self.child.stderr.take()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.tree.end();
        let _ = self.child.wait();
    }
}

pub fn start(
    program: &Path,
    args: &[String],
    folder: &Path,
) -> io::Result<(Running, ChildStdin, ChildStdout)> {
    start_with(program, args, folder, Stdio::null())
}

pub fn start_with(
    program: &Path,
    args: &[String],
    folder: &Path,
    errors: Stdio,
) -> io::Result<(Running, ChildStdin, ChildStdout)> {
    let mut command = Command::new(program);
    command.args(args).current_dir(folder);
    start_command(command, errors)
}

pub fn start_command(
    mut command: Command,
    errors: Stdio,
) -> io::Result<(Running, ChildStdin, ChildStdout)> {
    command
        .env("NoDefaultCurrentDirectoryInExePath", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(errors);
    let (mut child, tree) = start_within(&mut command, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)?;
    let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        unreachable!("both were asked for as pipes");
    };
    Ok((Running { child, tree }, input, output))
}

pub fn start_tree(command: &mut Command) -> io::Result<(Child, Tree)> {
    start_within(command, JOB_OBJECT_LIMIT_BREAKAWAY_OK)
}

fn job(limit: JOB_OBJECT_LIMIT) -> io::Result<Tree> {
    let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if job.is_null() {
        return Err(io::Error::last_os_error());
    }
    let tree = Tree(job);
    let mut limits = unsafe { std::mem::zeroed::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() };
    limits.BasicLimitInformation.LimitFlags = limit;
    let limited = unsafe {
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        )
    };
    if limited == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(tree)
}

#[cfg(test)]
pub fn end_all_with_the_tests() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let tree = job(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK).unwrap();
        let assigned = unsafe { AssignProcessToJobObject(tree.0, GetCurrentProcess()) };
        assert_ne!(assigned, 0, "{}", io::Error::last_os_error());
        std::mem::forget(tree);
    });
}

fn start_within(command: &mut Command, limit: JOB_OBJECT_LIMIT) -> io::Result<(Child, Tree)> {
    let tree = job(limit)?;
    let mut child = command
        .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED)
        .spawn()?;
    if unsafe { AssignProcessToJobObject(tree.0, child.as_raw_handle()) } == 0 {
        let error = io::Error::last_os_error();
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    resume(child.id());
    Ok((child, tree))
}

fn resume(process: u32) {
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return;
        }
        let mut entry = std::mem::zeroed::<THREADENTRY32>();
        entry.dwSize = size_of::<THREADENTRY32>() as u32;
        let mut more = Thread32First(snapshot, &mut entry) != 0;
        while more {
            if entry.th32OwnerProcessID == process {
                let thread = OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID);
                if !thread.is_null() {
                    ResumeThread(thread);
                    CloseHandle(thread);
                }
            }
            more = Thread32Next(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::time::{Duration, Instant};

    #[test]
    fn dropping_a_server_stops_what_it_started_too() {
        let folder = std::env::temp_dir();
        let shell = std::env::var_os("ComSpec").unwrap();
        let args = ["/c", "echo ready& ping -n 60 127.0.0.1 >nul"].map(str::to_owned);
        let (running, _input, mut output) = start(Path::new(&shell), &args, &folder).unwrap();
        let mut ready = [0; 5];
        output.read_exact(&mut ready).unwrap();
        assert_eq!(&ready, b"ready");
        let started = Instant::now();
        drop(running);
        output.read_to_end(&mut Vec::new()).unwrap();
        assert!(started.elapsed() < Duration::from_secs(20));
    }
}
