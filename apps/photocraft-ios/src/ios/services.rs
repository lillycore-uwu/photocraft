//! The iPad's [`Services`]: what the desktop app's services do, with the sandbox's folders, the
//! document picker (through rfd; see `dialogs.rs`) and the pasteboard.
//!
//! Where things go (`photocraft_ios_sys::paths`):
//! - preferences, brush presets, the GPU compositor memo and crash-recovery autosaves:
//!   `Library/Application Support/PhotoCraft` (backed up, hidden from Files);
//! - the log: `Library/Caches/PhotoCraft`;
//! - the user's own documents: anywhere the picker reaches, `Documents/` (shown in Files as
//!   "On My iPad › PhotoCraft") included.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use photocraft_doc::Document;
use photocraft_format::RecoveryStore;
use photocraft_ios_sys::paths::Sandbox;
use photocraft_ui_egui::{ExportSettings, Recoverable, Services};

/// The share of a save's progress that encoding fills (as on the desktop).
const ENCODE_SHARE: f32 = 0.85;

/// The most a GPU compositor memo may hold (the desktop's cap).
const GPU_MEMO_CAP: usize = photocraft_ui_egui::gpu_memo::MAX_GPU_MEMO_BYTES;

/// Every service the iPad shell provides. `wake` requests a repaint from any thread.
pub fn ios(sandbox: Option<&Sandbox>, wake: craft::host::Wake) -> Services {
    let app_data = sandbox.map(Sandbox::app_data);
    if let Some(dir) = &app_data
        && let Err(e) = std::fs::create_dir_all(dir)
    {
        log::warn!("photocraft-ios: no settings folder at {}: {e}", dir.display());
    }
    let (files, file_panels) = craft::dialogs::service::FileService::new(wake);
    let memo = app_data.as_ref().map(|d| d.join("gpu-compositor.json"));
    let memo_save = memo.clone();
    Services {
        import: Some(Box::new(|name: &str, bytes: &[u8], opts: &photocraft_io::ImportOptions| {
            guard("Open", || photocraft_io::import_with_options(name, bytes, opts).map(|r| (r.document, r.warnings)).map_err(|e| e.to_string()))
        })),
        export: Some(Box::new(|doc: &Document, path: &str, settings: &ExportSettings| {
            guard("Export", || photocraft_io::export(doc, path, &settings.io_options()).map(|r| (r.bytes, r.warnings)).map_err(|e| e.to_string()))
        })),
        save_file: Some(Arc::new(save_file)),
        files: Some(Arc::new(files)),
        file_panels: Some(file_panels),
        settings: Some(craft::settings::SettingsStore::open_with(photocraft_engine::prefs::store_options(app_data.as_deref()))),
        write: Some(Box::new(|path: &str, bytes: &[u8]| photocraft_format::atomic_write(Path::new(path), bytes).map_err(|e| e.to_string()))),
        write_new: Some(Box::new(|path: &str, bytes: &[u8]| photocraft_format::write_noreplace(Path::new(path), bytes).map_err(|e| format!("{path}: {e}")))),
        file_stamp: Some(Box::new(|path: &str| {
            let meta = std::fs::metadata(path).ok()?;
            Some(photocraft_ui_egui::FileStamp { len: meta.len(), modified: meta.modified().ok() })
        })),
        same_file: Some(Box::new(|a: &str, b: &str| same_file(Path::new(a), Path::new(b)))),
        clipboard_set_image: Some(Box::new(|w: u32, h: u32, px: &[u8]| {
            let png = guard("Copy", || photocraft_codecs::encode_png_rgba8(w, h, px, &Default::default()).map_err(|e| e.to_string()))?;
            photocraft_ios_sys::pasteboard::set_png(&png);
            Ok(())
        })),
        clipboard_get_image: Some(Box::new(|| {
            let Some((_ext, bytes)) = photocraft_ios_sys::pasteboard::image() else { return Ok(None) };
            guard("Paste", || {
                let img = photocraft_codecs::decode(&bytes).map_err(|e| e.to_string())?;
                Ok(Some((img.width(), img.height(), img.to_rgba8())))
            })
        })),
        load_gpu_memo: Some(Box::new(move || {
            let text = std::fs::read_to_string(memo.as_ref()?).ok()?;
            (text.len() <= GPU_MEMO_CAP).then_some(text)
        })),
        save_gpu_memo: Some(Box::new(move |text: &str| {
            if text.len() > GPU_MEMO_CAP {
                return Err("GPU compositor memo exceeds 64 KiB".into());
            }
            let path = memo_save.as_ref().ok_or("no settings folder")?;
            photocraft_format::atomic_write(path, text.as_bytes()).map_err(|e| e.to_string())
        })),
        shader_compiler: Some(String::new()),
        append_text: Some(Box::new(|path: &str, text: &str| {
            use std::io::Write as _;
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path).map_err(|e| e.to_string())?;
            f.write_all(text.as_bytes()).map_err(|e| e.to_string())
        })),
        preset_store: app_data.as_ref().map(|d| photocraft_engine::preset_store::open_dir_async(d.join("Presets"))),
        ..recovery(sandbox.map(Sandbox::recovery))
    }
}

/// Runs `f`, turning a panic into the operation's error so a bad file never takes the app (and
/// its open documents) down.
fn guard<T>(what: &str, f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| Err(format!("{what} failed: internal error")))
}

/// A save on a worker thread: encode, then write crash-safely beside the target.
fn save_file(doc: &Document, path: &str, settings: &ExportSettings, ctl: &photocraft_ui_egui::jobs_ui::SaveCtl) -> Result<Vec<String>, String> {
    ctl.progress(0.0, "Encoding");
    let opts = settings.io_options();
    let cancelled = || ctl.check().is_err();
    let progress = |f: f32| ctl.progress(f * ENCODE_SHARE, "");
    let interrupt = photocraft_raster::Interrupt::new(&cancelled, &progress);
    let r = guard("Save", || photocraft_io::encode_with(doc, path, &opts, &interrupt).map_err(|e| e.to_string()))?;
    ctl.commit()?;
    ctl.progress(ENCODE_SHARE, "Writing");
    let written = |f: f32| ctl.progress(ENCODE_SHARE + (0.99 - ENCODE_SHARE) * f, "");
    match &r.encoded {
        photocraft_io::Encoded::Bytes(bytes) => photocraft_format::atomic_write_progress(Path::new(path), bytes, &written),
        photocraft_io::Encoded::Psd(_) => {
            let len = r.encoded.encoded_len().unwrap_or(0);
            photocraft_format::atomic_write_stream_progress(Path::new(path), len, &written, &mut |w| r.encoded.write_to(w))
        }
    }
    .map_err(|e| e.to_string())?;
    ctl.progress(1.0, "");
    Ok(r.warnings)
}

/// Whether two paths reach the same file (device and inode).
fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

type SharedRecovery = Rc<RefCell<Option<RecoveryStore>>>;

fn with_store<R>(store: &SharedRecovery, f: impl FnOnce(&mut RecoveryStore) -> R) -> Result<R, String> {
    let mut slot = store.try_borrow_mut().map_err(|_| "crash recovery is busy".to_string())?;
    Ok(f(slot.as_mut().ok_or("no recovery folder")?))
}

/// Crash recovery, as on the desktop: background `.pcraft` autosaves into `dir`, listed at the
/// next launch. iPadOS may end a backgrounded app at any time, so this is what keeps work.
fn recovery(dir: Option<PathBuf>) -> Services {
    let recover_dir = dir.clone();
    let store: SharedRecovery = Rc::new(RefCell::new(dir.map(RecoveryStore::new)));
    let (s1, s2, s3, s4) = (store.clone(), store.clone(), store.clone(), store.clone());
    Services {
        autosave: Some(Box::new(move |doc: &Arc<Document>, revision: u64, path: Option<&str>| {
            with_store(&s1, |s| s.autosave_checked(doc, revision, path.map(str::to_string)))?
        })),
        autosave_results: Some(Box::new(move || with_store(&s2, |s| s.take_completed()).unwrap_or_default())),
        flush_autosaves: Some(Box::new(move || with_store(&s3, RecoveryStore::flush).unwrap_or_default())),
        discard_autosave: Some(Box::new(move |id: u64| {
            let _ = with_store(&s4, |s| s.discard(id));
        })),
        recover: Some(Box::new(move || {
            let Some(dir) = recover_dir.as_ref() else { return Vec::new() };
            photocraft_format::list_recovery(dir)
                .into_iter()
                .map(|e| Recoverable {
                    key: e.info.key.clone(),
                    name: e.info.document_name.clone(),
                    path: e.info.original_path.clone(),
                    load: Box::new(move || photocraft_format::recover(&e).map_err(|e| e.to_string())),
                })
                .collect()
        })),
        adopt_autosave: Some(Box::new(move |id: u64, key: &str| {
            let _ = with_store(&store, |s| s.adopt(id, key));
        })),
        ..Default::default()
    }
}
