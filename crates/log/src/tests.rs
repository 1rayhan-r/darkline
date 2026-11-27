use super::*;

fn read(path: &Path) -> String {
    flush();
    std::fs::read_to_string(path).unwrap_or_default()
}

/// One test, since a process has one subscriber: the header, the switch both ways without a
/// restart, and a worker thread's panic with its backtrace.
#[test]
fn logs_switch_live_and_keep_panics() {
    let dir = std::env::temp_dir().join(format!("reader-log-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    init(Config {
        dir: Some(dir.clone()),
        file: "test.log",
        header: "reader-log test".into(),
        targets: vec!["reader"],
        env: "READER_LOG_TEST_UNSET".into(),
        stderr: None,
        eager: true,
        debug: true,
        saved: None,
    });
    let path = file().expect("a log file").to_path_buf();
    tracing::debug!("first debug line");
    let log = read(&path);
    assert!(log.lines().next().is_some_and(|l| l.contains("reader-log test") && l.contains("pid")), "{log}");
    assert!(log.contains("first debug line"), "{log}");

    set_debug(false);
    tracing::debug!("hidden debug line");
    tracing::info!("info while off");
    let log = read(&path);
    assert!(!log.contains("hidden debug line") && log.contains("info while off") && log.contains("debug logs off"), "{log}");

    set_debug(true);
    tracing::debug!("second debug line");
    assert!(read(&path).contains("second debug line"));

    let worker = std::thread::Builder::new().name("tile-worker".into()).spawn(|| panic!("drill: worker panic")).unwrap();
    assert!(worker.join().is_err());
    let log = read(&path);
    let panic = log.lines().position(|l| l.contains("thread 'tile-worker' panicked at") && l.contains("drill: worker panic")).expect("the panic is logged");
    let rest: Vec<&str> = log.lines().skip(panic).collect();
    assert_eq!(rest.get(1), Some(&"stack backtrace:"), "{log}");
    assert!(rest.iter().any(|l| l.contains("logs_switch_live_and_keep_panics")), "the backtrace names the test: {log}");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_full_file_moves_aside() {
    assert_eq!(file::previous(Path::new("/l/app.log")), Path::new("/l/app.1.log"));
    let dir = std::env::temp_dir().join(format!("reader-log-rotate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("cli.log");
    std::fs::write(&path, vec![b'x'; file::MAX as usize + 1]).unwrap();
    let sink = file::Sink::new(path.clone(), "rotated".into(), Box::new(|| {}));
    sink.send(b"after\n");
    sink.flush(Duration::from_secs(5));
    let now = std::fs::read_to_string(&path).unwrap();
    assert!(now.contains("rotated") && now.ends_with("after\n"), "{now}");
    assert_eq!(std::fs::metadata(dir.join("cli.1.log")).unwrap().len(), file::MAX + 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn errors_print_every_cause() {
    #[derive(Debug)]
    struct Outer(std::io::Error);
    impl std::fmt::Display for Outer {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("can't save")
        }
    }
    impl std::error::Error for Outer {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            Some(&self.0)
        }
    }
    let e = Outer(std::io::Error::other("disk full"));
    assert_eq!(chain(&e), "can't save: disk full");
}

#[test]
fn the_log_folder_is_runes() {
    let root = std::env::var_os("RUNE_DIRS_ROOT");
    let dir = logs_dir("dev.example.reader").unwrap();
    match root {
        Some(r) => assert_eq!(dir, PathBuf::from(r).join("logs").join("dev.example.reader")),
        None if cfg!(target_os = "macos") => assert!(dir.ends_with("Library/Logs/dev.example.reader")),
        None => assert!(dir.ends_with("dev.example.reader/logs") || dir.ends_with("dev.example.reader\\Logs")),
    }
}
