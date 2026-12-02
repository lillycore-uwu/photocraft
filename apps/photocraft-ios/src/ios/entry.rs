//! The C `main` the app starts in. The Xcode project builds no sources of its own: the linker
//! takes `main` from this static library, as it would from an object file.

#![allow(unsafe_code)]

use std::ffi::{c_char, c_int};

/// The process entry point. Never returns while the app runs: winit's event loop calls
/// `UIApplicationMain`, which ends the process itself.
// SAFETY: `main` is exported once, here; nothing else in the app defines it (the Xcode target
// has no sources), and the C runtime calls it with the arguments C's `main` takes.
#[unsafe(no_mangle)]
pub extern "C" fn main(_argc: c_int, _argv: *const *const c_char) -> c_int {
    super::run()
}
