//! The app's lifecycle as events the shell polls each frame: going to the background, coming
//! back, memory warnings, and documents other apps ask PhotoCraft to open.
//!
//! Backgrounding and memory warnings are `NSNotificationCenter` notifications. Opening a
//! document from Files ("Open in PhotoCraft", a double tap on a registered type, the Share
//! sheet) calls the app delegate's `application:openURL:options:`. winit owns the delegate and
//! doesn't implement that method, so [`Lifecycle::install`] adds it to the delegate's class at
//! run time. Install from the app's creation (inside `application:didFinishLaunching…`), so a
//! document that launched the app also arrives: UIKit asks for it after launching finishes.

#![allow(unsafe_code)]

use std::cell::RefCell;
use std::path::PathBuf;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::{Mutex, PoisonError};

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, Imp, NSObjectProtocol, ProtocolObject, Sel};
use objc2::sel;
use objc2_foundation::{NSNotification, NSNotificationCenter, NSNotificationName, NSURL};
use objc2_ui_kit::{
    UIApplication, UIApplicationDidEnterBackgroundNotification, UIApplicationDidReceiveMemoryWarningNotification, UIApplicationWillEnterForegroundNotification,
};

use crate::Error;

/// Something that happened to the app since the last [`Lifecycle::drain`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppEvent {
    /// The app went to the background: stop rendering, save what must survive termination.
    Background,
    /// The app is about to come back to the foreground.
    Foreground,
    /// The system is short of memory: free caches now, or the app may be terminated.
    MemoryWarning,
    /// Another app asked PhotoCraft to open this file (access already started; see `picker`).
    Open(PathBuf),
}

/// Files opened by other apps, written by the delegate method (which has no context of its own).
static OPENED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// The installed observers; dropping it removes them.
pub struct Lifecycle {
    observers: Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
    queue: Rc<RefCell<Vec<AppEvent>>>,
}

impl Lifecycle {
    /// Observe the app's lifecycle and accept documents from other apps. Main thread.
    pub fn install() -> Result<Self, Error> {
        let mtm = MainThreadMarker::new().ok_or(Error::NotMainThread)?;
        let queue: Rc<RefCell<Vec<AppEvent>>> = Rc::default();
        let center = NSNotificationCenter::defaultCenter();
        // SAFETY: UIKit's notification name constants, initialised before any app code runs.
        let names: [(&NSNotificationName, AppEvent); 3] = unsafe {
            [
                (UIApplicationDidEnterBackgroundNotification, AppEvent::Background),
                (UIApplicationWillEnterForegroundNotification, AppEvent::Foreground),
                (UIApplicationDidReceiveMemoryWarningNotification, AppEvent::MemoryWarning),
            ]
        };
        let mut observers = Vec::new();
        for (name, event) in names {
            let queue = queue.clone();
            let block = RcBlock::new(move |_note: NonNull<NSNotification>| {
                if let Ok(mut q) = queue.try_borrow_mut() {
                    q.push(event.clone());
                }
            });
            // SAFETY: the block takes the notification as the API passes it and keeps nothing;
            // with a nil queue it runs synchronously on the posting thread, the main thread for
            // these UIApplication notifications. The observer is removed in `Drop`.
            let observer = unsafe { center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block) };
            observers.push(observer);
        }
        if let Err(e) = add_open_url(mtm) {
            log::warn!("documents from other apps won't open: {e}");
        }
        Ok(Self { observers, queue })
    }

    /// The events since the last call, oldest first.
    pub fn drain(&self) -> Vec<AppEvent> {
        let mut events = self.queue.try_borrow_mut().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default();
        let opened = std::mem::take(&mut *OPENED.lock().unwrap_or_else(PoisonError::into_inner));
        events.extend(opened.into_iter().map(AppEvent::Open));
        events
    }
}

impl Drop for Lifecycle {
    fn drop(&mut self) {
        let center = NSNotificationCenter::defaultCenter();
        for observer in &self.observers {
            let observer: &AnyObject = (**observer).as_ref();
            // SAFETY: each is an observer `addObserverForName:…` returned, removed once.
            unsafe { center.removeObserver(observer) };
        }
    }
}

/// `-[delegate application:openURL:options:]`, added to winit's delegate class.
unsafe extern "C-unwind" fn open_url(_this: *mut AnyObject, _cmd: Sel, _app: *mut AnyObject, url: *mut NSURL, _options: *mut AnyObject) -> Bool {
    // SAFETY: UIKit passes the URL to open, a valid `NSURL` for the duration of the call (or
    // nil, which `as_ref` turns into `None`).
    let Some(url) = (unsafe { url.as_ref() }) else { return Bool::NO };
    let opened = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| crate::picker::keep_access(url)));
    match opened {
        Ok(Some(path)) => {
            OPENED.lock().unwrap_or_else(PoisonError::into_inner).push(path);
            Bool::YES
        }
        _ => Bool::NO,
    }
}

fn add_open_url(mtm: MainThreadMarker) -> Result<(), Error> {
    let app = UIApplication::sharedApplication(mtm);
    // SAFETY: reads the app's delegate (winit's), set before any app code runs; on the main thread.
    let delegate = unsafe { app.delegate() }.ok_or_else(|| Error::Platform("the app has no delegate".into()))?;
    let object: &AnyObject = delegate.as_ref();
    let class = object.class();
    let sel = sel!(application:openURL:options:);
    if class.instance_method(sel).is_some() {
        // The delegate answers already (a newer winit): leave its method alone.
        return Err(Error::Platform("the app delegate already handles application:openURL:options:".into()));
    }
    let f: unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut NSURL, *mut AnyObject) -> Bool = open_url;
    // SAFETY: an `Imp` is an untyped function pointer; the runtime calls it with the arguments
    // the type encoding below declares, which are exactly `open_url`'s (BOOL is `bool` on arm64).
    let imp: Imp =
        unsafe { std::mem::transmute::<unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut NSURL, *mut AnyObject) -> Bool, Imp>(f) };
    // SAFETY: adds a method the class doesn't have (checked above) with a matching encoding;
    // classes are never deallocated, so the pointer stays valid.
    let added = unsafe { objc2::ffi::class_addMethod((class as *const objc2::runtime::AnyClass).cast_mut(), sel, imp, c"B@:@@@".as_ptr()) };
    if added.as_bool() { Ok(()) } else { Err(Error::Platform("class_addMethod failed".into())) }
}
