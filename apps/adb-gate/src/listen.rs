// SPDX-License-Identifier: AGPL-3.0-only

//! The gate's listening socket: on this machine's IPv4 loopback address alone, as adb's own server
//! listens, and with the option by which no other socket binds the same port beside it, whatever
//! options that one asks for.
//!
//! No child of the gate is given a socket of its: the adb server the gate starts outlives it, and one
//! that held a copy of the listening socket, or of a connection the gate took, would hold the port
//! once the gate is gone. The listening socket is made so; a connection is, before any child can be
//! started ([`next`]).
//!
//! And a connection is ended here at once ([`cut`]), for a gate that leaves its port: while one the
//! listening socket took lasts, the system gives the port to nobody else.

use actingcommand_contract::process_start::process_start_lock;
use std::io::{self, ErrorKind};
use std::mem::size_of;
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::os::windows::io::{AsRawSocket, FromRawSocket, RawSocket};
use std::ptr::null;
use std::time::Duration;
use windows_sys::Win32::Foundation::{HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation};
use windows_sys::Win32::Networking::WinSock::{
    AF_INET, INVALID_SOCKET, IPPROTO_TCP, LINGER, POLLRDNORM, SO_EXCLUSIVEADDRUSE, SO_LINGER,
    SOCK_STREAM, SOCKADDR, SOCKADDR_IN, SOCKET, SOCKET_ERROR, SOL_SOCKET,
    WSA_FLAG_NO_HANDLE_INHERIT, WSA_FLAG_OVERLAPPED, WSADATA, WSAPOLLFD, WSAPoll, WSASocketW,
    WSAStartup, bind, listen, setsockopt,
};
use windows_sys::Win32::System::IO::CancelIoEx;

/// Winsock 2.2, which the standard library asks for too.
const VERSION: u16 = 0x0202;
/// How many connections wait to be taken, as the standard library has it.
const BACKLOG: i32 = 128;

/// Listens alone on `port` of 127.0.0.1; 0 leaves the port to the system.
pub(crate) fn alone_on(port: u16) -> io::Result<TcpListener> {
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
    // Whoever takes its connections waits for one first ([`next`]) and never in the taking.
    listener.set_nonblocking(true)?;
    Ok(listener)
}

/// The next connection of `listener`, made by [`alone_on`]; `None` when none came within `wait`.
pub(crate) fn next(
    listener: &TcpListener,
    wait: Duration,
) -> io::Result<Option<(TcpStream, SocketAddr)>> {
    let mut asked = WSAPOLLFD {
        fd: listener.as_raw_socket() as SOCKET,
        events: POLLRDNORM,
        revents: 0,
    };
    let wait = i32::try_from(wait.as_millis()).unwrap_or(i32::MAX);
    // SAFETY: one writable structure with a live socket; the wait has an end.
    match unsafe { WSAPoll(&mut asked, 1, wait) } {
        0 => return Ok(None),
        SOCKET_ERROR => return Err(io::Error::last_os_error()),
        _ => {}
    }
    // No child is started between the taking of the connection and its handle being no child's.
    let _start = process_start_lock();
    let (client, address) = match listener.accept() {
        Ok(taken) => taken,
        // It was gone again.
        Err(error) if error.kind() == ErrorKind::WouldBlock => return Ok(None),
        Err(error) => return Err(error),
    };
    // SAFETY: a live handle and a flag.
    if unsafe { SetHandleInformation(handle_of(&client), HANDLE_FLAG_INHERIT, 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // It has the listening socket's way of waiting until it is told otherwise.
    client.set_nonblocking(false)?;
    Ok(Some((client, address)))
}

/// Ends `stream` for both sides now: whatever waits in it on another thread ends, and once its last
/// holder lets it go the system keeps nothing of it, without waiting for the other side. What was still
/// on its way is lost.
pub(crate) fn cut(stream: &TcpStream) {
    let at_once = LINGER {
        l_onoff: 1,
        l_linger: 0,
    };
    // SAFETY: a live socket and a value of the size given. A connection that takes none of the three
    // is gone already.
    unsafe {
        setsockopt(
            stream.as_raw_socket() as SOCKET,
            SOL_SOCKET,
            SO_LINGER,
            (&raw const at_once).cast::<u8>(),
            size_of::<LINGER>() as i32,
        );
    }
    let _ = stream.shutdown(Shutdown::Both);
    // SAFETY: a live handle, and no single operation is named: all of this process's end.
    unsafe { CancelIoEx(handle_of(stream), null()) };
}

/// The socket as the handle it is to the system.
fn handle_of(stream: &TcpStream) -> HANDLE {
    stream.as_raw_socket() as usize as HANDLE
}
