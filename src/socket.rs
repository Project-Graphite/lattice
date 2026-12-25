use std::io;
use std::net::TcpStream;
use std::os::windows::io::{AsRawSocket, FromRawSocket, OwnedSocket, RawSocket};
use std::ptr;
use std::sync::Once;
use windows_sys::Win32::Networking::WinSock::{
    AF_UNIX, INVALID_SOCKET, SOCK_STREAM, SOCKADDR, SOCKADDR_UN, SOCKET, SOMAXCONN,
    WSA_FLAG_NO_HANDLE_INHERIT, WSA_FLAG_OVERLAPPED, WSADATA, WSASocketW, WSAStartup, accept, bind,
    connect as join, listen,
};

pub type Stream = TcpStream;

pub struct Listener(OwnedSocket);

impl Listener {
    pub fn new(name: &str) -> io::Result<Self> {
        let socket = at(name, bind)?;
        done(unsafe { listen(socket.as_raw_socket() as SOCKET, SOMAXCONN as i32) })?;
        Ok(Self(socket))
    }

    pub fn accept(&mut self) -> io::Result<Stream> {
        let listening = self.0.as_raw_socket() as SOCKET;
        opened(unsafe { accept(listening, ptr::null_mut(), ptr::null_mut()) }).map(Stream::from)
    }
}

pub fn connect(name: &str) -> io::Result<Stream> {
    at(name, join).map(Stream::from)
}

fn at(
    name: &str,
    put: unsafe extern "system" fn(SOCKET, *const SOCKADDR, i32) -> i32,
) -> io::Result<OwnedSocket> {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        unsafe { WSAStartup(0x0202, &mut WSADATA::default()) };
    });
    let mut address = SOCKADDR_UN {
        sun_family: AF_UNIX,
        ..SOCKADDR_UN::default()
    };
    if name.len() >= address.sun_path.len() {
        return Err(io::ErrorKind::InvalidFilename.into());
    }
    for (to, from) in address.sun_path.iter_mut().zip(name.bytes()) {
        *to = from as i8;
    }
    let socket = opened(unsafe {
        WSASocketW(
            i32::from(AF_UNIX),
            SOCK_STREAM,
            0,
            ptr::null(),
            0,
            WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT,
        )
    })?;
    done(unsafe {
        put(
            socket.as_raw_socket() as SOCKET,
            (&raw const address).cast(),
            size_of::<SOCKADDR_UN>() as i32,
        )
    })?;
    Ok(socket)
}

fn opened(socket: SOCKET) -> io::Result<OwnedSocket> {
    if socket == INVALID_SOCKET {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedSocket::from_raw_socket(socket as RawSocket) })
}

fn done(answer: i32) -> io::Result<()> {
    if answer == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
