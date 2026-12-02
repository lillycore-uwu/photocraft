//! `UIDocumentPickerViewController`: picking files and folders from Files, iCloud Drive and
//! file providers.
//!
//! Documents are opened in place (`asCopy: false`): the picker answers security-scoped URLs to
//! the originals, so a PSD in iCloud Drive is edited and saved where it is. Access to each URL
//! is started once and kept until the app quits (the app never knows when a document it opened
//! will be saved again). A picked folder grants access to everything in it, which is how Save As
//! and Export write a new file: the user picks the folder, the file keeps its suggested name.

#![allow(unsafe_code)]

use std::cell::RefCell;
use std::path::PathBuf;

use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_foundation::{NSArray, NSString, NSURL};
use objc2_ui_kit::{UIDocumentPickerDelegate, UIDocumentPickerViewController};
use objc2_uniform_type_identifiers::UTType;

use crate::Error;

/// What to pick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    /// Existing files with one of `extensions` (lower case, no dot); empty = any file.
    Files { multiple: bool, extensions: Vec<String> },
    /// One folder.
    Folder,
}

/// Called once with the picked paths; empty when the user cancelled.
pub type Done = Box<dyn FnOnce(Vec<PathBuf>)>;

thread_local! {
    /// Security-scoped URLs whose access was started; kept (and so accessible) until the app quits.
    static ACCESSED: RefCell<Vec<Retained<NSURL>>> = const { RefCell::new(Vec::new()) };
    /// Pickers' delegates while their picker is on screen (a picker holds its delegate weakly).
    static SHOWN: RefCell<Vec<Retained<PickerDelegate>>> = const { RefCell::new(Vec::new()) };
}

/// Starts (and keeps) access to a security-scoped `url` and answers its file system path. URLs
/// that aren't security-scoped (inside the sandbox) answer their path too.
pub(crate) fn keep_access(url: &NSURL) -> Option<PathBuf> {
    // SAFETY: `startAccessingSecurityScopedResource` has no preconditions; a URL that isn't
    // security-scoped answers NO and stays usable. Access is balanced by never stopping it,
    // which the system ends when the app quits.
    let scoped = unsafe { url.startAccessingSecurityScopedResource() };
    if scoped {
        ACCESSED.with(|a| a.borrow_mut().push(url.retain()));
    }
    url.path().map(|p| PathBuf::from(p.to_string()))
}

pub struct DelegateIvars {
    done: RefCell<Option<Done>>,
}

define_class!(
    // SAFETY: a plain `NSObject` subclass acting as a document picker's delegate.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PhotoCraftDocumentPickerDelegate"]
    #[ivars = DelegateIvars]
    struct PickerDelegate;

    // SAFETY: `NSObjectProtocol` has no requirements beyond being an `NSObject`.
    unsafe impl NSObjectProtocol for PickerDelegate {}

    // SAFETY: the methods below have the signatures the protocol declares.
    unsafe impl UIDocumentPickerDelegate for PickerDelegate {
        #[unsafe(method(documentPicker:didPickDocumentsAtURLs:))]
        fn did_pick(&self, _picker: &UIDocumentPickerViewController, urls: &NSArray<NSURL>) {
            let paths: Vec<PathBuf> = urls.iter().filter_map(|u| keep_access(&u)).collect();
            self.answer(paths);
        }

        #[unsafe(method(documentPickerWasCancelled:))]
        fn cancelled(&self, _picker: &UIDocumentPickerViewController) {
            self.answer(Vec::new());
        }
    }
);

impl PickerDelegate {
    fn new(mtm: MainThreadMarker, done: Done) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(DelegateIvars { done: RefCell::new(Some(done)) });
        // SAFETY: `NSObject`'s `init`.
        unsafe { msg_send![super(this), init] }
    }

    /// Answers once, then lets the delegate go.
    fn answer(&self, paths: Vec<PathBuf>) {
        let done = self.ivars().done.borrow_mut().take();
        if let Some(done) = done {
            crate::guarded(|| done(paths));
        }
        let me: *const Self = self;
        SHOWN.with(|s| s.borrow_mut().retain(|d| !std::ptr::eq(&**d, me)));
    }
}

/// The content types for `pick`.
fn content_types(pick: &Pick) -> Retained<NSArray<UTType>> {
    // SAFETY: reading UniformTypeIdentifiers' constant type objects, which are initialised
    // before any app code runs and never change.
    let (item, folder) = unsafe { (objc2_uniform_type_identifiers::UTTypeItem, objc2_uniform_type_identifiers::UTTypeFolder) };
    let types: Vec<Retained<UTType>> = match pick {
        Pick::Folder => vec![folder.retain()],
        Pick::Files { extensions, .. } if extensions.is_empty() => vec![item.retain()],
        // An extension no app declares gets a dynamic type, which still matches its files.
        Pick::Files { extensions, .. } => extensions.iter().filter_map(|e| UTType::typeWithFilenameExtension(&NSString::from_str(e))).collect(),
    };
    if types.is_empty() { NSArray::from_retained_slice(&[item.retain()]) } else { NSArray::from_retained_slice(&types) }
}

/// Shows the picker over the app; `done` gets the picked paths (empty when cancelled). Fails,
/// without calling `done`, off the main thread or before the app has a window.
pub fn present(pick: Pick, done: Done) -> Result<(), Error> {
    let mtm = MainThreadMarker::new().ok_or(Error::NotMainThread)?;
    let top = crate::window::top_view_controller(mtm).ok_or(Error::NoWindow)?;
    let types = content_types(&pick);
    let picker = UIDocumentPickerViewController::initForOpeningContentTypes_asCopy(UIDocumentPickerViewController::alloc(mtm), &types, false);
    picker.setAllowsMultipleSelection(matches!(pick, Pick::Files { multiple: true, .. }));
    picker.setShouldShowFileExtensions(true);
    let delegate = PickerDelegate::new(mtm, done);
    picker.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    SHOWN.with(|s| s.borrow_mut().push(delegate));
    top.presentViewController_animated_completion(&picker, true, None);
    Ok(())
}
