//! Clipboard writes.
//!
//! The platform layer of GPUI already owns the clipboard, so the app uses it
//! instead of shelling out to `clip`. That mattered: `clip.exe` copies whatever
//! bytes it reads as ANSI text, so piping UTF-16LE into it — the earlier
//! attempt at "Unicode correctness" — put `你 好` mojibake on the clipboard, in
//! a UI that is almost entirely Chinese. It also blocked the UI thread for the
//! lifetime of a child process.

use gpui_kit::{App, ClipboardEntry, ClipboardItem, ImageFormat};

/// An image lifted off the clipboard, in a form both the provider and the
/// transcript can take.
#[derive(Clone, Debug)]
pub struct PastedImage {
    pub bytes: Vec<u8>,
    pub format: ImageFormat,
    /// The MIME a provider expects for `format`.
    pub mime_type: &'static str,
}

/// Pull the first image out of a clipboard payload.
///
/// Text is deliberately ignored: the caller is the composer's paste hook, and
/// it only claims the paste when an image is actually there, so pasting a URL
/// still types the URL.
///
/// A screenshot on Windows arrives as `CF_DIB`, which GPUI converts to BMP. No
/// provider accepts BMP, so anything outside the four web formats is re-encoded
/// to PNG here rather than sent as bytes no endpoint can decode.
pub fn pasted_image(item: &ClipboardItem) -> Option<PastedImage> {
    // A payload that also carries text is a rich copy (a Word selection, a web
    // page) where the bitmap is just a rendering of the text the user meant to
    // paste. Claiming those would turn every rich paste into a picture.
    if item.text().is_some() {
        return None;
    }
    let image = item.entries().iter().find_map(|entry| match entry {
        ClipboardEntry::Image(image) => Some(image),
        _ => None,
    })?;
    match mime_for(image.format) {
        Some(mime_type) => Some(PastedImage {
            bytes: image.bytes.clone(),
            format: image.format,
            mime_type,
        }),
        None => {
            let decoded = image::load_from_memory(&image.bytes).ok()?;
            let mut png = Vec::new();
            decoded
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .ok()?;
            Some(PastedImage {
                bytes: png,
                format: ImageFormat::Png,
                mime_type: "image/png",
            })
        }
    }
}

/// The four formats a chat completion endpoint takes. `None` means the bytes
/// have to be re-encoded first.
fn mime_for(format: ImageFormat) -> Option<&'static str> {
    match format {
        ImageFormat::Png => Some("image/png"),
        ImageFormat::Jpeg => Some("image/jpeg"),
        ImageFormat::Webp => Some("image/webp"),
        ImageFormat::Gif => Some("image/gif"),
        // Everything else is either not decodable by the provider or not even
        // a web image; `pasted_image` re-encodes what it can and drops the rest.
        ImageFormat::Svg
        | ImageFormat::Bmp
        | ImageFormat::Tiff
        | ImageFormat::Ico
        | ImageFormat::Pnm => None,
    }
}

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
    use gpui_kit::Image;

    #[test]
    fn empty_text_is_rejected() {
        assert!(!should_copy(""));
        assert!(should_copy("x"));
    }

    #[test]
    fn a_text_paste_is_not_claimed_by_the_image_hook() {
        // Pasting a URL must still type the URL: the hook only takes images.
        let item = ClipboardItem::new_string("https://example.com".into());
        assert!(pasted_image(&item).is_none());
    }

    #[test]
    fn a_screenshot_is_re_encoded_to_png() {
        // Windows hands over CF_DIB, which GPUI converts to BMP; no endpoint
        // decodes BMP, so the bytes have to become PNG before they are sent.
        let mut bitmap = Vec::new();
        image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 0, 0, 255]))
            .write_to(
                &mut std::io::Cursor::new(&mut bitmap),
                image::ImageFormat::Bmp,
            )
            .expect("bmp encode");
        let item = ClipboardItem::new_image(&Image::from_bytes(ImageFormat::Bmp, bitmap));

        let pasted = pasted_image(&item).expect("a bitmap is still an image");
        assert_eq!(pasted.format, ImageFormat::Png);
        assert_eq!(pasted.mime_type, "image/png");
        assert_eq!(&pasted.bytes[..8], b"\x89PNG\r\n\x1a\n");
    }

    #[test]
    fn only_the_web_four_keep_their_bytes() {
        assert_eq!(mime_for(ImageFormat::Png), Some("image/png"));
        assert_eq!(mime_for(ImageFormat::Jpeg), Some("image/jpeg"));
        // A screenshot is a bitmap: it has to be re-encoded, not forwarded.
        assert_eq!(mime_for(ImageFormat::Bmp), None);
        assert_eq!(mime_for(ImageFormat::Tiff), None);
    }
}
