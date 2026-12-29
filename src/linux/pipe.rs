use std::io;
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

pub type Pipe = UnixStream;

pub struct Listener(UnixListener);

pub fn name(data: &Path, _: &str) -> String {
    data.join("lattice.socket").display().to_string()
}

impl Listener {
    pub fn new(name: &str) -> io::Result<Self> {
        let _ = std::fs::remove_file(name);
        let listener = UnixListener::bind(name)?;
        std::fs::set_permissions(name, std::fs::Permissions::from_mode(0o600))?;
        Ok(Self(listener))
    }

    pub fn accept(&mut self) -> io::Result<Pipe> {
        self.0.accept().map(|(pipe, _)| pipe)
    }
}

pub fn connect(name: &str) -> io::Result<Pipe> {
    UnixStream::connect(name)
}

pub fn of_discord() -> Vec<String> {
    let folder = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"]
        .iter()
        .find_map(std::env::var_os)
        .map_or_else(|| PathBuf::from("/tmp"), PathBuf::from);
    ["", "app/com.discordapp.Discord", "snap.discord"]
        .iter()
        .flat_map(|inside| {
            let folder = folder.join(inside);
            (0..10).map(move |number| {
                let socket = folder.join(format!("discord-ipc-{number}"));
                socket.display().to_string()
            })
        })
        .collect()
}

pub fn finish(pipe: &Pipe) -> io::Result<()> {
    pipe.shutdown(Shutdown::Write)
}

pub fn is_gone(pipe: &Pipe) -> bool {
    let mut next = 0u8;
    let flags = libc::MSG_PEEK | libc::MSG_DONTWAIT;
    unsafe { libc::recv(pipe.as_raw_fd(), (&raw mut next).cast(), 1, flags) == 0 }
}

pub fn peer(pipe: &Pipe) -> io::Result<u32> {
    let mut peer = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut size = size_of::<libc::ucred>() as libc::socklen_t;
    let read = unsafe {
        libc::getsockopt(
            pipe.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut peer).cast(),
            &mut size,
        )
    };
    if read != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(peer.pid as u32)
}
