//! The iPad shell: eframe's native runner on winit's UIKit backend, with the services, Pencil,
//! keyboard and lifecycle glue iPadOS needs.

mod dialogs;
mod entry;
mod logger;
mod services;

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use photocraft_ios_sys::lifecycle::{AppEvent, Lifecycle};
use photocraft_ios_sys::paths::Sandbox;
use photocraft_tablet::uikit::{PencilEvent, PreferredAction};
use photocraft_ui_egui::theme::AppTheme;
use photocraft_ui_egui::{PhotocraftApp, Tool};

use crate::pencil_input::{Gesture, PencilInput};

/// The most Pencil events kept between two frames (a stalled frame drops the oldest).
const MOST_EVENTS: usize = 4096;

/// Starts the app; returns only if the event loop could not start.
pub fn run() -> i32 {
    let sandbox = Sandbox::current();
    logger::init(sandbox.as_ref().map(Sandbox::app_caches).as_deref());
    log::info!("PhotoCraft {} for iPad", photocraft_engine::build_info::long_version());
    // The system's per-app memory limit gates big operations (open, place, resize) before they
    // run, instead of the system terminating the app half-way.
    photocraft_raster::headroom::set_platform_limit(Some(photocraft_ios_sys::memory::available));
    let mut options = eframe::NativeOptions {
        // PhotoCraft brings its own fallback fonts (as on the desktop).
        system_font_fallback: false,
        ..Default::default()
    };
    photocraft_ui_egui::gpu_canvas::use_adapter_limits(&mut options.wgpu_options.wgpu_setup);
    let result = eframe::run_native("PhotoCraft", options, Box::new(move |cc| Ok(IosShell::create(cc, sandbox))));
    match result {
        Ok(()) => 0,
        Err(e) => {
            log::error!("PhotoCraft could not start: {e}");
            1
        }
    }
}

/// The app with the iPad's own state around it.
struct IosShell {
    app: Box<PhotocraftApp>,
    lifecycle: Option<Lifecycle>,
    /// The Pencil readers on winit's view; attached once the view exists.
    pencil: Option<photocraft_tablet::ios::Monitor>,
    /// Hardware keyboard presses are being read from the window.
    keyboard: bool,
    events: Rc<RefCell<VecDeque<PencilEvent>>>,
    input: PencilInput,
    /// The Pencil's "end": its double-tap switches between the tip and the eraser, which the app
    /// treats like a tablet pen's eraser end (`Services::pen_end` and each sample's `eraser`).
    eraser: Arc<AtomicBool>,
    /// The tool before the current one, for the "switch to the previous tool" double-tap.
    previous_tool: Option<Tool>,
    last_tool: Tool,
    /// In the background: no frames run (iPadOS ends an app that renders there).
    background: bool,
    /// The hardware keyboard's modifiers as egui last heard them.
    modifiers: egui::Modifiers,
}

impl IosShell {
    fn create(cc: &eframe::CreationContext<'_>, sandbox: Option<Sandbox>) -> Box<dyn eframe::App> {
        PhotocraftApp::setup_context(&cc.egui_ctx, AppTheme::pro());
        dialogs::install();
        let wake = {
            let ctx = cc.egui_ctx.clone();
            craft::host::Wake::new(move || ctx.request_repaint())
        };
        let mut services = services::ios(sandbox.as_ref(), wake);
        let eraser = Arc::new(AtomicBool::new(false));
        let end = eraser.clone();
        services.pen_end = Some(Box::new(move || Some(end.load(Ordering::Relaxed))));
        let mut app = PhotocraftApp::with_context(cc.egui_ctx.clone(), photocraft_engine::Session::new(), services);
        app.background_jobs = true;
        if let Some(rs) = cc.wgpu_render_state.clone() {
            log::info!("photocraft-ios: wgpu adapter {:?}", rs.adapter.get_info().name);
            app.perf.gpu_info.set_adapter(&rs.adapter.get_info());
            app.set_wgpu(rs);
            app.start_compositor(&cc.egui_ctx);
        }
        // Inside `application:didFinishLaunching…`: a document that launched the app arrives once
        // launching finishes, so the delegate method must be in place now.
        let lifecycle = Lifecycle::install().map_err(|e| log::warn!("photocraft-ios: no lifecycle events: {e}")).ok();
        let last_tool = app.ui.tool;
        let mut shell = Self {
            app,
            lifecycle,
            pencil: None,
            keyboard: false,
            events: Rc::default(),
            input: PencilInput::default(),
            eraser,
            previous_tool: None,
            last_tool,
            background: false,
            modifiers: egui::Modifiers::default(),
        };
        shell.attach(&cc.egui_ctx);
        Box::new(shell)
    }

    /// Attaches the Pencil readers and the keyboard hook once winit's window and view exist.
    fn attach(&mut self, ctx: &egui::Context) {
        if self.pencil.is_none() {
            let events = self.events.clone();
            let wake = ctx.clone();
            match photocraft_tablet::ios::Monitor::attach(move |e| {
                if let Ok(mut q) = events.try_borrow_mut() {
                    if q.len() >= MOST_EVENTS {
                        q.pop_front();
                    }
                    q.push_back(e);
                }
                wake.request_repaint();
            }) {
                Ok(monitor) => self.pencil = Some(monitor),
                Err(e) => log::debug!("photocraft-ios: Pencil not attached yet: {e}"),
            }
        }
        if !self.keyboard {
            self.keyboard = photocraft_ios_sys::keyboard::install().is_ok();
        }
    }

    fn lifecycle(&mut self, ctx: &egui::Context) {
        let events = self.lifecycle.as_ref().map(Lifecycle::drain).unwrap_or_default();
        let mut opened = Vec::new();
        for event in events {
            match event {
                AppEvent::Background => {
                    self.background = true;
                    // iPadOS may end a backgrounded app without warning: write the crash-recovery
                    // copies of unsaved work now.
                    if let Some(flush) = self.app.services.flush_autosaves.as_mut() {
                        for (_, _, result) in flush() {
                            if let Err(e) = result {
                                log::warn!("photocraft-ios: autosave before backgrounding failed: {e}");
                            }
                        }
                    }
                }
                AppEvent::Foreground => {
                    self.background = false;
                    ctx.request_repaint();
                }
                AppEvent::MemoryWarning => free_caches(),
                AppEvent::Open(path) => opened.push(path.to_string_lossy().into_owned()),
            }
        }
        if !opened.is_empty() {
            self.app.open_paths(&opened);
        }
    }

    fn gestures(&mut self, ctx: &egui::Context, gestures: &[Gesture]) {
        for gesture in gestures {
            let action = match *gesture {
                Gesture::Tap(a) | Gesture::Squeeze(a) => a,
            };
            match action {
                PreferredAction::SwitchEraser => {
                    self.eraser.fetch_xor(true, Ordering::Relaxed);
                }
                PreferredAction::SwitchPrevious => {
                    if let Some(previous) = self.previous_tool {
                        self.app.ui.tool = previous;
                    }
                }
                PreferredAction::ShowColorPalette => {
                    photocraft_ui_egui::color_picker_ui::open(&mut self.app, "foreground");
                }
                PreferredAction::ShowInkAttributes | PreferredAction::ShowContextualPalette => {
                    // The brush picker at the Pencil (or the middle of the screen): size,
                    // hardness and presets, the iPad's "quick tool palette".
                    let at = ctx.input(|i| i.pointer.latest_pos()).unwrap_or_else(|| ctx.content_rect().center());
                    photocraft_ui_egui::brush_picker::open(&mut self.app, [at.x, at.y]);
                }
                PreferredAction::Ignore | PreferredAction::RunSystemShortcut => {}
            }
            ctx.request_repaint();
        }
    }

    /// Remembers the tool before the current one.
    fn follow_tool(&mut self) {
        let tool = self.app.ui.tool;
        if tool != self.last_tool {
            self.previous_tool = Some(self.last_tool);
            self.last_tool = tool;
        }
    }
}

/// Frees what can be rebuilt (the caches Edit › Purge › All empties), never undo history or the
/// clipboard: a memory warning must not lose the user's work.
fn free_caches() {
    let freed = photocraft_compose::purge_effect_cache()
        .saturating_add(photocraft_compose::masks::purge_cache())
        .saturating_add(photocraft_compose::shape_split::purge_cache())
        .saturating_add(photocraft_compose::lut_rows::purge_cache())
        .saturating_add(photocraft_paint::purge_mip_cache())
        .saturating_add(photocraft_engine::cmd::smart_cmds::purge_stack_cache())
        .saturating_add(photocraft_engine::cmd::smart_cmds::purge_source_cache());
    log::warn!("photocraft-ios: memory warning; freed {} MiB of caches", freed >> 20);
}

impl eframe::App for IosShell {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        let events: Vec<PencilEvent> = self.events.try_borrow_mut().map(|mut q| q.drain(..).collect()).unwrap_or_default();
        let eraser = self.eraser.load(Ordering::Relaxed);
        let feed = self.app.stylus.feed.clone();
        let gestures = self.input.apply(&events, raw_input, ctx.zoom_factor(), &mut |sample| {
            feed.set(sample.map(|mut s| {
                s.eraser = eraser;
                s
            }));
        });
        self.gestures(ctx, &gestures);
        // Hardware keyboard presses (winit reports none on iOS).
        let presses = photocraft_ios_sys::keyboard::drain();
        if !presses.is_empty() {
            let typing = ctx.egui_wants_keyboard_input();
            raw_input.events.extend(crate::keymap::events(&presses, typing, &mut self.modifiers, &mut photocraft_ios_sys::pasteboard::text));
        }
        eframe::App::raw_input_hook(&mut self.app, ctx, raw_input);
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.lifecycle(ctx);
        if self.pencil.is_none() || !self.keyboard {
            self.attach(ctx);
        }
        self.follow_tool();
        self.app.logic_frame(ctx, frame);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if self.background {
            return;
        }
        self.app.ui_frame(ui, frame);
        // egui-winit writes copied text to the clipboard on other platforms; it has none on iOS.
        let copied: Vec<String> = ui.ctx().output(|o| {
            o.commands
                .iter()
                .filter_map(|c| match c {
                    egui::OutputCommand::CopyText(t) => Some(t.clone()),
                    _ => None,
                })
                .collect()
        });
        if let Some(text) = copied.last() {
            photocraft_ios_sys::pasteboard::set_text(text);
        }
    }

    fn on_exit(&mut self) {
        eframe::App::on_exit(&mut self.app);
    }
}
