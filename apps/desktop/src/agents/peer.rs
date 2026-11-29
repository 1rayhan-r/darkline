//! Is the other end this user? For a loopback TCP listener (before a password goes to it) and a
//! local socket's peer.

/// Whether the TCP listener on loopback `port` belongs to process `pid` (when known), running as
/// this user.
pub fn listener_is_ours(port: u16, pid: Option<u32>) -> bool {
    todo!("{port}{pid:?}")
}

/// Whether a Unix socket's peer runs as this user.
#[cfg(unix)]
pub fn peer_is_us(stream: &std::os::unix::net::UnixStream) -> bool {
    todo!("{stream:?}")
}
