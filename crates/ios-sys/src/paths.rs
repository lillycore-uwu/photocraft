//! The app sandbox's folders. iOS sets `HOME` to the app's data container, whose layout is fixed:
//!
//! - `Documents/`: the user's files. With `UIFileSharingEnabled` and
//!   `LSSupportsOpeningDocumentsInPlace` it shows in the Files app as "PhotoCraft"; backed up.
//! - `Library/Application Support/`: preferences, presets, crash-recovery autosaves; backed up,
//!   hidden from the user.
//! - `Library/Caches/`: rebuildable data (GPU memo, thumbnails); not backed up, and the system
//!   may delete it when storage is low.
//! - `tmp/`: scratch files; the system may delete them whenever the app isn't running.

use std::path::{Path, PathBuf};

/// The sandbox folders of an app container.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sandbox {
    pub documents: PathBuf,
    pub application_support: PathBuf,
    pub caches: PathBuf,
    pub tmp: PathBuf,
}

impl Sandbox {
    /// The folders of the container at `home`.
    pub fn at(home: &Path) -> Self {
        let library = home.join("Library");
        Self {
            documents: home.join("Documents"),
            application_support: library.join("Application Support"),
            caches: library.join("Caches"),
            tmp: home.join("tmp"),
        }
    }

    /// The running app's container (`HOME`); `None` when `HOME` is unset or not absolute.
    pub fn current() -> Option<Self> {
        let home = PathBuf::from(std::env::var_os("HOME")?);
        home.is_absolute().then(|| Self::at(&home))
    }

    /// PhotoCraft's own folder in Application Support: preferences, presets and the like.
    pub fn app_data(&self) -> PathBuf {
        self.application_support.join("PhotoCraft")
    }

    /// Crash-recovery autosaves.
    pub fn recovery(&self) -> PathBuf {
        self.app_data().join("Recovery")
    }

    /// Rebuildable caches.
    pub fn app_caches(&self) -> PathBuf {
        self.caches.join("PhotoCraft")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_inside_the_container() {
        let home = Path::new("/var/mobile/Containers/Data/Application/X");
        let s = Sandbox::at(home);
        for p in [&s.documents, &s.application_support, &s.caches, &s.tmp, &s.app_data(), &s.recovery(), &s.app_caches()] {
            assert!(p.starts_with(home), "{p:?}");
        }
        // Caches and tmp are not where anything the user would miss goes.
        assert!(!s.recovery().starts_with(&s.caches) && !s.recovery().starts_with(&s.tmp));
        assert!(!s.app_data().starts_with(&s.documents), "preferences stay out of the user's Files view");
    }
}
