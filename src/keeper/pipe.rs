use crate::pipe::instance;
use crate::system::wide;
use std::fs::File;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED,
    GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
    WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, OPEN_EXISTING, ReadFile,
    SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT, WriteFile,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::ConnectNamedPipe;
use windows_sys::Win32::System::Threading::{
    CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects,
};

const PIECE: usize = 32 * 1024;
const BODY_LIMIT: Duration = Duration::from_secs(5);

pub struct Pipe {
    file: File,
    reads: OwnedHandle,
    writes: OwnedHandle,
    cut: OwnedHandle,
}

fn event() -> io::Result<OwnedHandle> {
    let event = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
    if event.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(event) })
}

fn overlapped(event: &OwnedHandle) -> OVERLAPPED {
    OVERLAPPED {
        hEvent: event.as_raw_handle(),
        ..Default::default()
    }
}

fn begun(done: i32) -> io::Result<()> {
    if done != 0 || unsafe { GetLastError() } == ERROR_IO_PENDING {
        return Ok(());
    }
    Err(io::Error::last_os_error())
}

pub fn frame(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(body.len() + 5);
    frame.push(kind);
    frame.extend((body.len() as u32).to_le_bytes());
    frame.extend(body);
    frame
}

impl Pipe {
    fn new(file: File) -> io::Result<Self> {
        Ok(Self {
            file,
            reads: event()?,
            writes: event()?,
            cut: event()?,
        })
    }

    pub fn listen(name: &str, is_first: bool) -> io::Result<Self> {
        let first = if is_first {
            FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            0
        };
        Self::new(instance(name, FILE_FLAG_OVERLAPPED | first, 64 * 1024)?)
    }

    pub fn accept(&self) -> io::Result<()> {
        let mut state = overlapped(&self.reads);
        if unsafe { ConnectNamedPipe(self.handle(), &mut state) } == 0 {
            match unsafe { GetLastError() } {
                ERROR_PIPE_CONNECTED | ERROR_NO_DATA => return Ok(()),
                ERROR_IO_PENDING => {}
                code => return Err(io::Error::from_raw_os_error(code as i32)),
            }
        }
        self.finished(&state, None).map(drop)
    }

    pub fn connect(name: &str, limit: Duration) -> io::Result<Self> {
        let started = Instant::now();
        loop {
            let handle = unsafe {
                CreateFileW(
                    wide(name).as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    ptr::null(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                    ptr::null_mut(),
                )
            };
            if handle != INVALID_HANDLE_VALUE {
                return Self::new(unsafe { File::from_raw_handle(handle) });
            }
            let problem = io::Error::last_os_error();
            if problem.raw_os_error() != Some(ERROR_PIPE_BUSY as i32) || started.elapsed() > limit {
                return Err(problem);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn handle(&self) -> HANDLE {
        self.file.as_raw_handle()
    }

    fn result(&self, state: &OVERLAPPED) -> io::Result<usize> {
        let mut moved = 0;
        if unsafe { GetOverlappedResult(self.handle(), state, &mut moved, 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(moved as usize)
    }

    fn waited(&self, state: &OVERLAPPED, limit: Option<Duration>) -> io::Result<Option<usize>> {
        const CUT: u32 = WAIT_OBJECT_0 + 1;
        let either = [state.hEvent, self.cut.as_raw_handle()];
        let wait = limit.map_or(INFINITE, |limit| limit.as_millis() as u32);
        match unsafe { WaitForMultipleObjects(2, either.as_ptr(), 0, wait) } {
            WAIT_OBJECT_0 => self.result(state).map(Some),
            WAIT_TIMEOUT => Ok(None),
            CUT => {
                unsafe { CancelIoEx(self.handle(), state) };
                self.result(state).ok();
                Err(io::ErrorKind::ConnectionAborted.into())
            }
            _ => panic!("{}", io::Error::last_os_error()),
        }
    }

    fn finished(&self, state: &OVERLAPPED, limit: Option<Duration>) -> io::Result<usize> {
        if let Some(moved) = self.waited(state, limit)? {
            return Ok(moved);
        }
        unsafe { CancelIoEx(self.handle(), state) };
        self.result(state)
            .map_err(|_| io::ErrorKind::TimedOut.into())
    }
    fn read_exact(&self, mut into: &mut [u8], limit: Option<Duration>) -> io::Result<()> {
        while !into.is_empty() {
            let mut state = overlapped(&self.reads);
            begun(unsafe {
                ReadFile(
                    self.handle(),
                    into.as_mut_ptr(),
                    into.len() as u32,
                    ptr::null_mut(),
                    &mut state,
                )
            })?;
            match self.finished(&state, limit)? {
                0 => return Err(io::ErrorKind::UnexpectedEof.into()),
                moved => into = &mut into[moved..],
            }
        }
        Ok(())
    }

    fn write_all(
        &self,
        mut bytes: &[u8],
        wait: impl Fn(&OVERLAPPED) -> io::Result<usize>,
    ) -> io::Result<()> {
        while !bytes.is_empty() {
            let mut state = overlapped(&self.writes);
            begun(unsafe {
                WriteFile(
                    self.handle(),
                    bytes.as_ptr(),
                    bytes.len().min(PIECE) as u32,
                    ptr::null_mut(),
                    &mut state,
                )
            })?;
            match wait(&state)? {
                0 => return Err(io::Error::from_raw_os_error(ERROR_BROKEN_PIPE as i32)),
                moved => bytes = &bytes[moved..],
            }
        }
        Ok(())
    }

    pub fn put(&self, frame: &[u8], limit: Duration) -> io::Result<()> {
        self.write_all(frame, |state| self.finished(state, Some(limit)))
    }

    pub fn put_slowly(&self, frame: &[u8], limit: Duration, is_late: impl Fn()) -> io::Result<()> {
        self.write_all(frame, |state| match self.waited(state, Some(limit))? {
            Some(moved) => Ok(moved),
            None => {
                is_late();
                self.finished(state, None)
            }
        })
    }

    pub fn send(&self, kind: u8, body: &[u8], limit: Duration) -> io::Result<()> {
        self.put(&frame(kind, body), limit)
    }

    pub fn receive(&self, limit: Option<Duration>, most: usize) -> io::Result<(u8, Vec<u8>)> {
        let mut head = [0; 5];
        self.read_exact(&mut head, limit)?;
        let [kind, length @ ..] = head;
        let length = u32::from_le_bytes(length) as usize;
        if length > most {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut body = vec![0; length];
        self.read_exact(&mut body, Some(limit.unwrap_or(BODY_LIMIT)))?;
        Ok((kind, body))
    }

    pub fn cut(&self) {
        unsafe { SetEvent(self.cut.as_raw_handle()) };
    }
}
