use std::io;
use std::net::Shutdown;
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
