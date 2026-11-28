//! A file truncated by another program while it's open (the security audit's L-5): reading its
//! bytes must not kill the process with SIGBUS. The run is a child process, so a crash is seen.
#![cfg(unix)]

use reader_ops::Bytes;
use std::process::Command;

#[test]
fn bytes_of_a_file_truncated_while_open_stay_readable() {
    if let Ok(path) = std::env::var("READER_TRUNCATE_CHILD") {
        let bytes = Bytes::open(&path).unwrap();
        std::fs::OpenOptions::new().write(true).open(&path).unwrap().set_len(0).unwrap();
        let sum: u64 = bytes.as_ref().iter().map(|&b| b as u64).sum();
        println!("sum {sum}");
        return;
    }
    let dir = std::env::temp_dir().join(format!("reader-ops-truncate-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("doc.pdf");
    std::fs::write(&path, vec![b'x'; 256 << 10]).unwrap();
    let name = match module_path!().split_once("::") {
        Some((_, m)) => format!("{m}::bytes_of_a_file_truncated_while_open_stay_readable"),
        None => "bytes_of_a_file_truncated_while_open_stay_readable".into(),
    };
    let out = Command::new(std::env::current_exe().unwrap()).args([name.as_str(), "--exact", "--nocapture", "--test-threads=1"]).env("READER_TRUNCATE_CHILD", &path).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.code().is_some(), "the process died of a signal: {:?}\n{}", out.status, String::from_utf8_lossy(&out.stderr));
}
