//! The iOS dialog hook: rfd has no UIKit backend of its own, so the app shows each dialog itself.
//!
//! Install a presenter once, on the main thread, before any dialog is asked for. rfd calls it on
//! the thread that creates the dialog's future (or calls the blocking function), hands it the
//! dialog as plain data, and waits for exactly one [`Answer`] through the callback. A presenter
//! that drops the callback without calling it answers [`Answer::Cancelled`].

use std::path::PathBuf;

use crate::message_dialog::{MessageDialogResult, MessageLevel};

/// A dialog to show.
#[derive(Debug, Clone)]
pub enum Request {
    /// Pick one or more existing files with one of `extensions` (lower case, no dot; empty =
    /// any file).
    Open {
        multiple: bool,
        extensions: Vec<String>,
        directory: Option<PathBuf>,
        title: Option<String>,
    },
    /// Pick one or more folders.
    Folder {
        multiple: bool,
        directory: Option<PathBuf>,
        title: Option<String>,
    },
    /// Choose where to save a file. The answer is the path to write to.
    Save {
        file_name: Option<String>,
        extensions: Vec<String>,
        directory: Option<PathBuf>,
        title: Option<String>,
    },
    /// An alert with `buttons`, in order; the answer is [`Answer::Button`] with one of them.
    Message {
        title: String,
        description: String,
        level: MessageLevel,
        buttons: Vec<MessageDialogResult>,
    },
}

/// How a dialog ended.
#[derive(Debug, Clone)]
pub enum Answer {
    /// The files or folders picked, or the one path to save to.
    Paths(Vec<PathBuf>),
    /// The alert button pressed.
    Button(MessageDialogResult),
    /// Dismissed, or the dialog could not be shown.
    Cancelled,
}

/// Shows a [`Request`] and calls the callback with its [`Answer`] once.
pub type Presenter = Box<dyn Fn(Request, Box<dyn FnOnce(Answer) + Send>) + Send + Sync>;

/// Installs (or, with `None`, removes) the app's dialog presenter.
pub fn set_presenter(presenter: Option<Presenter>) {
    crate::backend::ios::set_presenter(presenter);
}
