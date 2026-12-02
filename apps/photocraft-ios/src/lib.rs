//! PhotoCraft for iPad.
//!
//! The same [`photocraft_ui_egui::PhotocraftApp`] as the desktop and browser apps, in eframe's
//! native runner (winit's UIKit backend, wgpu on Metal). The shell adds what iPadOS needs and
//! winit doesn't provide, through the interop crates:
//!
//! - Apple Pencil pressure, tilt, roll, coalesced 240 Hz samples, hover, double-tap and squeeze
//!   (`photocraft-tablet`'s iOS backend, mapped to egui input by [`pencil_input`]);
//! - the document picker for every file dialog (through rfd's iOS hook), documents opened in
//!   place from Files and iCloud Drive, documents opened from other apps;
//! - the pasteboard, hardware keyboard shortcuts ([`keymap`]), the app sandbox's folders, the
//!   system's memory limit and memory warnings, and backgrounding.
//!
//! The app starts in the exported C `main` (`ios/entry.rs`), which the Xcode project links
//! from this static library. See `docs/ios.md`.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod keymap;
pub mod pencil_input;

#[cfg(target_os = "ios")]
mod ios;
