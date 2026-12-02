//! Opening a link to the web or to an e-mail address with the system's handler: NSWorkspace on
//! macOS, the desktop portal's OpenURI on Linux (`xdg-open` where there's no portal); Windows
//! later. Only `http`, `https` and `mailto`: never `file:`, `javascript:` or anything else.
//! Scripted runs only say what they would open.

/// The schemes opened.
const SCHEMES: [&str; 3] = ["http://", "https://", "mailto:"];

/// Whether `uri` is a link this app opens: no control, space or format characters (bidi overrides
/// and zero-width characters reorder or hide what the pill shows), and a mail link only with a
/// subject, body and addressees (never a header that attaches a file).
pub fn allowed(uri: &str) -> bool {
    let lower = uri.to_ascii_lowercase();
    uri.len() <= 8192
        && !uri.chars().any(|c| c.is_control() || c.is_whitespace() || format_char(c))
        && SCHEMES.iter().any(|s| lower.starts_with(s) && lower.len() > s.len())
        && (!lower.starts_with("mailto:") || mail_headers_ok(uri))
}

fn mail_headers_ok(uri: &str) -> bool {
    let Some((_, query)) = uri.split_once('?') else { return true };
    query.split('&').all(|h| {
        let key = decode(h.split('=').next().unwrap_or("")).to_ascii_lowercase();
        matches!(key.as_str(), "subject" | "body" | "cc" | "bcc" | "to" | "")
    })
}

/// Percent-decoded, for reading a mail header's name.
fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%' && i + 2 < b.len()).then(|| std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        if let Some(v) = hex {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Unicode's format characters (category Cf): bidi controls, zero-width characters, tags.
fn format_char(c: char) -> bool {
    matches!(c as u32,
        0xAD | 0x600..=0x605 | 0x61C | 0x6DD | 0x70F | 0x890..=0x891 | 0x8E2 | 0x180E | 0x200B..=0x200F | 0x202A..=0x202E
        | 0x2060..=0x2064 | 0x2066..=0x206F | 0xFEFF | 0xFFF9..=0xFFFB | 0x110BD | 0x110CD | 0x13430..=0x1343F
        | 0x1BCA0..=0x1BCA3 | 0x1D173..=0x1D17A | 0xE0001 | 0xE0020..=0xE007F)
}

/// How a link is shown (the hover pill), at most about 120 characters: a web link's host in full,
/// as the system will resolve it (punycode for letters outside ASCII), with any user name before
/// it reduced to `…@` (it can push the host out of sight), and control and format characters
/// written as `\u{…}`.
pub fn display(uri: &str) -> String {
    let lower = uri.to_ascii_lowercase();
    let scheme = ["https://", "http://"].into_iter().find(|s| lower.starts_with(s));
    let (head, rest) = match scheme {
        Some(s) => {
            let after = &uri[s.len()..];
            let end = after.find(['/', '?', '#']).unwrap_or(after.len());
            let (authority, path) = after.split_at(end);
            let (user, hostport) = match authority.rsplit_once('@') {
                Some((_, h)) => ("\u{2026}@", h),
                None => ("", authority),
            };
            let host: Vec<String> = hostport.to_lowercase().split('.').map(|l| if l.is_ascii() { l.to_string() } else { punycode(l).map(|p| format!("xn--{p}")).unwrap_or_else(|| l.to_string()) }).collect();
            (format!("{}{user}{}", &uri[..s.len()], escape(&host.join("."))), escape(path))
        }
        None => (String::new(), escape(uri)),
    };
    let room = 120usize.saturating_sub(head.chars().count()).max(1);
    let rest: String = if rest.chars().count() > room { rest.chars().take(room - 1).chain(['\u{2026}']).collect() } else { rest };
    head + &rest
}

fn escape(s: &str) -> String {
    s.chars().map(|c| if c.is_control() || format_char(c) { format!("\\u{{{:X}}}", c as u32) } else { c.to_string() }).collect()
}

/// RFC 3492 punycode of one label, without its `xn--`.
fn punycode(label: &str) -> Option<String> {
    const BASE: u32 = 36;
    const TMIN: u32 = 1;
    const TMAX: u32 = 26;
    fn digit(d: u32) -> char {
        (if d < 26 { b'a' + d as u8 } else { b'0' + (d - 26) as u8 }) as char
    }
    fn adapt(delta: u32, points: u32, first: bool) -> u32 {
        let mut delta = if first { delta / 700 } else { delta / 2 };
        delta += delta / points;
        let mut k = 0;
        while delta > ((BASE - TMIN) * TMAX) / 2 {
            delta /= BASE - TMIN;
            k += BASE;
        }
        k + (BASE - TMIN + 1) * delta / (delta + 38)
    }
    let cps: Vec<u32> = label.chars().map(|c| c as u32).collect();
    let mut out: String = label.chars().filter(char::is_ascii).collect();
    let b = out.len() as u32;
    let mut h = b;
    if b > 0 {
        out.push('-');
    }
    let (mut n, mut delta, mut bias) = (128u32, 0u32, 72u32);
    while (h as usize) < cps.len() {
        let m = *cps.iter().filter(|&&c| c >= n).min()?;
        delta = delta.checked_add((m - n).checked_mul(h + 1)?)?;
        n = m;
        for &c in &cps {
            if c < n {
                delta = delta.checked_add(1)?;
            }
            if c == n {
                let mut q = delta;
                let mut k = BASE;
                loop {
                    let t = if k <= bias { TMIN } else if k >= bias + TMAX { TMAX } else { k - bias };
                    if q < t {
                        break;
                    }
                    out.push(digit(t + (q - t) % (BASE - t)));
                    q = (q - t) / (BASE - t);
                    k += BASE;
                }
                out.push(digit(q));
                bias = adapt(delta, h + 1, h == b);
                delta = 0;
                h += 1;
            }
        }
        delta += 1;
        n += 1;
    }
    Some(out)
}

fn dry() -> bool {
    std::env::args().any(|a| matches!(a.as_str(), "--script" | "--window-script" | "--snap"))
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

/// The browser: a new tab (from the click that asked, as browsers require).
#[cfg(target_arch = "wasm32")]
fn system(uri: &str) -> Result<(), String> {
    rune::web::open_url(uri).map_err(|e| format!("{e:?}"))
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_arch = "wasm32")))]
fn system(_uri: &str) -> Result<(), String> {
    Err("opening links isn't supported here yet".into())
}

#[cfg(test)]
mod tests {
    use super::allowed;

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
    fn spoofing_characters_and_attachments_are_refused() {
        for no in ["https://evil.example/\u{202E}fdp.exe", "https://exa\u{200B}mple.org", "https://example.org/\u{2066}x", "https://example.org/\u{FEFF}", "mailto:a@example.org?attach=/etc/passwd", "mailto:a@example.org?subject=x&Attach=~/.ssh/id_rsa"] {
            assert!(!allowed(no), "{no:?}");
        }
        assert!(allowed("mailto:a@example.org?subject=Hello&body=Hi"));
        assert!(!allowed("mailto:a@example.org?%61ttach=/etc/passwd"));
    }

    /// L-1 (security audit): only web and mail links open; format characters and mail links that attach files are refused.
    #[test]
    fn links_never_spoof_or_attach() {
        let cases: &[(&str, fn())] = &[
            ("only_web_and_mail_links_open", only_web_and_mail_links_open),
            ("spoofing_characters_and_attachments_are_refused", spoofing_characters_and_attachments_are_refused),
        ];
        for (name, case) in cases {
            eprintln!("case: {name}");
            case();
        }
    }
}
