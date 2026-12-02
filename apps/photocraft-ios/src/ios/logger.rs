//! Log records to standard error, which Xcode's console and Console.app show, and to a log file
//! in the app's caches (`Library/Caches/PhotoCraft/photocraft.log`, replaced at each launch).

use std::io::Write as _;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

struct Logger {
    file: Mutex<Option<std::fs::File>>,
}

impl log::Log for Logger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        // Our own records at Info, dependencies' at Warn (wgpu and naga are chatty).
        metadata.level() <= if metadata.target().starts_with("photocraft") { log::Level::Info } else { log::Level::Warn }
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = format!("[{}] {}: {}\n", record.level(), record.target(), record.args());
        let _ = std::io::stderr().write_all(line.as_bytes());
        if let Some(file) = self.file.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
            let _ = file.write_all(line.as_bytes());
        }
    }

    fn flush(&self) {
        if let Some(file) = self.file.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
            let _ = file.flush();
        }
    }
}

/// Installs the logger, writing also to `dir/photocraft.log` when `dir` can be created.
pub fn init(dir: Option<&Path>) {
    let file = dir.and_then(|dir| {
        std::fs::create_dir_all(dir).ok()?;
        std::fs::File::create(dir.join("photocraft.log")).ok()
    });
    let logger: &'static Logger = Box::leak(Box::new(Logger { file: Mutex::new(file) }));
    if log::set_logger(logger).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
}
