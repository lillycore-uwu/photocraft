//! UIKit interop for PhotoCraft on iPadOS: what the iPad shell (`apps/photocraft-ios`) needs from
//! the system that winit and eframe don't provide.
//!
//! - [`picker`]: `UIDocumentPickerViewController` for Open, Place, Save As and Export, opening
//!   documents in place (security-scoped URLs, kept open while the app runs);
//! - [`alert`]: `UIAlertController` for the native message boxes;
//! - [`pasteboard`]: `UIPasteboard` text and images;
//! - [`lifecycle`]: backgrounding, foregrounding, memory warnings and documents other apps
//!   (Files, Share sheets) ask PhotoCraft to open;
//! - [`keyboard`]: hardware keyboard presses (Magic Keyboard, Smart Keyboard), which winit 0.30
//!   doesn't report on iOS;
//! - [`memory`]: the memory the system still lets the app use (`os_proc_available_memory`);
//! - [`paths`]: the app sandbox's folders.
//!
//! Only the UIKit glue modules allow `unsafe`; [`paths`] and [`keys`] are pure and tested on
//! every platform. Everything here runs on the main thread unless it says otherwise.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod keys;
pub mod paths;

#[cfg(target_os = "ios")]
pub mod alert;
#[cfg(target_os = "ios")]
pub mod keyboard;
#[cfg(target_os = "ios")]
pub mod lifecycle;
#[cfg(target_os = "ios")]
pub mod memory;
#[cfg(target_os = "ios")]
pub mod pasteboard;
#[cfg(target_os = "ios")]
pub mod picker;
#[cfg(target_os = "ios")]
mod window;

/// Why a UIKit call could not be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// UIKit is main-thread only.
    NotMainThread,
    /// The app has no window (or no view controller) to present from yet.
    NoWindow,
    /// The call failed.
    Platform(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NotMainThread => write!(f, "UIKit must be called on the main thread"),
            Error::NoWindow => write!(f, "the app has no window yet"),
            Error::Platform(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for Error {}

/// Runs `f` without letting a panic unwind into UIKit (an unwind through an Objective-C frame
/// aborts the app).
#[cfg(target_os = "ios")]
pub(crate) fn guarded(f: impl FnOnce()) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
}
