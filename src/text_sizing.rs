//! Does the terminal implement the Kitty text sizing protocol (OSC 66, kitty 0.40+)?
//!
//! Spec: <https://sw.kovidgoyal.net/kitty/text-sizing-protocol/> ("Detecting if the terminal supports this
//! protocol"). The probe sends three cursor position reports around two harmless OSC 66 spaces; if the cursor
//! advanced by 2 cells after the `w=2` space and by another 2 after the `s=2` space, both the width and the
//! scale parts are implemented.
//!
//! Terminals that do not know OSC 66 may print the payload as junk, so the probe is only attempted where the
//! environment says "kitty family" ([`probe_candidate`]); everywhere else (Apple Terminal, tmux, plain xterm,
//! unknown terminals) the answer is "no" without writing a byte.

/// Whether the environment is worth probing. `env` looks a variable up (injected so tests need no globals).
pub fn probe_candidate(env: impl Fn(&str) -> Option<String>) -> bool {
    // tmux swallows or mangles unknown OSC codes unless passthrough is set up: keep it simple and stay off.
    if env("TMUX").is_some_and(|value| !value.is_empty()) || env("STY").is_some_and(|value| !value.is_empty()) {
        return false;
    }
    if env("TERM_PROGRAM").is_some_and(|value| value == "Apple_Terminal") {
        return false;
    }
    let kitty_term = env("TERM").is_some_and(|term| term.contains("kitty"));
    let kitty_window = env("KITTY_WINDOW_ID").is_some_and(|value| !value.is_empty());
    kitty_term || kitty_window
}

/// Cursor position reports (`ESC [ row ; col R`, 1-based) found in `bytes`, in order. Other bytes are ignored.
pub fn parse_cursor_reports(bytes: &[u8]) -> Vec<(u16, u16)> {
    let mut reports = Vec::new();
    let mut index = 0;
    while index + 2 < bytes.len() {
        if bytes[index] == 0x1b && bytes[index + 1] == b'[' {
            let rest = &bytes[index + 2..];
            if let Some(end) = rest.iter().position(|byte| *byte == b'R') {
                let body = std::str::from_utf8(&rest[..end]).unwrap_or("");
                if let Some((row, col)) = body.split_once(';') {
                    if let (Ok(row), Ok(col)) = (row.parse::<u16>(), col.parse::<u16>()) {
                        reports.push((row, col));
                        index += 2 + end + 1;
                        continue;
                    }
                }
            }
        }
        index += 1;
    }
    reports
}

/// The spec's verdict on three cursor reports (before anything, after the `w=2` space, after the `s=2`
/// space): both parts are supported only if the cursor moved 2 cells each time on one row.
pub fn verdict(reports: &[(u16, u16)]) -> bool {
    match reports {
        [(row0, col0), (row1, col1), (row2, col2)] => row0 == row1 && row1 == row2 && *col1 == col0.saturating_add(2) && *col2 == col1.saturating_add(2),
        _ => false,
    }
}

/// The bytes the probe writes: CR, CPR, `w=2` space, CPR, `s=2` space, CPR.
pub const PROBE_QUERY: &str = "\r\x1b[6n\x1b]66;w=2; \x1b\\\x1b[6n\x1b]66;s=2; \x1b\\\x1b[6n";

/// Probe the terminal. Must run with the terminal in raw mode, ideally on the alternate screen (the probe
/// leaves two spaces behind; [`PROBE_CLEANUP`] is written afterwards). Returns false on any doubt: not a
/// candidate, no tty, a missing or late answer.
#[cfg(unix)]
pub fn detect(out: &mut dyn std::io::Write) -> bool {
    if !probe_candidate(|name| std::env::var(name).ok()) {
        return false;
    }
    probe_tty(out).unwrap_or(false)
}

#[cfg(not(unix))]
pub fn detect(_out: &mut dyn std::io::Write) -> bool {
    false
}

/// Wipes the probe's leftovers: clear the (alternate) screen and home the cursor.
pub const PROBE_CLEANUP: &str = "\x1b[2J\x1b[H";

#[cfg(unix)]
fn probe_tty(out: &mut dyn std::io::Write) -> std::io::Result<bool> {
    use std::io::Read;
    use std::os::unix::io::AsRawFd;
    use std::time::{Duration, Instant};
    let mut tty = std::fs::OpenOptions::new().read(true).open("/dev/tty")?;
    out.write_all(PROBE_QUERY.as_bytes())?;
    out.flush()?;
    let deadline = Instant::now() + Duration::from_millis(400);
    let mut received = Vec::new();
    let mut chunk = [0u8; 128];
    loop {
        let reports = parse_cursor_reports(&received);
        if reports.len() >= 3 {
            let _ = out.write_all(PROBE_CLEANUP.as_bytes());
            let _ = out.flush();
            return Ok(verdict(&reports[..3]));
        }
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let mut poll = libc::pollfd { fd: tty.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        let millis = (deadline - now).as_millis().min(i32::MAX as u128) as i32;
        // SAFETY: `poll` is a valid, exclusively borrowed pollfd and the count is 1.
        let ready = unsafe { libc::poll(&mut poll, 1, millis) };
        if ready <= 0 {
            break;
        }
        let read = tty.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        received.extend_from_slice(&chunk[..read]);
    }
    let _ = out.write_all(PROBE_CLEANUP.as_bytes());
    let _ = out.flush();
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| pairs.iter().find(|(key, _)| *key == name).map(|(_, value)| (*value).to_string())
    }

    #[test]
    fn only_kitty_family_environments_are_probed() {
        assert!(probe_candidate(env(&[("TERM", "xterm-kitty")])));
        assert!(probe_candidate(env(&[("TERM", "xterm-256color"), ("KITTY_WINDOW_ID", "3")])));
        assert!(!probe_candidate(env(&[("TERM", "xterm-256color")])));
        assert!(!probe_candidate(env(&[("TERM", "xterm-256color"), ("TERM_PROGRAM", "Apple_Terminal")])));
        assert!(!probe_candidate(env(&[])));
    }

    #[test]
    fn tmux_and_screen_are_never_probed_even_inside_kitty() {
        assert!(!probe_candidate(env(&[("TERM", "xterm-kitty"), ("TMUX", "/tmp/tmux-1/default,1,0")])));
        assert!(!probe_candidate(env(&[("KITTY_WINDOW_ID", "1"), ("STY", "123.pts")])));
        assert!(!probe_candidate(env(&[("TERM", "xterm-kitty"), ("TERM_PROGRAM", "Apple_Terminal")])));
    }

    #[test]
    fn cursor_reports_are_parsed_out_of_a_noisy_stream() {
        let bytes = b"\x1b[12;1R\x1b[12;3Rjunk\x1b[12;5R";
        assert_eq!(parse_cursor_reports(bytes), vec![(12, 1), (12, 3), (12, 5)]);
        assert_eq!(parse_cursor_reports(b"\x1b[12;"), Vec::<(u16, u16)>::new());
        assert_eq!(parse_cursor_reports(b"\x1b[?62;c"), Vec::<(u16, u16)>::new());
    }

    #[test]
    fn verdict_requires_both_the_width_and_the_scale_step() {
        assert!(verdict(&[(5, 1), (5, 3), (5, 5)]), "kitty 0.40+: both parts");
        assert!(!verdict(&[(5, 1), (5, 1), (5, 1)]), "no support at all");
        assert!(!verdict(&[(5, 1), (5, 3), (5, 3)]), "width only");
        assert!(!verdict(&[(5, 1), (6, 3), (6, 5)]), "rows moved");
        assert!(!verdict(&[(5, 1), (5, 3)]), "an answer is missing");
    }
}
