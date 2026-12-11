//! Clipboard writes.
//!
//! The platform layer of GPUI already owns the clipboard, so the app uses it
//! instead of shelling out to `clip`. That mattered: `clip.exe` copies whatever
//! bytes it reads as ANSI text, so piping UTF-16LE into it — the earlier
//! attempt at "Unicode correctness" — put `你 好` mojibake on the clipboard, in
//! a UI that is almost entirely Chinese. It also blocked the UI thread for the
//! lifetime of a child process.

use gpui_kit::{App, ClipboardItem};

/// Copy `text` to the system clipboard.
///
/// Returns `false` when there is nothing to copy; the platform write itself has
/// no failure report, and inventing one is how a toast ends up lying.
pub fn copy_text(cx: &App, text: &str) -> bool {
    if !should_copy(text) {
        return false;
    }
    cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
    true
}

fn should_copy(text: &str) -> bool {
    !text.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_text_is_rejected() {
        assert!(!should_copy(""));
        assert!(should_copy("x"));
    }
}
