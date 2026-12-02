//! Apple Pencil input on iPadOS. Allows `unsafe` (Objective-C class definitions and the
//! `super` calls UIKit requires of them, each with a `SAFETY:` comment); everything it reads goes
//! through the pure, tested mapping in [`crate::uikit`].
//!
//! [`Monitor::attach`] adds three things to winit's view, none of which takes touches away from
//! winit (so egui still gets its pointer and touch events):
//!
//! - a gesture recognizer that never recognizes (`cancelsTouchesInView = false`, no delays,
//!   recognizes simultaneously with every other recognizer). UIKit hands a recognizer each touch
//!   before the view's own `touchesBegan:` and friends, so a reading is reported before winit
//!   reports the same touch. It reads every touch's kind and, for the Pencil, every coalesced
//!   sample (`coalescedTouchesForTouch:`, up to 240 Hz) with force, altitude, azimuth and roll;
//! - a `UIHoverGestureRecognizer`: the Pencil's position, height and pose before it touches
//!   (iPads with Pencil hover), and the trackpad pointer;
//! - a `UIPencilInteraction`: double-tap and squeeze, with the user's preferred action.
//!
//! Optional selectors (newer than the deployment target) are asked for with
//! `respondsToSelector:` first: hover `zOffset` (16.1), hover angles (16.4), `rollAngle` (17.5).

#![allow(unsafe_code)]

use std::cell::Cell;
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_foundation::NSSet;
use objc2_ui_kit::{
    UIApplication, UIEvent, UIGestureRecognizer, UIGestureRecognizerDelegate, UIGestureRecognizerState, UIHoverGestureRecognizer, UIPencilInteraction,
    UIPencilInteractionDelegate, UIPencilInteractionPhase, UIPencilInteractionSqueeze, UIPencilInteractionTap, UITouch, UIView, UIWindowScene,
};

use crate::Error;
use crate::uikit::{Contact, PencilEvent, Phase, PreferredAction, RawPencil, TouchKind};

/// Where the glue reports. Runs on the main thread, inside UIKit's event dispatch.
type Sink = Rc<dyn Fn(PencilEvent)>;

/// Calls the sink without letting a panic unwind into UIKit (which would abort).
fn emit(sink: &Sink, event: PencilEvent) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| sink(event)));
}

pub struct RecognizerIvars {
    sink: Sink,
    /// Touches down that the recognizer has seen begin and not yet end.
    active: Cell<usize>,
}

define_class!(
    // SAFETY: `UIGestureRecognizer` may be subclassed; the overrides below keep the signatures
    // UIKit declares and call `super` first, as `UIGestureRecognizerSubclass.h` requires.
    #[unsafe(super(UIGestureRecognizer, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PhotoCraftPencilTouchReader"]
    #[ivars = RecognizerIvars]
    struct TouchReader;

    // SAFETY: `NSObjectProtocol` has no requirements beyond being an `NSObject`.
    unsafe impl NSObjectProtocol for TouchReader {}

    impl TouchReader {
        #[unsafe(method(touchesBegan:withEvent:))]
        fn touches_began(&self, touches: &NSSet<UITouch>, event: &UIEvent) {
            // SAFETY: the superclass implements the method with this exact signature.
            let _: () = unsafe { msg_send![super(self), touchesBegan: touches, withEvent: event] };
            self.ivars().active.set(self.ivars().active.get().saturating_add(touches.count()));
            self.read(touches, event, Phase::Began);
        }

        #[unsafe(method(touchesMoved:withEvent:))]
        fn touches_moved(&self, touches: &NSSet<UITouch>, event: &UIEvent) {
            // SAFETY: as in `touches_began`.
            let _: () = unsafe { msg_send![super(self), touchesMoved: touches, withEvent: event] };
            self.read(touches, event, Phase::Moved);
        }

        #[unsafe(method(touchesEnded:withEvent:))]
        fn touches_ended(&self, touches: &NSSet<UITouch>, event: &UIEvent) {
            // SAFETY: as in `touches_began`.
            let _: () = unsafe { msg_send![super(self), touchesEnded: touches, withEvent: event] };
            self.read(touches, event, Phase::Ended);
            self.lifted(touches.count());
        }

        #[unsafe(method(touchesCancelled:withEvent:))]
        fn touches_cancelled(&self, touches: &NSSet<UITouch>, event: &UIEvent) {
            // SAFETY: as in `touches_began`.
            let _: () = unsafe { msg_send![super(self), touchesCancelled: touches, withEvent: event] };
            self.read(touches, event, Phase::Cancelled);
            self.lifted(touches.count());
        }

        #[unsafe(method(reset))]
        fn reset(&self) {
            // SAFETY: as in `touches_began`.
            let _: () = unsafe { msg_send![super(self), reset] };
            self.ivars().active.set(0);
        }
    }

    // SAFETY: the delegate method below has the signature the protocol declares.
    unsafe impl UIGestureRecognizerDelegate for TouchReader {
        #[unsafe(method(gestureRecognizer:shouldRecognizeSimultaneouslyWithGestureRecognizer:))]
        fn simultaneous(&self, _a: &UIGestureRecognizer, _b: &UIGestureRecognizer) -> bool {
            true
        }
    }
);

impl TouchReader {
    fn new(mtm: MainThreadMarker, sink: Sink) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(RecognizerIvars { sink, active: Cell::new(0) });
        // SAFETY: `initWithTarget:action:` accepts a nil target and action (the recognizer then
        // sends no action messages, which this one never needs).
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithTarget: Option::<&NSObject>::None, action: Option::<Sel>::None] };
        this.setCancelsTouchesInView(false);
        this.setDelaysTouchesBegan(false);
        this.setDelaysTouchesEnded(false);
        // Fingers and the Pencil both, also while one of them is down.
        this.setRequiresExclusiveTouchType(false);
        this.setDelegate(Some(ProtocolObject::from_ref(&*this)));
        this
    }

    /// Once every touch has lifted, fail, so UIKit resets the recognizer for the next sequence.
    /// It never recognizes, so it never holds a touch back from winit.
    fn lifted(&self, n: usize) {
        let left = self.ivars().active.get().saturating_sub(n);
        self.ivars().active.set(left);
        if left == 0 {
            self.setState(UIGestureRecognizerState::Failed);
        }
    }

    fn read(&self, touches: &NSSet<UITouch>, event: &UIEvent, phase: Phase) {
        let sink = &self.ivars().sink;
        for touch in touches.iter() {
            let kind = TouchKind::from_raw(touch.r#type().0);
            let id = Retained::as_ptr(&touch) as u64;
            if kind != TouchKind::Pencil {
                let p = touch.locationInView(None);
                let contact = Contact { id, kind, phase, x: p.x as f32, y: p.y as f32, time: touch.timestamp(), sample: None, coalesced: false };
                emit(sink, PencilEvent::Contact(contact));
                continue;
            }
            // Every reading UIKit coalesced into this event, oldest first; the touch itself is
            // the last one. Older systems or a touch without any answer the touch alone.
            let coalesced = event.coalescedTouchesForTouch(&touch).map(|a| a.to_vec()).filter(|v| !v.is_empty());
            let readings = coalesced.unwrap_or_else(|| vec![touch.clone()]);
            let last = readings.len().saturating_sub(1);
            for (i, t) in readings.iter().enumerate() {
                let p = t.preciseLocationInView(None);
                let contact = phase != Phase::Ended && phase != Phase::Cancelled || i == last;
                let sample = crate::uikit::sample(&raw_touch(t), contact);
                let reading = Contact {
                    id,
                    kind,
                    // Readings before the last of an ending touch are still moves.
                    phase: if i == last { phase } else { Phase::Moved },
                    x: p.x as f32,
                    y: p.y as f32,
                    time: t.timestamp(),
                    sample: Some(sample),
                    coalesced: i != last,
                };
                emit(sink, PencilEvent::Contact(reading));
            }
        }
    }
}

/// The plain numbers of a Pencil touch.
fn raw_touch(t: &UITouch) -> RawPencil {
    let roll = if t.respondsToSelector(sel!(rollAngle)) { Some(t.rollAngle()) } else { None };
    RawPencil { force: t.force(), max_force: t.maximumPossibleForce(), altitude: Some(t.altitudeAngle()), azimuth: Some(t.azimuthAngleInView(None)), roll }
}

pub struct HoverIvars {
    sink: Sink,
}

define_class!(
    // SAFETY: a plain `NSObject` subclass that only receives the hover recognizer's action.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PhotoCraftPencilHoverTarget"]
    #[ivars = HoverIvars]
    struct HoverTarget;

    // SAFETY: `NSObjectProtocol` has no requirements beyond being an `NSObject`.
    unsafe impl NSObjectProtocol for HoverTarget {}

    impl HoverTarget {
        #[unsafe(method(hover:))]
        fn hover(&self, recognizer: &UIHoverGestureRecognizer) {
            let sink = &self.ivars().sink;
            let state = recognizer.state();
            if state == UIGestureRecognizerState::Ended || state == UIGestureRecognizerState::Cancelled || state == UIGestureRecognizerState::Failed {
                emit(sink, PencilEvent::HoverEnded);
                return;
            }
            let p = recognizer.locationInView(None);
            let z_offset = recognizer.respondsToSelector(sel!(zOffset)).then(|| recognizer.zOffset());
            // A trackpad pointer hovers at height 0; the Pencil above it.
            let pencil = z_offset.is_some_and(|z| z > 0.0);
            let sample = pencil.then(|| {
                let angles = recognizer.respondsToSelector(sel!(azimuthAngleInView:));
                let roll = recognizer.respondsToSelector(sel!(rollAngle)).then(|| recognizer.rollAngle());
                let raw = RawPencil {
                    force: 0.0,
                    max_force: 0.0,
                    altitude: angles.then(|| recognizer.altitudeAngle()),
                    azimuth: angles.then(|| recognizer.azimuthAngleInView(None)),
                    roll,
                };
                crate::uikit::sample(&raw, false)
            });
            emit(sink, PencilEvent::Hover { x: p.x as f32, y: p.y as f32, sample, z_offset: z_offset.map(|z| z as f32) });
        }
    }
);

impl HoverTarget {
    fn new(mtm: MainThreadMarker, sink: Sink) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(HoverIvars { sink });
        // SAFETY: `NSObject`'s `init`.
        unsafe { msg_send![super(this), init] }
    }
}

pub struct PencilIvars {
    sink: Sink,
}

define_class!(
    // SAFETY: a plain `NSObject` subclass acting as the `UIPencilInteraction` delegate.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PhotoCraftPencilInteractionDelegate"]
    #[ivars = PencilIvars]
    struct PencilDelegate;

    // SAFETY: `NSObjectProtocol` has no requirements beyond being an `NSObject`.
    unsafe impl NSObjectProtocol for PencilDelegate {}

    // SAFETY: the methods below have the signatures the protocol declares. UIKit calls the
    // `didReceiveTap:` form where it exists (iPadOS 17.5) and `pencilInteractionDidTap:` before.
    unsafe impl UIPencilInteractionDelegate for PencilDelegate {
        #[unsafe(method(pencilInteractionDidTap:))]
        fn did_tap(&self, _interaction: &UIPencilInteraction) {
            self.tap();
        }

        #[unsafe(method(pencilInteraction:didReceiveTap:))]
        fn did_receive_tap(&self, _interaction: &UIPencilInteraction, _tap: &UIPencilInteractionTap) {
            self.tap();
        }

        #[unsafe(method(pencilInteraction:didReceiveSqueeze:))]
        fn did_receive_squeeze(&self, _interaction: &UIPencilInteraction, squeeze: &UIPencilInteractionSqueeze) {
            let Some(mtm) = MainThreadMarker::new() else { return };
            let phase = match squeeze.phase() {
                UIPencilInteractionPhase::Began => Phase::Began,
                UIPencilInteractionPhase::Changed => Phase::Moved,
                UIPencilInteractionPhase::Ended => Phase::Ended,
                _ => Phase::Cancelled,
            };
            let action = if has_class_method(sel!(preferredSqueezeAction)) {
                PreferredAction::from_raw(UIPencilInteraction::preferredSqueezeAction(mtm).0)
            } else {
                PreferredAction::Ignore
            };
            emit(&self.ivars().sink, PencilEvent::Squeeze { phase, action });
        }
    }
);

impl PencilDelegate {
    fn new(mtm: MainThreadMarker, sink: Sink) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(PencilIvars { sink });
        // SAFETY: `NSObject`'s `init`.
        unsafe { msg_send![super(this), init] }
    }

    fn tap(&self) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let action = PreferredAction::from_raw(UIPencilInteraction::preferredTapAction(mtm).0);
        emit(&self.ivars().sink, PencilEvent::Tap(action));
    }
}

/// The Pencil readers attached to winit's view; dropping it removes them. Main-thread only.
pub struct Monitor {
    view: Retained<UIView>,
    reader: Retained<TouchReader>,
    hover: Retained<UIHoverGestureRecognizer>,
    _hover_target: Retained<HoverTarget>,
    pencil: Retained<UIPencilInteraction>,
    _pencil_delegate: Retained<PencilDelegate>,
}

impl Monitor {
    /// Attach to the app's window's root view (winit's view). `sink` gets every event, on the
    /// main thread, in UIKit's order. Fails off the main thread and before the window exists
    /// (call again on a later frame).
    pub fn attach(sink: impl Fn(PencilEvent) + 'static) -> Result<Self, Error> {
        let mtm = MainThreadMarker::new().ok_or(Error::NotMainThread)?;
        let view = root_view(mtm).ok_or_else(|| Error::Unsupported("the window has no root view yet".into()))?;
        let sink: Sink = Rc::new(sink);

        let reader = TouchReader::new(mtm, sink.clone());
        view.addGestureRecognizer(&reader);

        let hover_target = HoverTarget::new(mtm, sink.clone());
        // SAFETY: `hover:` is a method of `hover_target` taking the recognizer, as UIKit sends
        // it; the target is kept alive in `Monitor` for as long as the recognizer is attached.
        let hover = unsafe { UIHoverGestureRecognizer::initWithTarget_action(UIHoverGestureRecognizer::alloc(mtm), Some(&hover_target), Some(sel!(hover:))) };
        hover.setCancelsTouchesInView(false);
        view.addGestureRecognizer(&hover);

        let pencil_delegate = PencilDelegate::new(mtm, sink);
        let pencil = UIPencilInteraction::new(mtm);
        pencil.setDelegate(Some(ProtocolObject::from_ref(&*pencil_delegate)));
        view.addInteraction(ProtocolObject::from_ref(&*pencil));

        Ok(Self { view, reader, hover, _hover_target: hover_target, pencil, _pencil_delegate: pencil_delegate })
    }

    /// Whether the system's "only draw with Apple Pencil" setting is on (Settings › Apple
    /// Pencil); `None` before iPadOS 14 or off the main thread.
    pub fn prefers_pencil_only_drawing() -> Option<bool> {
        let mtm = MainThreadMarker::new()?;
        has_class_method(sel!(prefersPencilOnlyDrawing)).then(|| UIPencilInteraction::prefersPencilOnlyDrawing(mtm))
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.view.removeGestureRecognizer(&self.reader);
        self.view.removeGestureRecognizer(&self.hover);
        self.view.removeInteraction(ProtocolObject::from_ref(&*self.pencil));
    }
}

/// Whether `UIPencilInteraction` has the class method (property) `sel` on this system.
fn has_class_method(sel: Sel) -> bool {
    UIPencilInteraction::class().metaclass().responds_to(sel)
}

/// The root view controller's view of the app's first window: winit's view.
fn root_view(mtm: MainThreadMarker) -> Option<Retained<UIView>> {
    let app = UIApplication::sharedApplication(mtm);
    app.connectedScenes()
        .iter()
        .filter_map(|scene| scene.downcast::<UIWindowScene>().ok())
        .flat_map(|scene| scene.windows().to_vec())
        .find_map(|window| window.rootViewController().and_then(|vc| vc.view()))
}
