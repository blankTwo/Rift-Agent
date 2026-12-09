//! Best-effort system clipboard writer.
//!
//! Clipboard access is not exposed uniformly by the GPUI backends this app runs
//! on, so instead of depending on a platform-specific API we pipe the text into
//! the OS' native copy helper (`clip` on Windows, `pbcopy` on macOS,
//! `wl-copy`/`xclip`/`xsel` on Linux). Every helper is invoked synchronously on
//! the calling thread but completes in a few milliseconds; failure is reported
//! to the caller so the UI can show an actionable toast.

use std::io::Write;
use std::process::{Command, Stdio};

/// Copy `text` to the system clipboard. Returns `true` on success.
pub fn copy_text(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    platform_copy(text)
}

#[cfg(unix)]
fn pipe_to_command(program: &str, args: &[&str], text: &str) -> bool {
    let mut child = match Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(_) => return false,
    };

    let wrote = match child.stdin.as_mut() {
        Some(stdin) => stdin.write_all(text.as_bytes()).is_ok(),
        None => false,
    };

    // Dropping stdin closes the pipe so the helper flushes and exits.
    drop(child.stdin.take());

    if !wrote {
        let _ = child.kill();
        let _ = child.wait();
        return false;
    }
    child.wait().map(|status| status.success()).unwrap_or(false)
}

#[cfg(windows)]
fn platform_copy(text: &str) -> bool {
    // `clip` ships with Windows since Vista; it reads UTF-16 from stdin but
    // tolerates UTF-8 for the ANSI code page range, so we pass UTF-16LE for
    // correctness with CJK content.
    let mut child = match Command::new("clip")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(_) => return false,
    };

    let utf16: Vec<u8> = text
        .encode_utf16()
        .flat_map(|unit| unit.to_le_bytes())
        .collect();
    let wrote = match child.stdin.as_mut() {
        Some(stdin) => stdin.write_all(&utf16).is_ok(),
        None => false,
    };
    drop(child.stdin.take());
    if !wrote {
        let _ = child.kill();
        let _ = child.wait();
        return false;
    }
    child.wait().map(|status| status.success()).unwrap_or(false)
}

#[cfg(target_os = "macos")]
fn platform_copy(text: &str) -> bool {
    pipe_to_command("pbcopy", &[], text)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn platform_copy(text: &str) -> bool {
    pipe_to_command("wl-copy", &[], text)
        || pipe_to_command("xclip", &["-selection", "clipboard"], text)
        || pipe_to_command("xsel", &["--clipboard", "--input"], text)
}

#[cfg(not(any(windows, unix)))]
fn platform_copy(_text: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_text_is_rejected() {
        assert!(!copy_text(""));
    }
}
