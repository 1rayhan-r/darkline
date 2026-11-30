//! Is the other end this user? Before OpenCode's password goes to a loopback port (another account
//! on the machine could listen there while OpenCode is down), and for each connection to the local
//! MCP socket. Fails closed: what can't be told is refused.

/// Whether the TCP listener on loopback `port` runs as this user and, when `pid` is known, is
/// that process (the one OpenCode registered).
pub fn listener_is_ours(port: u16, pid: Option<u32>) -> bool {
    match listener(port) {
        Some((owner_pid, same_user)) => same_user && pid.is_none_or(|p| owner_pid.is_none_or(|o| o == p)),
        None => false,
    }
}

/// The listener's process (when it can be told) and whether it runs as this user.
#[cfg(target_os = "linux")]
fn listener(port: u16) -> Option<(Option<u32>, bool)> {
    // /proc/net/tcp{,6}: "sl local rem st ... uid timeout inode": local as HEX_ADDR:HEX_PORT,
    // st 0A for a listener.
    let me = unsafe { libc::geteuid() };
    for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
        let Ok(t) = std::fs::read_to_string(table) else { continue };
        for l in t.lines().skip(1) {
            let f: Vec<&str> = l.split_whitespace().collect();
            let (Some(local), Some(st), Some(uid), Some(inode)) = (f.get(1), f.get(3), f.get(7), f.get(9)) else { continue };
            let p = local.rsplit_once(':').and_then(|(_, p)| u16::from_str_radix(p, 16).ok());
            if p != Some(port) || *st != "0A" {
                continue;
            }
            let same = uid.parse::<u32>().ok() == Some(me);
            // Its process: the one holding this socket's inode (only this user's processes can be
            // looked into, which suits).
            let owner = std::fs::read_dir("/proc").ok()?.flatten().filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok()).find(|pid| {
                std::fs::read_dir(format!("/proc/{pid}/fd")).is_ok_and(|fds| fds.flatten().any(|fd| std::fs::read_link(fd.path()).is_ok_and(|l| l.to_string_lossy() == format!("socket:[{inode}]"))))
            });
            return Some((owner, same && owner.is_some()));
        }
    }
    None
}

/// macOS: lsof, which sees only this user's processes' sockets (without root), so another user's
/// listener isn't found at all.
#[cfg(target_os = "macos")]
fn listener(port: u16) -> Option<(Option<u32>, bool)> {
    let out = std::process::Command::new("/usr/sbin/lsof").args(["-nP", "-a", &format!("-iTCP:{port}"), "-sTCP:LISTEN", "-F", "pu"]).output().ok()?;
    let me = unsafe { libc::geteuid() };
    let (mut pid, mut uid) = (None, None);
    for l in String::from_utf8_lossy(&out.stdout).lines() {
        match l.split_at_checked(1) {
            Some(("p", v)) => pid = v.parse::<u32>().ok(),
            Some(("u", v)) => uid = v.parse::<u32>().ok(),
            _ => {}
        }
        if pid.is_some() && uid.is_some() {
            break;
        }
    }
    pid.map(|p| (Some(p), uid == Some(me)))
}

#[cfg(windows)]
fn listener(port: u16) -> Option<(Option<u32>, bool)> {
    let pid = windows::listener_pid(port)?;
    Some((Some(pid), windows::same_user(pid)))
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn listener(_port: u16) -> Option<(Option<u32>, bool)> {
    None
}

/// Whether a Unix socket's peer runs as this user.
#[cfg(unix)]
pub fn peer_is_us(stream: &std::os::unix::net::UnixStream) -> bool {
    use std::os::fd::AsRawFd;
    let me = unsafe { libc::geteuid() };
    #[cfg(target_os = "linux")]
    {
        let mut cred = libc::ucred { pid: 0, uid: u32::MAX, gid: 0 };
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        // SAFETY: cred and len are valid for the call.
        let r = unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&mut cred as *mut libc::ucred).cast(), &mut len) };
        r == 0 && cred.uid == me
    }
    #[cfg(not(target_os = "linux"))]
    {
        let (mut uid, mut gid) = (u32::MAX, u32::MAX);
        // SAFETY: uid and gid are valid for the call.
        let r = unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) };
        r == 0 && uid == me
    }
}

#[cfg(windows)]
pub mod windows {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::NetworkManagement::IpHelper::{GetExtendedTcpTable, MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER};
    use windows_sys::Win32::Networking::WinSock::AF_INET;
    use windows_sys::Win32::Security::{EqualSid, GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION};

    /// The process listening on loopback IPv4 `port`.
    pub fn listener_pid(port: u16) -> Option<u32> {
        let mut size = 0u32;
        // SAFETY: the first call only reports the size.
        unsafe { GetExtendedTcpTable(std::ptr::null_mut(), &mut size, 0, AF_INET as u32, TCP_TABLE_OWNER_PID_LISTENER, 0) };
        let mut buf = vec![0u8; size as usize + 64];
        // SAFETY: buf holds size bytes.
        if unsafe { GetExtendedTcpTable(buf.as_mut_ptr().cast(), &mut size, 0, AF_INET as u32, TCP_TABLE_OWNER_PID_LISTENER, 0) } != 0 {
            return None;
        }
        // SAFETY: the table the call filled in.
        let table = unsafe { &*(buf.as_ptr() as *const MIB_TCPTABLE_OWNER_PID) };
        let rows = unsafe { std::slice::from_raw_parts(table.table.as_ptr(), table.dwNumEntries as usize) };
        rows.iter().find(|r| u16::from_be((r.dwLocalPort & 0xFFFF) as u16) == port).map(|r| r.dwOwningPid)
    }

    /// The token's user SID, as bytes.
    fn user_of(process: HANDLE) -> Option<Vec<u8>> {
        let mut token: HANDLE = std::ptr::null_mut();
        // SAFETY: token receives a handle we close.
        if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
            return None;
        }
        let mut size = 0u32;
        unsafe { GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut size) };
        let mut buf = vec![0u8; size as usize];
        let ok = unsafe { GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), size, &mut size) } != 0;
        unsafe { CloseHandle(token) };
        ok.then_some(buf)
    }

    /// Whether process `pid` runs as this user.
    pub fn same_user(pid: u32) -> bool {
        // SAFETY: handles opened here are closed here.
        let other = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if other.is_null() {
            return false;
        }
        let theirs = user_of(other);
        unsafe { CloseHandle(other) };
        let mine = user_of(unsafe { GetCurrentProcess() });
        match (theirs, mine) {
            (Some(a), Some(b)) => {
                let (a, b) = (a.as_ptr() as *const TOKEN_USER, b.as_ptr() as *const TOKEN_USER);
                // SAFETY: both are TOKEN_USER the calls filled in.
                unsafe { EqualSid((*a).User.Sid, (*b).User.Sid) != 0 }
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    // Security proofs: OpenCode's password goes only to a listener this user runs (a port another
    // account took while OpenCode was down gets nothing), and the local socket's peers are this
    // user.

    /// A listener of this process's is ours; the registered pid has to be its owner; a port
    /// nothing listens on is refused.
    #[test]
    fn opencode_password_goes_only_to_this_users_listener() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        assert!(super::listener_is_ours(port, Some(std::process::id())));
        assert!(!super::listener_is_ours(port, Some(1)), "a listener that isn't the registered process");
        // Nothing listening: a connection's own port, bound for as long as it's checked (a port
        // let go first could be another process's listener by the time it's looked at).
        let c = std::net::TcpStream::connect(l.local_addr().unwrap()).unwrap();
        assert!(!super::listener_is_ours(c.local_addr().unwrap().port(), None), "nothing listens there");
    }

    #[cfg(unix)]
    #[test]
    fn local_socket_peers_are_this_user() {
        let (a, _b) = std::os::unix::net::UnixStream::pair().unwrap();
        assert!(super::peer_is_us(&a));
    }
}
