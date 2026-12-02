use super::*;

fn touch(id: u64, phase: TouchPhase, x: f32) -> Event {
    Event::Touch { device_id: egui::TouchDeviceId(0), id: TouchId(id), phase, pos: egui::pos2(x, 100.0), force: None }
}

/// What egui-winit sends for the touch that drives the pointer.
fn press(x: f32, pressed: bool) -> Event {
    button(egui::PointerButton::Primary, egui::pos2(x, 100.0), pressed)
}

/// Everything left of x = 500 is canvas.
fn canvas(p: Pos2) -> bool {
    p.x < 500.0
}

fn buttons(events: &[Event]) -> Vec<(egui::PointerButton, bool)> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::PointerButton { button, pressed, .. } => Some((*button, *pressed)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_finger_on_the_canvas_presses_nothing_until_it_moves() {
    let mut t = TouchCanvas::default();
    let mut ev = vec![touch(1, TouchPhase::Start, 100.0), Event::PointerMoved(egui::pos2(100.0, 100.0)), press(100.0, true)];
    let fx = t.filter(&mut ev, 0.0, false, &canvas);
    assert!(buttons(&ev).is_empty(), "the press is held back");
    assert!(ev.iter().any(|e| matches!(e, Event::Touch { .. })), "touch events pass");
    assert_eq!(fx, [Effect::WakeAt(HOLD_SECS)]);
    assert!(t.active());
    // It moves: a pan, with the press replayed where the finger landed.
    let mut ev = vec![touch(1, TouchPhase::Move, 150.0), Event::PointerMoved(egui::pos2(150.0, 100.0))];
    let fx = t.filter(&mut ev, 0.1, false, &canvas);
    assert_eq!(fx, [Effect::StartPan]);
    assert_eq!(buttons(&ev), [(egui::PointerButton::Primary, true)]);
    let at = ev.iter().find_map(|e| if let Event::PointerButton { pos, .. } = e { Some(pos.x) } else { None });
    assert_eq!(at, Some(100.0));
    // The release reaches the Hand tool.
    let mut ev = vec![touch(1, TouchPhase::End, 150.0), press(150.0, false)];
    t.filter(&mut ev, 0.2, false, &canvas);
    assert_eq!(buttons(&ev), [(egui::PointerButton::Primary, false)]);
    assert!(!t.active());
}

#[test]
fn two_fingers_never_press_and_a_quick_tap_undoes() {
    let mut t = TouchCanvas::default();
    let mut ev = vec![touch(1, TouchPhase::Start, 100.0), press(100.0, true), touch(2, TouchPhase::Start, 140.0)];
    t.filter(&mut ev, 0.0, false, &canvas);
    let mut ev = vec![touch(1, TouchPhase::End, 100.0), touch(2, TouchPhase::End, 140.0), press(100.0, false)];
    let fx = t.filter(&mut ev, 0.2, false, &canvas);
    assert!(buttons(&ev).is_empty(), "the release of the held-back press is held back too");
    assert_eq!(fx, [Effect::Undo]);
}

#[test]
fn a_three_finger_tap_redoes_and_a_slow_or_moving_one_does_nothing() {
    let mut t = TouchCanvas::default();
    let mut ev = vec![touch(1, TouchPhase::Start, 100.0), touch(2, TouchPhase::Start, 120.0), touch(3, TouchPhase::Start, 140.0)];
    t.filter(&mut ev, 0.0, false, &canvas);
    let mut ev = vec![touch(1, TouchPhase::End, 100.0), touch(2, TouchPhase::End, 120.0), touch(3, TouchPhase::End, 140.0)];
    assert_eq!(t.filter(&mut ev, 0.1, false, &canvas), [Effect::Redo]);

    let mut ev = vec![touch(1, TouchPhase::Start, 100.0), touch(2, TouchPhase::Start, 120.0)];
    t.filter(&mut ev, 1.0, false, &canvas);
    let mut ev = vec![touch(1, TouchPhase::End, 100.0), touch(2, TouchPhase::End, 120.0)];
    assert!(t.filter(&mut ev, 1.0 + TAP_SECS + 0.1, false, &canvas).is_empty(), "too slow for a tap");

    let mut ev = vec![touch(1, TouchPhase::Start, 100.0), touch(2, TouchPhase::Start, 120.0)];
    t.filter(&mut ev, 2.0, false, &canvas);
    let mut ev = vec![touch(1, TouchPhase::Move, 200.0), touch(1, TouchPhase::End, 200.0), touch(2, TouchPhase::End, 120.0)];
    assert!(t.filter(&mut ev, 2.1, false, &canvas).is_empty(), "a pinch or pan is no tap");
}

#[test]
fn a_second_finger_ends_a_one_finger_pan() {
    let mut t = TouchCanvas::default();
    t.filter(&mut vec![touch(1, TouchPhase::Start, 100.0), press(100.0, true)], 0.0, false, &canvas);
    t.filter(&mut vec![touch(1, TouchPhase::Move, 150.0)], 0.1, false, &canvas);
    let mut ev = vec![touch(2, TouchPhase::Start, 200.0)];
    t.filter(&mut ev, 0.2, false, &canvas);
    assert_eq!(buttons(&ev), [(egui::PointerButton::Primary, false)], "the pan's drag ends");
    // From then on egui's own button events are held back.
    let mut ev = vec![touch(1, TouchPhase::End, 150.0), touch(2, TouchPhase::End, 200.0), press(150.0, false)];
    t.filter(&mut ev, 0.3, false, &canvas);
    assert!(buttons(&ev).is_empty());
}

#[test]
fn a_held_finger_right_clicks_once() {
    let mut t = TouchCanvas::default();
    t.filter(&mut vec![touch(1, TouchPhase::Start, 100.0), press(100.0, true)], 0.0, false, &canvas);
    let mut ev = Vec::new();
    t.filter(&mut ev, HOLD_SECS + 0.01, false, &canvas);
    assert_eq!(buttons(&ev), [(egui::PointerButton::Secondary, true), (egui::PointerButton::Secondary, false)]);
    let mut ev = Vec::new();
    t.filter(&mut ev, HOLD_SECS + 0.5, false, &canvas);
    assert!(ev.is_empty(), "one right click per hold");
    let mut ev = vec![touch(1, TouchPhase::End, 100.0), press(100.0, false)];
    assert!(t.filter(&mut ev, 2.0, false, &canvas).is_empty());
    assert!(buttons(&ev).is_empty());
}

#[test]
fn fingers_off_the_canvas_and_pens_are_left_alone() {
    let mut t = TouchCanvas::default();
    let mut ev = vec![touch(1, TouchPhase::Start, 600.0), press(600.0, true)];
    assert!(t.filter(&mut ev, 0.0, false, &canvas).is_empty());
    assert_eq!(buttons(&ev), [(egui::PointerButton::Primary, true)], "a toolbar tap is a tap");
    let mut ev = vec![touch(1, TouchPhase::End, 600.0), press(600.0, false)];
    t.filter(&mut ev, 0.1, false, &canvas);
    assert_eq!(buttons(&ev), [(egui::PointerButton::Primary, false)]);

    // A pen (a touch with force, as Windows reports one) paints on the canvas as before.
    let pen = Event::Touch { device_id: egui::TouchDeviceId(0), id: TouchId(9), phase: TouchPhase::Start, pos: egui::pos2(100.0, 100.0), force: Some(0.4) };
    let mut ev = vec![pen, press(100.0, true)];
    assert!(t.filter(&mut ev, 1.0, false, &canvas).is_empty());
    assert_eq!(buttons(&ev), [(egui::PointerButton::Primary, true)]);
}

#[test]
fn a_resting_palm_does_nothing_while_a_pen_paints() {
    let mut t = TouchCanvas::default();
    // The palm lands on the canvas: held back, as any finger.
    let mut ev = vec![touch(1, TouchPhase::Start, 100.0)];
    t.filter(&mut ev, 0.0, false, &canvas);
    // The pen touches: its press (made by the platform) gets through, and the palm turns passive.
    let mut ev = vec![press(120.0, true)];
    let fx = t.filter(&mut ev, 0.1, true, &canvas);
    assert_eq!(buttons(&ev), [(egui::PointerButton::Primary, true)]);
    assert!(fx.is_empty(), "no hold timer for a resting palm");
    // Held well past the hold time: no right click, and lifting is no tap.
    let mut ev = Vec::new();
    t.filter(&mut ev, 2.0, true, &canvas);
    assert!(buttons(&ev).is_empty());
    let mut ev = vec![touch(1, TouchPhase::End, 100.0)];
    assert!(t.filter(&mut ev, 2.1, false, &canvas).is_empty());
}
