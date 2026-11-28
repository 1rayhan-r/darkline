//! The commit the build is from, for the log's first line: `READER_COMMIT` if set (a build from
//! a source archive), else git's, else "unknown", and its date (`READER_COMMIT_DATE`, else git's,
//! else empty). Runs again when HEAD moves.

use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok().filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|s| !s.is_empty())
}

fn main() {
    println!("cargo:rerun-if-env-changed=READER_COMMIT");
    let commit = std::env::var("READER_COMMIT").ok().or_else(|| git(&["rev-parse", "--short=10", "HEAD"])).unwrap_or_else(|| "unknown".into());
    println!("cargo:rustc-env=READER_COMMIT={commit}");
    // Its date (the commit's, not the build's, so a rebuild changes nothing): About shows it.
    println!("cargo:rerun-if-env-changed=READER_COMMIT_DATE");
    let date = std::env::var("READER_COMMIT_DATE").ok().or_else(|| git(&["show", "-s", "--format=%cs", "HEAD"])).unwrap_or_default();
    println!("cargo:rustc-env=READER_COMMIT_DATE={date}");
    let head = git(&["symbolic-ref", "-q", "HEAD"]);
    for path in ["HEAD", "packed-refs"].into_iter().map(str::to_string).chain(head) {
        if let Some(p) = git(&["rev-parse", "--git-path", &path]) {
            println!("cargo:rerun-if-changed={p}");
        }
    }
}
