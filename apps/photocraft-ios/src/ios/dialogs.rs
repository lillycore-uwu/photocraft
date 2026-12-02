//! The file and message dialogs: rfd's iOS hook (`vendor/rfd`) answered with UIKit's document
//! picker and alerts (`photocraft_ios_sys`). craft-dialogs asks rfd for every dialog the app
//! shows (Open, Place, Save As, Export, folder choices, native message boxes), so the whole
//! desktop file flow works unchanged.
//!
//! - Open and Place pick existing files, opened in place: a PSD in iCloud Drive is read and
//!   saved where it is.
//! - Save As and Export pick a folder; the file keeps the name PhotoCraft suggests (the picker
//!   can't name a new file). The folder stays writable for the rest of the session.

use std::path::PathBuf;

use photocraft_ios_sys::alert::{self, Role};
use photocraft_ios_sys::picker::{self, Pick};
use photocraft_ui_egui::i18n;
use rfd::MessageDialogResult;
use rfd::ios::{Answer, Request};

/// Installs the presenter. Call once, on the main thread, before the first dialog.
pub fn install() {
    rfd::ios::set_presenter(Some(Box::new(present)));
}

fn present(request: Request, done: Box<dyn FnOnce(Answer) + Send>) {
    // A dialog that can't be shown answers as cancelled, with the reason in the log.
    let shown = match request {
        Request::Open { multiple, extensions, .. } => picker::present(Pick::Files { multiple, extensions }, Box::new(move |paths| done(paths_answer(paths)))),
        Request::Folder { .. } => picker::present(Pick::Folder, Box::new(move |paths| done(paths_answer(paths)))),
        Request::Save { file_name, extensions, .. } => {
            let name = save_name(file_name.as_deref(), &extensions);
            picker::present(Pick::Folder, Box::new(move |folders| done(paths_answer(folders.into_iter().take(1).map(|f| f.join(&name)).collect()))))
        }
        Request::Message { title, description, buttons, .. } => {
            let labelled: Vec<(String, Role)> = buttons.iter().map(label).collect();
            alert::present(&title, &description, &labelled, Box::new(move |index| done(buttons.get(index).cloned().map_or(Answer::Cancelled, Answer::Button))))
        }
    };
    if let Err(e) = shown {
        // `done` moved into the failed call, which dropped it without calling it: rfd reads a
        // dropped answer as cancelled.
        log::warn!("photocraft-ios: could not show a dialog: {e}");
    }
}

fn paths_answer(paths: Vec<PathBuf>) -> Answer {
    if paths.is_empty() { Answer::Cancelled } else { Answer::Paths(paths) }
}

/// The name a Save As writes: the suggested one, with the first filter's extension when it has
/// none; "Untitled" when nothing is suggested.
fn save_name(suggested: Option<&str>, extensions: &[String]) -> String {
    let name = suggested.map(str::trim).filter(|n| !n.is_empty()).unwrap_or("Untitled");
    // Only the last component: a suggestion is a name, never a path out of the picked folder.
    let name = std::path::Path::new(name).file_name().map_or_else(|| "Untitled".to_string(), |n| n.to_string_lossy().into_owned());
    match extensions.first() {
        Some(ext) if std::path::Path::new(&name).extension().is_none() => format!("{name}.{ext}"),
        _ => name,
    }
}

fn label(button: &MessageDialogResult) -> (String, Role) {
    match button {
        MessageDialogResult::Ok => (i18n::t("OK").to_string(), Role::Default),
        MessageDialogResult::Cancel => (i18n::t("Cancel").to_string(), Role::Cancel),
        MessageDialogResult::Yes => (i18n::t("Yes").to_string(), Role::Default),
        MessageDialogResult::No => (i18n::t("No").to_string(), Role::Destructive),
        MessageDialogResult::Custom(text) => (text.clone(), Role::Default),
    }
}
