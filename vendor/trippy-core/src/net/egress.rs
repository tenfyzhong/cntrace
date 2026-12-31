use crate::error::IoResult;
use crate::net::socket::Socket;
use std::io;
use std::num::NonZeroU32;

/// Restrict outbound packets on a socket to a network interface.
///
/// Pass the system's interface name and index for the socket's address family.
/// On Linux the name selects the interface; macOS and Windows use the index.
pub fn bind_egress(
    socket: &socket2::Socket,
    interface: &str,
    index: u32,
    ipv6: bool,
) -> io::Result<()> {
    let index = NonZeroU32::new(index)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "interface index is zero"))?;
    if interface.is_empty() || interface.as_bytes().contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid interface name",
        ));
    }
    bind_socket(socket, interface, index, ipv6)
}

#[cfg(target_os = "linux")]
fn bind_socket(
    socket: &socket2::Socket,
    interface: &str,
    _index: NonZeroU32,
    _ipv6: bool,
) -> io::Result<()> {
    socket.bind_device(Some(interface.as_bytes()))
}

#[cfg(target_os = "macos")]
fn bind_socket(
    socket: &socket2::Socket,
    _interface: &str,
    index: NonZeroU32,
    ipv6: bool,
) -> io::Result<()> {
    if ipv6 {
        socket.bind_device_by_index_v6(Some(index))
    } else {
        socket.bind_device_by_index_v4(Some(index))
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn bind_socket(
    socket: &socket2::Socket,
    _interface: &str,
    index: NonZeroU32,
    ipv6: bool,
) -> io::Result<()> {
    use std::mem::size_of;
    use std::os::windows::io::AsRawSocket;
    use std::ptr::addr_of;
    use windows_sys::Win32::Networking::WinSock::{
        setsockopt, WSAGetLastError, IPPROTO_IP, IPPROTO_IPV6, IPV6_UNICAST_IF, IP_UNICAST_IF,
        SOCKET_ERROR,
    };

    // Winsock expects the IPv4 index in network order and the IPv6 index in host order.
    let (level, option, value) = if ipv6 {
        (IPPROTO_IPV6, IPV6_UNICAST_IF, index.get())
    } else {
        (IPPROTO_IP, IP_UNICAST_IF, index.get().to_be())
    };
    // The socket stays open and the pointer references a four-byte index for the call.
    let result = unsafe {
        setsockopt(
            socket.as_raw_socket() as _,
            level,
            option,
            addr_of!(value).cast(),
            size_of::<u32>() as i32,
        )
    };
    if result == SOCKET_ERROR {
        // Winsock stores the error for this thread when setsockopt fails.
        return Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() }));
    }
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn bind_socket(
    _socket: &socket2::Socket,
    _interface: &str,
    _index: NonZeroU32,
    _ipv6: bool,
) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "interface binding is unsupported on this platform",
    ))
}

#[derive(Clone, Debug)]
pub struct Egress {
    pub name: String,
    index: u32,
}

impl Egress {
    pub const fn new(name: String, index: u32) -> Self {
        Self { name, index }
    }

    pub fn apply(egress: Option<&Self>, socket: &mut impl Socket, ipv6: bool) -> IoResult<()> {
        if let Some(egress) = egress {
            socket.bind_egress(&egress.name, egress.index, ipv6)?;
        }
        Ok(())
    }
}
