//! The general pasteboard: text, and images as encoded files (PNG out; PNG, JPEG, TIFF or HEIC in).

#![allow(unsafe_code)]

use objc2_foundation::{NSData, NSString};
use objc2_ui_kit::UIPasteboard;

/// Image types read from the pasteboard, best first, with the file extension each decodes as.
const IMAGE_TYPES: [(&str, &str); 4] = [("public.png", "png"), ("public.tiff", "tiff"), ("public.jpeg", "jpg"), ("public.heic", "heic")];

/// The pasteboard's text, if it holds any.
pub fn text() -> Option<String> {
    let board = UIPasteboard::generalPasteboard();
    // SAFETY: `string` reads the general pasteboard's first string item; it has no
    // preconditions and may be called from any thread.
    let s = unsafe { board.string() }?;
    Some(s.to_string())
}

/// Replaces the pasteboard's contents with `text`.
pub fn set_text(text: &str) {
    let board = UIPasteboard::generalPasteboard();
    // SAFETY: as in `text`; the string is copied by the pasteboard.
    unsafe { board.setString(Some(&NSString::from_str(text))) };
}

/// The pasteboard's image as an encoded file: (extension, bytes). Screenshots and copies from
/// Photos arrive as PNG or JPEG; HEIC needs a build with HEIF decoding to open.
pub fn image() -> Option<(&'static str, Vec<u8>)> {
    let board = UIPasteboard::generalPasteboard();
    IMAGE_TYPES.iter().find_map(|(uti, ext)| {
        let data = board.dataForPasteboardType(&NSString::from_str(uti))?;
        Some((*ext, data.to_vec()))
    })
}

/// Replaces the pasteboard's contents with a PNG image.
pub fn set_png(png: &[u8]) {
    let board = UIPasteboard::generalPasteboard();
    board.setData_forPasteboardType(&NSData::with_bytes(png), &NSString::from_str("public.png"));
}
