//! `UIAlertController` alerts for the app's native message boxes.

use std::cell::RefCell;
use std::ptr::NonNull;
use std::rc::Rc;

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2_foundation::NSString;
use objc2_ui_kit::{UIAlertAction, UIAlertActionStyle, UIAlertController, UIAlertControllerStyle};

use crate::Error;

/// How a button looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Default,
    /// The cancelling button (shown apart; at most one per alert).
    Cancel,
    /// A button that discards or deletes.
    Destructive,
}

/// Called once with the index of the button pressed.
pub type Done = Box<dyn FnOnce(usize)>;

/// Shows an alert with `buttons` (in order) over the app. Fails, without calling `done`, off
/// the main thread, before the app has a window, or with no buttons.
pub fn present(title: &str, message: &str, buttons: &[(String, Role)], done: Done) -> Result<(), Error> {
    let mtm = MainThreadMarker::new().ok_or(Error::NotMainThread)?;
    if buttons.is_empty() {
        return Err(Error::Platform("an alert needs a button".into()));
    }
    let top = crate::window::top_view_controller(mtm).ok_or(Error::NoWindow)?;
    let alert = UIAlertController::alertControllerWithTitle_message_preferredStyle(
        Some(&NSString::from_str(title)),
        Some(&NSString::from_str(message)),
        UIAlertControllerStyle::Alert,
        mtm,
    );
    let done = Rc::new(RefCell::new(Some(done)));
    // UIKit allows one cancel action per alert; later ones show as ordinary buttons.
    let mut cancel_used = false;
    for (index, (label, role)) in buttons.iter().enumerate() {
        let style = match role {
            Role::Cancel if !cancel_used => {
                cancel_used = true;
                UIAlertActionStyle::Cancel
            }
            Role::Destructive => UIAlertActionStyle::Destructive,
            _ => UIAlertActionStyle::Default,
        };
        let done = done.clone();
        let handler = RcBlock::new(move |_action: NonNull<UIAlertAction>| {
            let answer = done.borrow_mut().take();
            if let Some(answer) = answer {
                crate::guarded(|| answer(index));
            }
        });
        let action = UIAlertAction::actionWithTitle_style_handler(Some(&NSString::from_str(label)), style, Some(&handler), mtm);
        alert.addAction(&action);
    }
    top.presentViewController_animated_completion(&alert, true, None);
    Ok(())
}
