//! The app's window and the view controller to present from. Safe calls only.

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_ui_kit::{UIApplication, UIViewController, UIWindow, UIWindowScene};

/// The app's first window (winit creates one).
pub(crate) fn main_window(mtm: MainThreadMarker) -> Option<Retained<UIWindow>> {
    let app = UIApplication::sharedApplication(mtm);
    let windows: Vec<Retained<UIWindow>> =
        app.connectedScenes().iter().filter_map(|scene| scene.downcast::<UIWindowScene>().ok()).flat_map(|scene| scene.windows().to_vec()).collect();
    windows.iter().find(|w| w.isKeyWindow()).or(windows.first()).cloned()
}

/// The view controller on top: the root view controller, or what it presents (a picker already
/// on screen presents the next one).
pub(crate) fn top_view_controller(mtm: MainThreadMarker) -> Option<Retained<UIViewController>> {
    let mut vc = main_window(mtm)?.rootViewController()?;
    // A bounded walk: presentations don't nest deeply, and a cycle must not hang the app.
    for _ in 0..16 {
        match vc.presentedViewController() {
            Some(next) if !next.isBeingDismissed() => vc = next,
            _ => break,
        }
    }
    Some(vc)
}
