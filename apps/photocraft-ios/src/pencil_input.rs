//! Turns the Pencil readings `photocraft-tablet` reports into egui input, each frame, before
//! the app sees the frame's raw input.
//!
//! winit reports every touch, the Pencil's included, as a `Touch` with only its force, and
//! egui-winit makes the first touch down drive the pointer. That gives the app one pointer move
//! per frame and pen pressure without tilt. The runtime takes a frame with any `Touch` event as a
//! touch frame and ignores the stylus feed then, so for the Pencil this module:
//!
//! - drops the Pencil's own `Touch` events (fingers keep theirs, for gestures);
//! - when the Pencil drives the pointer, replaces the frame's pointer moves with one move per
//!   coalesced reading (up to 240 Hz) and queues one [`PenSample`] per move in the stylus feed,
//!   in the same order, so the runtime pairs them one to one;
//! - turns hovering (Pencil hover, trackpad pointer) into pointer moves, so the brush cursor
//!   shows before the tip touches, and the end of a hover into `PointerGone`.
//!
//! The Pencil's double-tap and squeeze are passed on as [`Gesture`]s for the shell to act on.

use std::collections::HashSet;

use photocraft_tablet::uikit::{Contact, PencilEvent, Phase, PreferredAction, TouchKind};
use photocraft_ui_egui::stylus::PenSample;

/// A Pencil gesture that isn't pointer input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    /// A double-tap on the barrel.
    Tap(PreferredAction),
    /// A squeeze (Apple Pencil Pro), reported when it ends.
    Squeeze(PreferredAction),
}

/// What carries over from one frame to the next.
#[derive(Debug, Default)]
pub struct PencilInput {
    /// Touches down (any kind), by id, in the order they began.
    down: Vec<(u64, TouchKind)>,
    /// The touch that drives egui's pointer: the first one down while none was (egui-winit's rule).
    pointer_touch: Option<u64>,
    /// Pencil touch ids seen and not yet ended: their `Touch` events are dropped.
    pencils: HashSet<u64>,
    /// Ids of Pencil touches that ended in an earlier frame, kept so a late `Touch` event for them
    /// is still dropped (winit reports the end after the recognizer).
    ended: Vec<u64>,
    /// A hover is showing the pointer.
    hovering: bool,
}

/// How many ended Pencil ids to remember.
const ENDED: usize = 8;

/// One pointer move to make, with its reading.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Move {
    pos: egui::Pos2,
    sample: Option<PenSample>,
    /// The move goes before the press (the reading the touch began with).
    before_press: bool,
}

impl PencilInput {
    /// Rewrites `raw` for the frame with `events` (oldest first), writing the pen readings into
    /// `feed` in the order of the moves it makes. `zoom` is egui's zoom factor: event positions
    /// are window points, egui's are window points divided by it. Returns the frame's gestures.
    pub fn apply(&mut self, events: &[PencilEvent], raw: &mut egui::RawInput, zoom: f32, feed: &mut dyn FnMut(Option<PenSample>)) -> Vec<Gesture> {
        let zoom = if zoom.is_finite() && zoom > 0.0 { zoom } else { 1.0 };
        let at = |x: f32, y: f32| egui::pos2(x / zoom, y / zoom);
        let mut gestures = Vec::new();
        let mut moves: Vec<Move> = Vec::new();
        let mut pencil_drives = false;
        let mut lifted = false;
        let mut hover: Option<Move> = None;
        let mut hover_ended = false;
        let mut hovers: Vec<Move> = Vec::new();
        for event in events {
            match *event {
                PencilEvent::Contact(c) => {
                    self.track(&c);
                    if c.kind == TouchKind::Pencil && self.pointer_touch == Some(c.id) {
                        pencil_drives = true;
                        moves.push(Move { pos: at(c.x, c.y), sample: c.sample.map(to_pen), before_press: c.phase == Phase::Began });
                        // A contact ends any hover: the press takes the pointer over.
                        hover = None;
                        hovers.clear();
                        hover_ended = false;
                    }
                    if matches!(c.phase, Phase::Ended | Phase::Cancelled) {
                        lifted |= c.kind == TouchKind::Pencil && pencil_drives;
                        self.untrack(c.id);
                    }
                }
                PencilEvent::Hover { x, y, sample, .. } if self.down.is_empty() => {
                    let m = Move { pos: at(x, y), sample: sample.map(to_pen), before_press: false };
                    hovers.push(m);
                    hover = Some(m);
                    hover_ended = false;
                }
                PencilEvent::Hover { .. } => {}
                PencilEvent::HoverEnded => hover_ended = true,
                PencilEvent::Tap(action) => gestures.push(Gesture::Tap(action)),
                PencilEvent::Squeeze { phase: Phase::Ended, action } => gestures.push(Gesture::Squeeze(action)),
                PencilEvent::Squeeze { .. } => {}
            }
        }
        self.drop_pencil_touches(raw);
        if pencil_drives {
            route_moves(raw, &moves, feed);
            if lifted {
                // The stroke's readings stay queued for this frame's moves; the pen is off the glass.
                feed(None);
            }
            self.hovering = false;
        } else if !hovers.is_empty() {
            for m in &hovers {
                feed(m.sample);
                raw.events.push(egui::Event::PointerMoved(m.pos));
            }
            self.hovering = hover.is_some();
        }
        if hover_ended && self.hovering && self.down.is_empty() {
            raw.events.push(egui::Event::PointerGone);
            feed(None);
            self.hovering = false;
        }
        gestures
    }

    /// Whether a finger is on the glass (the app reads it for its touch gestures).
    pub fn fingers_down(&self) -> usize {
        self.down.iter().filter(|(_, k)| *k == TouchKind::Finger).count()
    }

    fn track(&mut self, c: &Contact) {
        if c.phase == Phase::Began && !self.down.iter().any(|(id, _)| *id == c.id) {
            if self.down.is_empty() {
                self.pointer_touch = Some(c.id);
            }
            self.down.push((c.id, c.kind));
        }
        if c.kind == TouchKind::Pencil {
            self.pencils.insert(c.id);
        }
    }

    fn untrack(&mut self, id: u64) {
        self.down.retain(|(d, _)| *d != id);
        if self.pointer_touch == Some(id) {
            self.pointer_touch = None;
        }
        if self.pencils.remove(&id) {
            if self.ended.len() >= ENDED {
                self.ended.remove(0);
            }
            self.ended.push(id);
        }
    }

    /// Drops the `Touch` events of Pencil touches (current or recently ended).
    fn drop_pencil_touches(&self, raw: &mut egui::RawInput) {
        raw.events.retain(|e| match e {
            egui::Event::Touch { id, .. } => !(self.pencils.contains(&id.0) || self.ended.contains(&id.0)),
            _ => true,
        });
    }
}

fn to_pen(s: photocraft_tablet::Sample) -> PenSample {
    PenSample { pressure: s.pressure, tilt_x: s.tilt_x, tilt_y: s.tilt_y, rotation: s.rotation, eraser: s.eraser }
}

/// Replaces the frame's pointer moves with `moves`: the first reading before the press, the rest
/// before the release (or at the end). Each move's reading goes into `feed` in the same order.
fn route_moves(raw: &mut egui::RawInput, moves: &[Move], feed: &mut dyn FnMut(Option<PenSample>)) {
    let mut out = Vec::with_capacity(raw.events.len() + moves.len());
    let mut pending = moves.iter().peekable();
    let mut emit = |out: &mut Vec<egui::Event>, m: &Move| {
        if m.sample.is_some() {
            feed(m.sample);
        }
        out.push(egui::Event::PointerMoved(m.pos));
    };
    for e in std::mem::take(&mut raw.events) {
        match e {
            egui::Event::PointerMoved(_) => {}
            egui::Event::PointerButton { pressed: true, .. } => {
                while let Some(m) = pending.next_if(|m| m.before_press) {
                    emit(&mut out, m);
                }
                out.push(e);
            }
            egui::Event::PointerButton { pressed: false, .. } | egui::Event::PointerGone => {
                for m in pending.by_ref() {
                    emit(&mut out, m);
                }
                out.push(e);
            }
            other => out.push(other),
        }
    }
    for m in pending {
        emit(&mut out, m);
    }
    raw.events = out;
}

#[cfg(test)]
mod tests {
    use super::*;
    use photocraft_tablet::Sample;

    fn pencil(id: u64, phase: Phase, x: f32, pressure: f32, coalesced: bool) -> PencilEvent {
        let sample = Sample { pressure, tilt_x: 30.0, tilt_y: 0.0, rotation: 0.0, eraser: false };
        PencilEvent::Contact(Contact { id, kind: TouchKind::Pencil, phase, x, y: 10.0, time: 0.0, sample: Some(sample), coalesced })
    }

    fn finger(id: u64, phase: Phase) -> PencilEvent {
        PencilEvent::Contact(Contact { id, kind: TouchKind::Finger, phase, x: 0.0, y: 0.0, time: 0.0, sample: None, coalesced: false })
    }

    fn touch(id: u64, phase: egui::TouchPhase) -> egui::Event {
        egui::Event::Touch { device_id: egui::TouchDeviceId(0), id: egui::TouchId(id), phase, pos: egui::pos2(1.0, 1.0), force: Some(0.5) }
    }

    fn button(pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos: egui::pos2(1.0, 1.0), button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }
    }

    fn raw(events: Vec<egui::Event>) -> egui::RawInput {
        egui::RawInput { events, ..Default::default() }
    }

    fn moves(raw: &egui::RawInput) -> Vec<f32> {
        raw.events.iter().filter_map(|e| if let egui::Event::PointerMoved(p) = e { Some(p.x) } else { None }).collect()
    }

    #[test]
    fn coalesced_readings_become_one_move_each_with_one_sample_each() {
        let mut input = PencilInput::default();
        let mut fed = Vec::new();
        // Frame 1: the Pencil goes down.
        let mut r = raw(vec![touch(7, egui::TouchPhase::Start), egui::Event::PointerMoved(egui::pos2(1.0, 1.0)), button(true)]);
        input.apply(&[pencil(7, Phase::Began, 2.0, 0.3, false)], &mut r, 1.0, &mut |s| fed.push(s));
        assert!(!r.events.iter().any(|e| matches!(e, egui::Event::Touch { .. })), "the Pencil's touch events are dropped");
        assert_eq!(moves(&r), [2.0]);
        let press = r.events.iter().position(|e| matches!(e, egui::Event::PointerButton { pressed: true, .. }));
        let first_move = r.events.iter().position(|e| matches!(e, egui::Event::PointerMoved(_)));
        assert!(first_move < press, "the touch-down reading moves the pointer before the press");
        // Frame 2: three coalesced readings, one winit move.
        fed.clear();
        let mut r = raw(vec![touch(7, egui::TouchPhase::Move), egui::Event::PointerMoved(egui::pos2(9.0, 1.0))]);
        let events = [pencil(7, Phase::Moved, 3.0, 0.4, true), pencil(7, Phase::Moved, 4.0, 0.5, true), pencil(7, Phase::Moved, 5.0, 0.6, false)];
        input.apply(&events, &mut r, 1.0, &mut |s| fed.push(s));
        assert_eq!(moves(&r), [3.0, 4.0, 5.0]);
        assert_eq!(fed.iter().map(|s| s.map(|s| s.pressure)).collect::<Vec<_>>(), [Some(0.4), Some(0.5), Some(0.6)]);
        assert!(fed.iter().all(|s| s.is_some_and(|s| s.tilt_x > 0.0)), "tilt reaches the feed");
        // Frame 3: the Pencil lifts; its last readings land before the release, then the pen leaves.
        fed.clear();
        let mut r = raw(vec![touch(7, egui::TouchPhase::End), button(false), egui::Event::PointerGone]);
        input.apply(&[pencil(7, Phase::Moved, 6.0, 0.5, true), pencil(7, Phase::Ended, 7.0, 0.5, false)], &mut r, 1.0, &mut |s| fed.push(s));
        let release = r.events.iter().position(|e| matches!(e, egui::Event::PointerButton { pressed: false, .. }));
        let last_move = r.events.iter().rposition(|e| matches!(e, egui::Event::PointerMoved(_)));
        assert!(last_move < release);
        assert_eq!(fed.last(), Some(&None));
    }

    #[test]
    fn positions_follow_egui_zoom() {
        let mut input = PencilInput::default();
        let mut r = raw(vec![button(true)]);
        input.apply(&[pencil(1, Phase::Began, 30.0, 0.5, false)], &mut r, 1.5, &mut |_| {});
        assert_eq!(moves(&r), [20.0]);
    }

    #[test]
    fn a_finger_down_first_keeps_the_pointer_and_its_touches() {
        let mut input = PencilInput::default();
        let mut r = raw(vec![touch(1, egui::TouchPhase::Start), touch(2, egui::TouchPhase::Start), egui::Event::PointerMoved(egui::pos2(0.0, 0.0))]);
        let mut fed = 0;
        input.apply(&[finger(1, Phase::Began), pencil(2, Phase::Began, 5.0, 0.5, false)], &mut r, 1.0, &mut |_| fed += 1);
        assert_eq!(moves(&r), [0.0], "the finger's pointer move stays");
        assert_eq!(fed, 0);
        let touches: Vec<u64> = r.events.iter().filter_map(|e| if let egui::Event::Touch { id, .. } = e { Some(id.0) } else { None }).collect();
        assert_eq!(touches, [1], "only the Pencil's touch is dropped");
        assert_eq!(input.fingers_down(), 1);
    }

    #[test]
    fn hover_moves_the_pointer_and_its_end_removes_it() {
        let mut input = PencilInput::default();
        let mut fed = Vec::new();
        let pose = Sample { pressure: 0.0, tilt_x: 10.0, tilt_y: 0.0, rotation: 0.0, eraser: false };
        let mut r = raw(vec![]);
        input.apply(&[PencilEvent::Hover { x: 4.0, y: 4.0, sample: Some(pose), z_offset: Some(0.3) }], &mut r, 1.0, &mut |s| fed.push(s));
        assert_eq!(moves(&r), [4.0]);
        assert_eq!(fed.len(), 1);
        let mut r = raw(vec![]);
        input.apply(&[PencilEvent::HoverEnded], &mut r, 1.0, &mut |s| fed.push(s));
        assert!(matches!(r.events[..], [egui::Event::PointerGone]));
        assert_eq!(fed.last(), Some(&None));
        // A hover end with nothing hovering adds nothing.
        let mut r = raw(vec![]);
        input.apply(&[PencilEvent::HoverEnded], &mut r, 1.0, &mut |_| {});
        assert!(r.events.is_empty());
    }

    #[test]
    fn a_touch_down_in_the_same_frame_takes_over_from_the_hover() {
        let mut input = PencilInput::default();
        let mut r = raw(vec![button(true)]);
        let events =
            [PencilEvent::Hover { x: 1.0, y: 1.0, sample: None, z_offset: Some(0.1) }, PencilEvent::HoverEnded, pencil(3, Phase::Began, 2.0, 0.5, false)];
        input.apply(&events, &mut r, 1.0, &mut |_| {});
        assert_eq!(moves(&r), [2.0]);
        assert!(!r.events.iter().any(|e| matches!(e, egui::Event::PointerGone)), "no PointerGone under the press");
    }

    #[test]
    fn gestures_pass_through() {
        let mut input = PencilInput::default();
        let mut r = raw(vec![]);
        let events = [
            PencilEvent::Tap(PreferredAction::SwitchEraser),
            PencilEvent::Squeeze { phase: Phase::Began, action: PreferredAction::ShowContextualPalette },
            PencilEvent::Squeeze { phase: Phase::Ended, action: PreferredAction::ShowContextualPalette },
        ];
        let g = input.apply(&events, &mut r, 1.0, &mut |_| {});
        assert_eq!(g, [Gesture::Tap(PreferredAction::SwitchEraser), Gesture::Squeeze(PreferredAction::ShowContextualPalette)]);
    }

    #[test]
    fn a_late_touch_event_of_an_ended_pencil_is_still_dropped() {
        let mut input = PencilInput::default();
        input.apply(&[pencil(9, Phase::Began, 1.0, 0.5, false), pencil(9, Phase::Ended, 1.0, 0.5, false)], &mut raw(vec![]), 1.0, &mut |_| {});
        let mut r = raw(vec![touch(9, egui::TouchPhase::End)]);
        input.apply(&[], &mut r, 1.0, &mut |_| {});
        assert!(r.events.is_empty());
    }
}
