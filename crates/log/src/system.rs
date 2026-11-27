//! What the program runs on, for the log's first line. Read on the log's thread.

/// `macOS 26.1 (aarch64)`, `Ubuntu 24.04.3 LTS, Linux 6.8.0 (x86_64)`.
pub fn os() -> String {
    let name = name().unwrap_or_else(|| std::env::consts::OS.to_string());
    format!("{name} ({}, {} threads)", std::env::consts::ARCH, std::thread::available_parallelism().map_or(1, |n| n.get()))
}

#[cfg(target_os = "macos")]
fn name() -> Option<String> {
    let plist = std::fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist").ok()?;
    let after = plist.split("<key>ProductVersion</key>").nth(1)?;
    let version = after.split("<string>").nth(1)?.split("</string>").next()?;
    Some(format!("macOS {version}"))
}

#[cfg(target_os = "linux")]
fn name() -> Option<String> {
    let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let pretty = release.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=")).map(|v| v.trim_matches('"').to_string());
    let kernel = std::fs::read_to_string("/proc/sys/kernel/osrelease").ok().map(|k| format!("Linux {}", k.trim()));
    match (pretty, kernel) {
        (Some(p), Some(k)) => Some(format!("{p}, {k}")),
        (p, k) => p.or(k),
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn name() -> Option<String> {
    None
}
