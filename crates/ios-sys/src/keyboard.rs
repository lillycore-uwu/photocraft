//! Hardware keyboard presses (Magic Keyboard, Smart Keyboard Folio, Bluetooth keyboards).
//!
//! winit 0.30 reports only typed text on iOS (`insertText:`/`deleteBackward` while its view is
//! the first responder), so shortcuts such as ⌘Z never reach the app. Presses travel the
//! responder chain from the first responder up to the window, so [`install`] adds
//! `pressesBegan:withEvent:` (and the ended/cancelled forms) to the window's class: each
//! implementation records the presses, then calls the superclass's so UIKit's own handling
//! (text input, system shortcuts) is unchanged.
//!
//! While winit's view has the keyboard (a text field is being edited), plain characters arrive
//! as text anyway, so only presses with ⌘, ⌃ or ⌥, modifier keys and keys that never type
//! (arrows, Escape, function keys) are recorded then; otherwise every press is.
//!
//! UIKit sends no repeats for a held key.

#![allow(unsafe_code)]

use std::sync::{Mutex, PoisonError};

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{MainThreadMarker, msg_send, sel};
use objc2_foundation::NSSet;
use objc2_ui_kit::{UIPress, UIPressesEvent, UIView};

use crate::Error;
use crate::keys::{KeyPress, Mods};

static PRESSES: Mutex<Vec<KeyPress>> = Mutex::new(Vec::new());
/// The most presses kept between two drains: a stalled app drops the oldest.
const MOST: usize = 512;

/// The presses since the last call, oldest first. Any thread.
pub fn drain() -> Vec<KeyPress> {
    std::mem::take(&mut *PRESSES.lock().unwrap_or_else(PoisonError::into_inner))
}

type PressesFn = unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut NSSet<UIPress>, *mut UIPressesEvent);

/// Records presses from the app's window. Main thread, once the window exists; installing twice
/// is harmless.
pub fn install() -> Result<(), Error> {
    let mtm = MainThreadMarker::new().ok_or(Error::NotMainThread)?;
    let window = crate::window::main_window(mtm).ok_or(Error::NoWindow)?;
    let object: &AnyObject = window.as_ref();
    let class = object.class();
    for (sel, f) in [
        (sel!(pressesBegan:withEvent:), presses_began as PressesFn),
        (sel!(pressesEnded:withEvent:), presses_ended as PressesFn),
        (sel!(pressesCancelled:withEvent:), presses_ended as PressesFn),
    ] {
        // SAFETY: an `Imp` is an untyped function pointer; the runtime calls it with the
        // arguments the encoding declares, which are exactly `PressesFn`'s.
        let imp: Imp = unsafe { std::mem::transmute::<PressesFn, Imp>(f) };
        // SAFETY: adds a method with a matching encoding to the window's class. When the class
        // already defines it (installed before, or a subclass of its own), nothing changes.
        let _ = unsafe { objc2::ffi::class_addMethod((class as *const AnyClass).cast_mut(), sel, imp, c"v@:@@".as_ptr()) };
    }
    Ok(())
}

unsafe extern "C-unwind" fn presses_began(this: *mut AnyObject, cmd: Sel, presses: *mut NSSet<UIPress>, event: *mut UIPressesEvent) {
    record(this, presses, true);
    // SAFETY: forwarding the call UIKit made, with its own arguments, to the superclass.
    unsafe { call_super(this, cmd, presses, event) };
}

unsafe extern "C-unwind" fn presses_ended(this: *mut AnyObject, cmd: Sel, presses: *mut NSSet<UIPress>, event: *mut UIPressesEvent) {
    record(this, presses, false);
    // SAFETY: as in `presses_began`.
    unsafe { call_super(this, cmd, presses, event) };
}

/// Calls the superclass's implementation of `cmd` (one of the three presses methods).
///
/// # Safety
/// `this`, `presses` and `event` are the arguments UIKit passed to `cmd` on the window.
unsafe fn call_super(this: *mut AnyObject, cmd: Sel, presses: *mut NSSet<UIPress>, event: *mut UIPressesEvent) {
    // SAFETY: UIKit passes the receiving window, alive for the call.
    let Some(this) = (unsafe { this.as_ref() }) else { return };
    let Some(superclass) = this.class().superclass() else { return };
    // SAFETY: every `UIResponder` implements the three presses methods with this signature;
    // the superclass's is the one this class had before `install` added its own.
    unsafe {
        if cmd == sel!(pressesBegan:withEvent:) {
            let _: () = msg_send![super(this, superclass), pressesBegan: presses, withEvent: event];
        } else if cmd == sel!(pressesEnded:withEvent:) {
            let _: () = msg_send![super(this, superclass), pressesEnded: presses, withEvent: event];
        } else {
            let _: () = msg_send![super(this, superclass), pressesCancelled: presses, withEvent: event];
        }
    }
}

fn record(window: *mut AnyObject, presses: *mut NSSet<UIPress>, down: bool) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let Some(mtm) = MainThreadMarker::new() else { return };
        // SAFETY: UIKit passes the set of presses, alive for the call (or nil).
        let Some(presses) = (unsafe { presses.as_ref() }) else { return };
        let text_active = text_input_active(window);
        let mut queue = PRESSES.lock().unwrap_or_else(PoisonError::into_inner);
        for press in presses.iter() {
            let Some(key) = press.key(mtm) else { continue };
            let usage = key.keyCode().0 as i64;
            let mods = Mods::from_flags(key.modifierFlags().0);
            if text_active && !(mods.shortcut() || crate::keys::is_special(usage) || crate::keys::is_modifier(usage)) {
                continue;
            }
            if queue.len() >= MOST {
                queue.remove(0);
            }
            queue.push(KeyPress { usage, unmodified: key.charactersIgnoringModifiers().to_string(), text: key.characters().to_string(), mods, down });
        }
    }));
}

/// Whether the window's root view (winit's) is the first responder: a text field has the keyboard.
fn text_input_active(window: *mut AnyObject) -> bool {
    // SAFETY: the window UIKit sent the presses to, alive for the call.
    let Some(window) = (unsafe { window.as_ref() }) else { return false };
    // SAFETY: `rootViewController` and `view` are UIWindow and UIViewController getters with no
    // preconditions; the receiver is the app's `UIWindow`.
    let view: Option<Retained<UIView>> = unsafe {
        let vc: Option<Retained<AnyObject>> = msg_send![window, rootViewController];
        vc.and_then(|vc| msg_send![&*vc, view])
    };
    view.is_some_and(|v| v.isFirstResponder())
}
