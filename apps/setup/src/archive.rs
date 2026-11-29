//! The app's files as `build.rs` packed them: `MAGIC`, then each file as its path's length (u32),
//! its path (UTF-8, `/`-separated, relative), its size (u64) and its bytes, then a zero length;
//! all of it zstd-compressed. Written out as it's decompressed.

use std::io::Read;
use std::path::{Component, Path, PathBuf};

const MAGIC: &[u8; 8] = b"RDRPACK1";

/// Writes the files in `packed` under `to`, calling `progress` with the bytes written so far.
pub fn unpack(packed: &[u8], to: &Path, progress: &mut dyn FnMut(u64)) -> Result<(), String> {
    let mut z = zstd::stream::read::Decoder::with_buffer(packed).map_err(|e| e.to_string())?;
    z.window_log_max(27).map_err(|e| e.to_string())?;
    let mut magic = [0u8; 8];
    z.read_exact(&mut magic).map_err(|e| e.to_string())?;
    if &magic != MAGIC {
        return Err("the app in this setup is damaged".into());
    }
    let mut done = 0u64;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let mut len = [0u8; 4];
        z.read_exact(&mut len).map_err(|e| e.to_string())?;
        let len = u32::from_le_bytes(len) as usize;
        if len == 0 {
            return Ok(());
        }
        let mut name = vec![0u8; len];
        z.read_exact(&mut name).map_err(|e| e.to_string())?;
        let name = String::from_utf8(name).map_err(|_| "the app in this setup is damaged".to_string())?;
        let path = to.join(relative(&name).ok_or("the app in this setup is damaged")?);
        let mut size = [0u8; 8];
        z.read_exact(&mut size).map_err(|e| e.to_string())?;
        let mut left = u64::from_le_bytes(size);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let mut file = std::fs::File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        while left > 0 {
            let n = (left as usize).min(buf.len());
            z.read_exact(&mut buf[..n]).map_err(|e| e.to_string())?;
            std::io::Write::write_all(&mut file, &buf[..n]).map_err(|e| format!("{}: {e}", path.display()))?;
            left -= n as u64;
            done += n as u64;
            progress(done);
        }
    }
}

/// A packed path as a relative path that stays inside the folder it's written to: no root, no
/// drive, no `..`.
fn relative(name: &str) -> Option<PathBuf> {
    let p = PathBuf::from(name.replace('/', "\\"));
    p.components().all(|c| matches!(c, Component::Normal(_))).then_some(p).filter(|p| p.components().next().is_some())
}

#[cfg(test)]
mod tests {
    /// A packed path never leaves the install folder.
    #[test]
    fn packed_paths_stay_inside_the_install_folder() {
        for bad in ["../evil.exe", "a/../../evil.exe", "/evil.exe", "C:/evil.exe", "C:evil.exe", "\\\\server\\share\\x", ""] {
            assert_eq!(super::relative(bad), None, "{bad}");
        }
        assert_eq!(super::relative("bin/cli.exe"), Some(std::path::PathBuf::from("bin\\cli.exe")));
    }
}
