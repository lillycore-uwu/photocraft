//! Fingers on the canvas navigate instead of painting (touch screens; Preferences › Tools › Draw
//! with Fingers off, the default on iPadOS). A pen, a mouse and fingers anywhere else work as
//! before: only a touch sequence whose first finger lands on uncovered canvas is read here.
//!
//! The first finger's press is held back until the gesture is known, so no tool ever sees a
//! press that turns out to be a gesture (a two-finger pinch leaves no dab):
//!
//! - one finger moving past [`SLOP`]: a pan. The press is replayed where the finger landed and
//!   [`Effect::StartPan`] asks the app to lend the Hand tool for the drag (rotation, flips and
//!   flick panning as the Hand tool has them);
//! - a second finger: the framework's two-finger pan, pinch zoom and rotation (Enable Gestures)
//!   take over; a pan under way ends where the first finger is;
//! - one finger held still for [`HOLD_SECS`]: a right click there (the canvas's context menu);
//! - a quick tap of two fingers: [`Effect::Undo`]; of three fingers: [`Effect::Redo`];
//! - a one-finger tap: nothing.
//!
//! The `Touch` events themselves always pass, for egui's multi-touch state. A pen touching the
//! glass while fingers are down (a resting palm) turns the fingers' sequence passive: the pen
//! paints, the palm neither pans nor right-clicks nor undoes.

use egui::{Event, Pos2, TouchId, TouchPhase};

use crate::PhotocraftApp;
use crate::state::Tool;

/// How far (points) a finger moves before it pans rather than taps or holds.
pub(crate) const SLOP: f32 = 10.0;
/// How long (seconds) one still finger is held for a right click.
pub(crate) const HOLD_SECS: f64 = 0.5;
/// The longest (seconds) a two- or three-finger tap lasts.
pub(crate) const TAP_SECS: f64 = 0.35;

/// What the app does for the gesture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Effect {
    /// A one-finger pan began: lend the Hand tool until the fingers are up.
    StartPan,
    Undo,
    Redo,
    /// Nothing happened yet, but a held finger turns into a right click at this time (seconds):
    /// run a frame then.
    WakeAt(f64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// The first finger is down and still; nothing has reached a tool.
    Pending,
    /// One finger pans with the lent Hand tool (its press was replayed).
    Panning,
    /// Two or more fingers: the framework's gestures, no pointer presses.
    Fingers,
    /// The hold became a right click; nothing more until the fingers are up.
    Held,
    /// A pen touched while the fingers were down: they are a resting hand, and do nothing.
    Resting,
}

#[derive(Clone, Debug)]
struct Sequence {
    /// The first finger landed on uncovered canvas; otherwise the sequence is only followed.
    on_canvas: bool,
    start: Pos2,
    since: f64,
    fingers: Vec<(TouchId, Pos2)>,
    most: usize,
    moved: bool,
    mode: Mode,
}

/// The touch sequence under way, if any.
#[derive(Clone, Debug, Default)]
pub(crate) struct TouchCanvas {
    seq: Option<Sequence>,
    /// A sequence that ended earlier in the frame being read still owns its pointer buttons.
    ended: Option<Sequence>,
}

impl TouchCanvas {
    /// Whether a finger sequence that started on the canvas is under way.
    pub(crate) fn active(&self) -> bool {
        self.seq.as_ref().is_some_and(|s| s.on_canvas)
    }

    /// Rewrites one frame's `events` (read at `now`, seconds). `on_canvas` says whether a point
    /// is uncovered canvas; `pen` whether a pen is touching the glass. Returns what the app should do.
    pub(crate) fn filter(&mut self, events: &mut Vec<Event>, now: f64, pen: bool, on_canvas: &dyn Fn(Pos2) -> bool) -> Vec<Effect> {
        let mut effects = Vec::new();
        let mut out = Vec::with_capacity(events.len() + 4);
        self.ended = None;
        if pen && let Some(seq) = self.seq.as_mut() {
            seq.mode = Mode::Resting;
        }
        self.hold(now, &mut out);
        for event in std::mem::take(events) {
            match event {
                Event::Touch { id, phase, pos, force, .. } if !is_pen(force) => {
                    self.touch(Finger { id, phase, pos }, now, on_canvas, &mut out, &mut effects);
                    out.push(event);
                }
                Event::PointerButton { .. } if self.owns_buttons() => {}
                other => out.push(other),
            }
        }
        self.hold(now, &mut out);
        if let Some(s) = self.seq.as_ref().filter(|s| s.on_canvas && s.mode == Mode::Pending && s.fingers.len() == 1 && !s.moved) {
            effects.push(Effect::WakeAt(s.since + HOLD_SECS));
        }
        *events = out;
        effects
    }

    /// Pointer buttons belong to the gesture (held back) while a canvas sequence is pending, has
    /// several fingers or was a hold; a pan's buttons are the Hand tool's.
    fn owns_buttons(&self) -> bool {
        let owns = |s: &Sequence| s.on_canvas && !matches!(s.mode, Mode::Panning | Mode::Resting);
        self.seq.as_ref().is_some_and(owns) || self.ended.as_ref().is_some_and(owns)
    }

    fn touch(&mut self, finger: Finger, now: f64, on_canvas: &dyn Fn(Pos2) -> bool, out: &mut Vec<Event>, effects: &mut Vec<Effect>) {
        let Finger { id, phase, pos } = finger;
        match phase {
            TouchPhase::Start => {
                let seq = self.seq.get_or_insert_with(|| Sequence {
                    on_canvas: on_canvas(pos),
                    start: pos,
                    since: now,
                    fingers: Vec::new(),
                    most: 0,
                    moved: false,
                    mode: Mode::Pending,
                });
                if seq.fingers.is_empty() {
                    seq.start = pos;
                    seq.since = now;
                }
                seq.fingers.retain(|(f, _)| *f != id);
                seq.fingers.push((id, pos));
                seq.most = seq.most.max(seq.fingers.len());
                if seq.fingers.len() >= 2 {
                    if seq.mode == Mode::Panning
                        && let Some(&(_, at)) = seq.fingers.first()
                    {
                        // The second finger ends the one-finger pan where the first one is.
                        out.push(button(egui::PointerButton::Primary, at, false));
                    }
                    if seq.mode == Mode::Pending || seq.mode == Mode::Panning {
                        seq.mode = Mode::Fingers;
                    }
                }
            }
            TouchPhase::Move => {
                let Some(seq) = self.seq.as_mut() else { return };
                if let Some(f) = seq.fingers.iter_mut().find(|(f, _)| *f == id) {
                    f.1 = pos;
                }
                if pos.distance(seq.start) > SLOP {
                    seq.moved = true;
                }
                if seq.on_canvas && seq.mode == Mode::Pending && seq.fingers.len() == 1 && seq.moved {
                    seq.mode = Mode::Panning;
                    effects.push(Effect::StartPan);
                    // The press the tool never saw, where the finger landed, then the move.
                    out.push(Event::PointerMoved(seq.start));
                    out.push(button(egui::PointerButton::Primary, seq.start, true));
                    out.push(Event::PointerMoved(pos));
                }
            }
            TouchPhase::End | TouchPhase::Cancel => {
                let Some(seq) = self.seq.as_mut() else { return };
                seq.fingers.retain(|(f, _)| *f != id);
                if !seq.fingers.is_empty() {
                    return;
                }
                let tap = phase == TouchPhase::End && seq.on_canvas && !seq.moved && seq.mode == Mode::Fingers && now - seq.since <= TAP_SECS;
                match seq.most {
                    2 if tap => effects.push(Effect::Undo),
                    3 if tap => effects.push(Effect::Redo),
                    _ => {}
                }
                self.ended = self.seq.take();
            }
        }
    }

    /// A still finger held long enough becomes a right click.
    fn hold(&mut self, now: f64, out: &mut Vec<Event>) {
        let Some(seq) = self.seq.as_mut() else { return };
        if seq.on_canvas && seq.mode == Mode::Pending && seq.fingers.len() == 1 && !seq.moved && now - seq.since >= HOLD_SECS {
            seq.mode = Mode::Held;
            let at = seq.fingers.first().map_or(seq.start, |f| f.1);
            out.push(Event::PointerMoved(at));
            out.push(button(egui::PointerButton::Secondary, at, true));
            out.push(button(egui::PointerButton::Secondary, at, false));
        }
    }
}

/// Reads the frame's finger gestures on the canvas before the pass (the app's raw input hook).
pub(crate) fn run(app: &mut PhotocraftApp, ctx: &egui::Context, raw: &mut egui::RawInput) {
    // The Hand tool lent for a pan goes back once its fingers are up: the release reached it in the
    // frame before. A tool picked meanwhile stays.
    if !app.stylus.touch.active()
        && let Some(tool) = app.stylus.lent_hand.take()
        && app.ui.tool == Tool::Hand
    {
        app.ui.tool = tool;
    }
    if app.session.prefs().tools.draw_with_fingers {
        return;
    }
    if !app.stylus.touch.active() && !raw.events.iter().any(|e| matches!(e, Event::Touch { .. })) {
        return;
    }
    let now = raw.time.unwrap_or_else(|| ctx.input(|i| i.time));
    // A pen on the glass (the stylus feed's contact) makes resting fingers passive.
    let pen = app.stylus.feed.get().is_some_and(|s| s.pressure > 0.0);
    let mut touch = std::mem::take(&mut app.stylus.touch);
    let effects = {
        let app = &*app;
        touch.filter(&mut raw.events, now, pen, &|p| matches!(app.drop_to(ctx, Some(p)), crate::file_open::DropTo::Canvas { .. }))
    };
    app.stylus.touch = touch;
    for effect in effects {
        match effect {
            Effect::StartPan => {
                if app.ui.tool != Tool::Hand {
                    app.stylus.lent_hand = Some(app.ui.tool);
                    app.ui.tool = Tool::Hand;
                }
            }
            Effect::Undo => run_command(app, "edit.undo"),
            Effect::Redo => run_command(app, "edit.redo"),
            Effect::WakeAt(at) => ctx.request_repaint_after(std::time::Duration::from_secs_f64((at - now).clamp(0.0, HOLD_SECS))),
        }
    }
}

fn run_command(app: &mut PhotocraftApp, id: &str) {
    // Nothing to undo or redo is no error worth a notice: the gesture just does nothing.
    if let Err(e) = app.run(id, serde_json::json!({})) {
        log::debug!("touch gesture {id}: {e}");
    }
}

/// One finger's `Touch` event.
struct Finger {
    id: TouchId,
    phase: TouchPhase,
    pos: Pos2,
}

/// A touch with pressure is a pen (Windows reports pens as touches with force); fingers have none.
fn is_pen(force: Option<f32>) -> bool {
    force.is_some_and(|f| f > 0.0)
}

fn button(button: egui::PointerButton, pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button, pressed, modifiers: egui::Modifiers::default() }
}

#[cfg(test)]
mod tests;
