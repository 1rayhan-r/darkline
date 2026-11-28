//! Opening a link to the web or to an e-mail address with the system's handler: NSWorkspace on
//! macOS, the desktop portal's OpenURI on Linux (`xdg-open` where there's no portal); Windows
//! later. Only `http`, `https` and `mailto`: never `file:`, `javascript:` or anything else.
//! Scripted runs, and `READER_LINKS_DRY=1`, only say what they would open.

/// The schemes opened.
const SCHEMES: [&str; 3] = ["http://", "https://", "mailto:"];

/// Whether `uri` is a link this app opens.
pub fn allowed(uri: &str) -> bool {
    let lower = uri.to_ascii_lowercase();
    uri.len() <= 8192 && !uri.chars().any(|c| c.is_control() || c.is_whitespace()) && SCHEMES.iter().any(|s| lower.starts_with(s) && lower.len() > s.len())
}

fn dry() -> bool {
    std::env::var_os("READER_LINKS_DRY").is_some() || std::env::args().any(|a| matches!(a.as_str(), "--script" | "--window-script" | "--snap"))
}

/// Open `uri` (one [`allowed`] says yes to) with the system's handler.
pub fn open(uri: &str, trace: bool) {
    if !allowed(uri) {
        return;
    }
    if dry() {
        eprintln!("trace: link would open {uri}");
        return;
    }
    if trace {
        eprintln!("trace: link opens {uri}");
    }
    if let Err(e) = system(uri) {
        tracing::warn!("couldn't open {uri}: {e}");
    }
}

#[cfg(target_os = "macos")]
fn system(uri: &str) -> Result<(), String> {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSString, NSURL};
    let url = NSURL::URLWithString(&NSString::from_str(uri)).ok_or("not a URL")?;
    if NSWorkspace::sharedWorkspace().openURL(&url) { Ok(()) } else { Err("no application opens it".into()) }
}

#[cfg(target_os = "linux")]
fn system(uri: &str) -> Result<(), String> {
    let uri = uri.to_string();
    // Off the UI thread: the portal asks which application to use the first time.
    std::thread::spawn(move || {
        if let Err(e) = portal(&uri) {
            tracing::info!("no OpenURI portal ({e}); xdg-open instead");
            let _ = std::process::Command::new("xdg-open").arg(&uri).spawn().and_then(|mut c| c.wait());
        }
    });
    Ok(())
}

#[cfg(target_os = "linux")]
fn portal(uri: &str) -> zbus::Result<()> {
    let conn = zbus::blocking::Connection::session()?;
    let options: std::collections::HashMap<&str, zbus::zvariant::Value> = std::collections::HashMap::new();
    conn.call_method(Some("org.freedesktop.portal.Desktop"), "/org/freedesktop/portal/desktop", Some("org.freedesktop.portal.OpenURI"), "OpenURI", &("", uri, options))?;
    Ok(())
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn system(_uri: &str) -> Result<(), String> {
    Err("opening links isn't supported here yet".into())
}

#[cfg(test)]
mod tests {
    use super::allowed;

    #[test]
    fn only_web_and_mail_links_open() {
        for ok in ["https://github.com/tensorflow/tensor2tensor", "http://arxiv.org/abs/1607.06450", "mailto:someone@example.org", "HTTPS://EXAMPLE.ORG"] {
            assert!(allowed(ok), "{ok}");
        }
        for no in ["file:///etc/passwd", "javascript:alert(1)", "smb://server/share", "https://", "mailto:", "https://example.org/a b", "https://exa\u{0}mple.org", "-https://example.org", "data:text/html,hi", "launch:app"] {
            assert!(!allowed(no), "{no}");
        }
    }

    /// The security audit's L-1: format characters (bidi overrides, zero-width) reorder or hide
    /// what's shown; a mail link that attaches a file.
    #[test]
    fn spoofing_characters_and_attachments_are_refused() {
        for no in ["https://evil.example/\u{202E}fdp.exe", "https://exa\u{200B}mple.org", "https://example.org/\u{2066}x", "https://example.org/\u{FEFF}", "mailto:a@example.org?attach=/etc/passwd", "mailto:a@example.org?subject=x&Attach=~/.ssh/id_rsa"] {
            assert!(!allowed(no), "{no:?}");
        }
        assert!(allowed("mailto:a@example.org?subject=Hello&body=Hi"));
    }
}
