//! iOS / iPadOS: no UIKit code here. Each dialog is handed, as plain data, to a presenter the app
//! installs with [`crate::ios::set_presenter`] (PhotoCraft's is `photocraft-ios-sys`, which shows
//! `UIDocumentPickerViewController` and `UIAlertController`). The presenter answers through a
//! callback, which resolves the dialog's future. Without a presenter every dialog answers as
//! cancelled, and the blocking dialogs never wait.
//!
//! Added to the vendored copy for PhotoCraft's iPad build; the other platforms' code is unchanged.

use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, PoisonError, RwLock};

use crate::backend::{
    AsyncFilePickerDialogImpl, AsyncFileSaveDialogImpl, AsyncFolderPickerDialogImpl,
    AsyncMessageDialogImpl, DialogFutureType, FilePickerDialogImpl, FileSaveDialogImpl,
    FolderPickerDialogImpl, MessageDialogImpl,
};
use crate::ios::{Answer, Presenter, Request};
use crate::message_dialog::{MessageButtons, MessageDialog, MessageDialogResult};
use crate::{FileDialog, FileHandle};

static PRESENTER: RwLock<Option<Arc<Presenter>>> = RwLock::new(None);

pub(crate) fn set_presenter(presenter: Option<Presenter>) {
    *PRESENTER.write().unwrap_or_else(PoisonError::into_inner) = presenter.map(Arc::new);
}

/// Hands `request` to the presenter; `done` gets the answer exactly once (`Cancelled` when no
/// presenter is installed or the presenter drops the callback).
fn present(request: Request, done: Box<dyn FnOnce(Answer) + Send>) {
    let presenter = PRESENTER.read().unwrap_or_else(PoisonError::into_inner).clone();
    match presenter {
        Some(presenter) => {
            // A presenter that panics must not take the caller down; the dialog reads as cancelled.
            let done = Arc::new(Mutex::new(Some(done)));
            let inner = done.clone();
            let call = move |answer: Answer| {
                if let Some(done) = inner.lock().unwrap_or_else(PoisonError::into_inner).take() {
                    done(answer);
                }
            };
            let presented = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                presenter(request, Box::new(call))
            }));
            if presented.is_err() {
                if let Some(done) = done.lock().unwrap_or_else(PoisonError::into_inner).take() {
                    done(Answer::Cancelled);
                }
            }
        }
        None => {
            log::warn!("rfd: no iOS dialog presenter installed; the dialog is cancelled");
            done(Answer::Cancelled);
        }
    }
}

/// The request's answer as a future.
fn ask(request: Request) -> DialogFutureType<Answer> {
    let (tx, rx) = crate::oneshot::channel();
    present(
        request,
        Box::new(move |answer| {
            let _ = tx.send(answer);
        }),
    );
    Box::pin(async move { rx.await.unwrap_or(Answer::Cancelled) })
}

/// The request's answer, waiting for it. Never call this on the main thread: the presenter needs
/// the main thread's run loop to show anything.
fn ask_blocking(request: Request) -> Answer {
    type Slot = Arc<(Mutex<Option<Answer>>, Condvar)>;
    /// Fills the slot once; dropped unanswered (a presenter that lost the callback), it answers
    /// `Cancelled`, so the waiting thread never waits forever.
    struct Reply(Option<Slot>);
    impl Reply {
        fn fill(&mut self, answer: Answer) {
            if let Some(slot) = self.0.take() {
                let (lock, cv) = &*slot;
                *lock.lock().unwrap_or_else(PoisonError::into_inner) = Some(answer);
                cv.notify_all();
            }
        }
    }
    impl Drop for Reply {
        fn drop(&mut self) {
            self.fill(Answer::Cancelled);
        }
    }
    let slot: Slot = Arc::new((Mutex::new(None), Condvar::new()));
    let reply = Reply(Some(slot.clone()));
    present(
        request,
        Box::new(move |answer| {
            let mut reply = reply;
            reply.fill(answer);
        }),
    );
    let (lock, cv) = &*slot;
    let mut answer = lock.lock().unwrap_or_else(PoisonError::into_inner);
    loop {
        if let Some(answer) = answer.take() {
            return answer;
        }
        answer = cv.wait(answer).unwrap_or_else(PoisonError::into_inner);
    }
}

fn extensions(d: &FileDialog) -> Vec<String> {
    let mut all: Vec<String> = d
        .filters
        .iter()
        .flat_map(|f| f.extensions.iter())
        .map(|e| e.trim_start_matches('.').to_ascii_lowercase())
        .filter(|e| !e.is_empty() && e != "*")
        .collect();
    all.sort();
    all.dedup();
    all
}

fn open_request(d: &FileDialog, multiple: bool) -> Request {
    Request::Open {
        multiple,
        extensions: extensions(d),
        directory: d.starting_directory.clone(),
        title: d.title.clone(),
    }
}

fn folder_request(d: &FileDialog, multiple: bool) -> Request {
    Request::Folder {
        multiple,
        directory: d.starting_directory.clone(),
        title: d.title.clone(),
    }
}

fn save_request(d: &FileDialog) -> Request {
    Request::Save {
        file_name: d.file_name.clone(),
        extensions: extensions(d),
        directory: d.starting_directory.clone(),
        title: d.title.clone(),
    }
}

fn message_request(m: &MessageDialog) -> Request {
    let buttons = match &m.buttons {
        MessageButtons::Ok => vec![MessageDialogResult::Ok],
        MessageButtons::OkCancel => vec![MessageDialogResult::Ok, MessageDialogResult::Cancel],
        MessageButtons::YesNo => vec![MessageDialogResult::Yes, MessageDialogResult::No],
        MessageButtons::YesNoCancel => vec![
            MessageDialogResult::Yes,
            MessageDialogResult::No,
            MessageDialogResult::Cancel,
        ],
        MessageButtons::OkCustom(ok) => vec![MessageDialogResult::Custom(ok.clone())],
        MessageButtons::OkCancelCustom(ok, cancel) => vec![
            MessageDialogResult::Custom(ok.clone()),
            MessageDialogResult::Custom(cancel.clone()),
        ],
        MessageButtons::YesNoCancelCustom(yes, no, cancel) => vec![
            MessageDialogResult::Custom(yes.clone()),
            MessageDialogResult::Custom(no.clone()),
            MessageDialogResult::Custom(cancel.clone()),
        ],
    };
    Request::Message {
        title: m.title.clone(),
        description: m.description.clone(),
        level: m.level,
        buttons,
    }
}

fn first(answer: Answer) -> Option<PathBuf> {
    paths(answer).and_then(|p| p.into_iter().next())
}

fn paths(answer: Answer) -> Option<Vec<PathBuf>> {
    match answer {
        Answer::Paths(p) if !p.is_empty() => Some(p),
        _ => None,
    }
}

fn message_result(answer: Answer, request_was_ok_only: bool) -> MessageDialogResult {
    match answer {
        Answer::Button(result) => result,
        _ if request_was_ok_only => MessageDialogResult::Ok,
        _ => MessageDialogResult::Cancel,
    }
}

impl FilePickerDialogImpl for FileDialog {
    fn pick_file(self) -> Option<PathBuf> {
        first(ask_blocking(open_request(&self, false)))
    }
    fn pick_files(self) -> Option<Vec<PathBuf>> {
        paths(ask_blocking(open_request(&self, true)))
    }
}

impl FileSaveDialogImpl for FileDialog {
    fn save_file(self) -> Option<PathBuf> {
        first(ask_blocking(save_request(&self)))
    }
}

impl FolderPickerDialogImpl for FileDialog {
    fn pick_folder(self) -> Option<PathBuf> {
        first(ask_blocking(folder_request(&self, false)))
    }
    fn pick_folders(self) -> Option<Vec<PathBuf>> {
        paths(ask_blocking(folder_request(&self, true)))
    }
}

impl MessageDialogImpl for MessageDialog {
    fn show(self) -> MessageDialogResult {
        let ok_only = matches!(self.buttons, MessageButtons::Ok);
        message_result(ask_blocking(message_request(&self)), ok_only)
    }
}

impl AsyncFilePickerDialogImpl for FileDialog {
    fn pick_file_async(self) -> DialogFutureType<Option<FileHandle>> {
        let answer = ask(open_request(&self, false));
        Box::pin(async move { first(answer.await).map(FileHandle::wrap) })
    }
    fn pick_files_async(self) -> DialogFutureType<Option<Vec<FileHandle>>> {
        let answer = ask(open_request(&self, true));
        Box::pin(async move {
            paths(answer.await).map(|p| p.into_iter().map(FileHandle::wrap).collect())
        })
    }
}

impl AsyncFolderPickerDialogImpl for FileDialog {
    fn pick_folder_async(self) -> DialogFutureType<Option<FileHandle>> {
        let answer = ask(folder_request(&self, false));
        Box::pin(async move { first(answer.await).map(FileHandle::wrap) })
    }
    fn pick_folders_async(self) -> DialogFutureType<Option<Vec<FileHandle>>> {
        let answer = ask(folder_request(&self, true));
        Box::pin(async move {
            paths(answer.await).map(|p| p.into_iter().map(FileHandle::wrap).collect())
        })
    }
}

impl AsyncFileSaveDialogImpl for FileDialog {
    fn save_file_async(self) -> DialogFutureType<Option<FileHandle>> {
        let answer = ask(save_request(&self));
        Box::pin(async move { first(answer.await).map(FileHandle::wrap) })
    }
}

impl AsyncMessageDialogImpl for MessageDialog {
    fn show_async(self) -> DialogFutureType<MessageDialogResult> {
        let ok_only = matches!(self.buttons, MessageButtons::Ok);
        let answer = ask(message_request(&self));
        Box::pin(async move { message_result(answer.await, ok_only) })
    }
}
