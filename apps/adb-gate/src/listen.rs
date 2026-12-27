// SPDX-License-Identifier: AGPL-3.0-only

//! The gate's listening socket: on this machine's IPv4 loopback address alone, as adb's own server
//! listens, and on Windows with the option by which no other socket binds the same port beside it,
//! whatever options that one asks for. No child of the gate would inherit it.

use std::io;
use std::net::TcpListener;

/// Listens alone on `port` of 127.0.0.1; 0 leaves the port to the system.
#[cfg(windows)]
pub(crate) fn alone_on(port: u16) -> io::Result<TcpListener> {
    use std::mem::size_of;
    use std::os::windows::io::{FromRawSocket, RawSocket};
    use std::ptr::null;
    use windows_sys::Win32::Networking::WinSock::{
        AF_INET, INVALID_SOCKET, IPPROTO_TCP, SO_EXCLUSIVEADDRUSE, SOCK_STREAM, SOCKADDR,
        SOCKADDR_IN, SOL_SOCKET, WSA_FLAG_NO_HANDLE_INHERIT, WSA_FLAG_OVERLAPPED, WSADATA,
        WSASocketW, WSAStartup, bind, listen, setsockopt,
    };
    /// Winsock 2.2, which the standard library asks for too.
    const VERSION: u16 = 0x0202;
    /// How many connections wait to be taken, as the standard library has it.
    const BACKLOG: i32 = 128;

    let mut data = WSADATA::default();
    // SAFETY: a writable structure. The start is never undone: the gate needs Winsock to its end.
    let started = unsafe { WSAStartup(VERSION, &mut data) };
    if started != 0 {
        return Err(io::Error::from_raw_os_error(started));
    }
    // SAFETY: no protocol structure is given.
    let socket = unsafe {
        WSASocketW(
            i32::from(AF_INET),
            SOCK_STREAM,
            IPPROTO_TCP,
            null(),
            0,
            WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT,
        )
    };
    if socket == INVALID_SOCKET {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the socket was made right above and nothing else holds it; from here on its drop closes
    // it.
    let listener = unsafe { TcpListener::from_raw_socket(socket as RawSocket) };
    let alone: i32 = 1;
    // SAFETY: a live socket and a value of the size given.
    let set = unsafe {
        setsockopt(
            socket,
            SOL_SOCKET,
            SO_EXCLUSIVEADDRUSE,
            (&raw const alone).cast::<u8>(),
            size_of::<i32>() as i32,
        )
    };
    if set != 0 {
        return Err(io::Error::last_os_error());
    }
    let mut address = SOCKADDR_IN {
        sin_family: AF_INET,
        sin_port: port.to_be(),
        ..SOCKADDR_IN::default()
    };
    address.sin_addr.S_un.S_addr = u32::from_ne_bytes([127, 0, 0, 1]);
    // SAFETY: a live socket and an IPv4 address of the size given.
    let bound = unsafe {
        bind(
            socket,
            (&raw const address).cast::<SOCKADDR>(),
            size_of::<SOCKADDR_IN>() as i32,
        )
    };
    if bound != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a live, bound socket.
    if unsafe { listen(socket, BACKLOG) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(listener)
}

/// Outside Windows, where nothing starts the gate, the system's own rule holds the port.
#[cfg(not(windows))]
pub(crate) fn alone_on(port: u16) -> io::Result<TcpListener> {
    TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port))
}
