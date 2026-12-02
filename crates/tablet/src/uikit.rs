//! The pure mapping from Apple Pencil readings (`UITouch`, `UIHoverGestureRecognizer`) to
//! [`Sample`]s, shared by the iOS glue in [`crate::ios`] and tested on every platform.
//!
//! UIKit reports the Pencil's pose as spherical angles in the view's coordinate space:
//! - `altitudeAngle`: 0 with the Pencil lying flat on the glass, π/2 standing straight up;
//! - `azimuthAngle(in:)`: the direction of the Pencil's barrel in the plane of the screen,
//!   measured from the view's +x axis toward +y (clockwise on screen, as y points down);
//! - `rollAngle` (Apple Pencil Pro, iPadOS 17.5): the barrel's rotation about its own axis.
//!
//! [`Sample`] uses the W3C Pointer Events tilt model, which the AppKit, XInput2 and browser
//! backends also produce: `tilt_x`/`tilt_y` are the angles between the Pencil and the screen's
//! normal, projected on the x-z and y-z planes. The conversion is the one the Pointer Events
//! specification gives from altitude and azimuth (and WebKit applies to `UITouch` for Safari's
//! pen events), so a Pencil tilts a brush the same in the iPad app and in the browser app on an
//! iPad.

use crate::Sample;

/// What the glue reads from one `UITouch` (or hover pose), as plain numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RawPencil {
    /// `UITouch.force`; 0 while hovering.
    pub force: f64,
    /// `UITouch.maximumPossibleForce` (about 4.17 for an Apple Pencil); 0 when unknown.
    pub max_force: f64,
    /// `altitudeAngle` in radians; `None` where the OS doesn't report it (hover before 16.4).
    pub altitude: Option<f64>,
    /// `azimuthAngle(in:)` in radians; `None` where the OS doesn't report it.
    pub azimuth: Option<f64>,
    /// `rollAngle` in radians (Apple Pencil Pro on iPadOS 17.5+); `None` elsewhere.
    pub roll: Option<f64>,
}

/// Pressure 0..1 from `force / maximumPossibleForce`. A contact whose maximum is unknown
/// reads as full pressure (as a mouse does); a non-finite force as none.
pub fn pressure(force: f64, max_force: f64) -> f32 {
    if !force.is_finite() {
        return 0.0;
    }
    if !(max_force.is_finite() && max_force > 0.0) {
        return if force > 0.0 { 1.0 } else { 0.0 };
    }
    (force / max_force).clamp(0.0, 1.0) as f32
}

/// W3C tilt in degrees (`tilt_x`, `tilt_y`, each -90..90) from altitude and azimuth in radians.
/// Upright (altitude π/2) is no tilt; flat (altitude 0) is ±90 toward the azimuth. Unknown or
/// non-finite angles are no tilt.
pub fn tilt(altitude: Option<f64>, azimuth: Option<f64>) -> (f32, f32) {
    let (Some(alt), Some(az)) = (altitude, azimuth) else { return (0.0, 0.0) };
    if !(alt.is_finite() && az.is_finite()) {
        return (0.0, 0.0);
    }
    let alt = alt.clamp(0.0, std::f64::consts::FRAC_PI_2);
    // tan(tilt) = cos(az) / tan(alt), written with atan2 so a flat Pencil (tan(alt) = 0) gives
    // exactly ±90° instead of a division by zero.
    let (sin_alt, cos_alt) = alt.sin_cos();
    let (sin_az, cos_az) = az.sin_cos();
    let tx = (cos_az * cos_alt).atan2(sin_alt).to_degrees();
    let ty = (sin_az * cos_alt).atan2(sin_alt).to_degrees();
    (tx as f32, ty as f32)
}

/// Barrel rotation in degrees 0..360 from `rollAngle` (radians); 0 without one.
pub fn rotation(roll: Option<f64>) -> f32 {
    match roll {
        Some(r) if r.is_finite() => r.to_degrees().rem_euclid(360.0) as f32,
        _ => 0.0,
    }
}

/// The sample of a Pencil reading. `contact` false (hovering) reads pressure 0. The Pencil has
/// no eraser end; the eraser comes from its double-tap or squeeze (see `crate::ios`).
pub fn sample(raw: &RawPencil, contact: bool) -> Sample {
    let (tilt_x, tilt_y) = tilt(raw.altitude, raw.azimuth);
    let pressure = if contact { pressure(raw.force, raw.max_force) } else { 0.0 };
    Sample { pressure, tilt_x, tilt_y, rotation: rotation(raw.roll), eraser: false }.sanitized()
}

/// The user's preferred action for a Pencil double-tap or squeeze (Settings › Apple Pencil),
/// `UIPencilPreferredAction` as a plain enum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreferredAction {
    /// "Off": do nothing.
    Ignore,
    /// Switch between the current tool and the eraser.
    SwitchEraser,
    /// Switch between the current tool and the last one used.
    SwitchPrevious,
    /// Show the colour palette.
    ShowColorPalette,
    /// Show the ink attributes (brush size and opacity).
    ShowInkAttributes,
    /// Show a contextual palette (Apple Pencil Pro squeeze).
    ShowContextualPalette,
    /// The system runs a shortcut; the app does nothing.
    RunSystemShortcut,
}

impl PreferredAction {
    /// The action for a raw `UIPencilPreferredAction` value; unknown (newer) values are ignored.
    pub fn from_raw(raw: isize) -> Self {
        match raw {
            1 => Self::SwitchEraser,
            2 => Self::SwitchPrevious,
            3 => Self::ShowColorPalette,
            4 => Self::ShowInkAttributes,
            5 => Self::ShowContextualPalette,
            6 => Self::RunSystemShortcut,
            _ => Self::Ignore,
        }
    }
}

/// What kind of contact a touch is (`UITouch.TouchType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchKind {
    /// A finger on the screen.
    Finger,
    /// An Apple Pencil (or another stylus UIKit reports as one).
    Pencil,
    /// A trackpad or mouse click.
    Pointer,
}

impl TouchKind {
    /// The kind for a raw `UITouch.TouchType` value: 0 direct, 1 indirect, 2 pencil, 3 pointer.
    pub fn from_raw(raw: isize) -> Self {
        match raw {
            2 => Self::Pencil,
            1 | 3 => Self::Pointer,
            _ => Self::Finger,
        }
    }
}

/// A touch's phase, as the glue reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Began,
    Moved,
    Ended,
    Cancelled,
}

/// One reading of one touch. Positions are in the window's coordinate space in points, the
/// space winit reports touches in (before its scale factor).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    /// The `UITouch`'s address: winit's `Touch::id` for the same touch.
    pub id: u64,
    pub kind: TouchKind,
    pub phase: Phase,
    pub x: f32,
    pub y: f32,
    /// `UITouch.timestamp`: seconds since boot.
    pub time: f64,
    /// The Pencil's reading; `None` for fingers and pointers.
    pub sample: Option<Sample>,
    /// An intermediate reading UIKit coalesced into a later event (`coalescedTouches(for:)`);
    /// the last reading of a batch is not.
    pub coalesced: bool,
}

/// Everything the iOS glue reports, in the order UIKit delivered it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PencilEvent {
    /// A touch began, moved, ended or was cancelled (one event per coalesced Pencil reading).
    Contact(Contact),
    /// The Pencil (or a trackpad pointer) hovers over the view, in window points.
    Hover {
        x: f32,
        y: f32,
        /// The Pencil's pose, pressure 0; `None` for a trackpad pointer.
        sample: Option<Sample>,
        /// Height above the glass, 0..1 (iPadOS 16.1+); `None` where not reported.
        z_offset: Option<f32>,
    },
    /// The hover ended (the Pencil left the hover range or touched down).
    HoverEnded,
    /// A double-tap on the Pencil's barrel, with the user's preferred action.
    Tap(PreferredAction),
    /// A squeeze (Apple Pencil Pro), with the user's preferred action.
    Squeeze { phase: Phase, action: PreferredAction },
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn upright_pencil_has_no_tilt_whatever_its_azimuth() {
        for az in [0.0, 1.0, PI, -2.0] {
            let (x, y) = tilt(Some(FRAC_PI_2), Some(az));
            assert!(close(x, 0.0) && close(y, 0.0), "{az}: {x} {y}");
        }
    }

    #[test]
    fn tilt_follows_the_azimuth() {
        // Leaning 45° toward +x (azimuth 0) tilts x only, toward +y (π/2) tilts y only.
        let (x, y) = tilt(Some(FRAC_PI_4), Some(0.0));
        assert!(close(x, 45.0) && close(y, 0.0), "{x} {y}");
        let (x, y) = tilt(Some(FRAC_PI_4), Some(FRAC_PI_2));
        assert!(close(x, 0.0) && close(y, 45.0), "{x} {y}");
        let (x, y) = tilt(Some(FRAC_PI_4), Some(PI));
        assert!(close(x, -45.0) && close(y, 0.0), "{x} {y}");
        // A flat Pencil is a full 90° tilt, with no division by zero.
        let (x, _) = tilt(Some(0.0), Some(0.0));
        assert!(close(x, 90.0), "{x}");
    }

    #[test]
    fn missing_or_hostile_angles_are_no_tilt() {
        assert_eq!(tilt(None, Some(1.0)), (0.0, 0.0));
        assert_eq!(tilt(Some(1.0), None), (0.0, 0.0));
        assert_eq!(tilt(Some(f64::NAN), Some(1.0)), (0.0, 0.0));
        assert_eq!(tilt(Some(1.0), Some(f64::INFINITY)), (0.0, 0.0));
        // Out-of-range altitudes are clamped, never past 90°.
        let (x, y) = tilt(Some(-3.0), Some(0.5));
        assert!(x.abs() <= 90.0 && y.abs() <= 90.0);
    }

    #[test]
    fn pressure_is_force_over_maximum() {
        assert!(close(pressure(2.0, 4.0), 0.5));
        assert!(close(pressure(9.0, 4.0), 1.0));
        assert!(close(pressure(-1.0, 4.0), 0.0));
        // Unknown maximum: a contact with force is full pressure.
        assert!(close(pressure(0.3, 0.0), 1.0));
        assert!(close(pressure(f64::NAN, 4.0), 0.0));
    }

    #[test]
    fn hover_reads_no_pressure_and_roll_wraps() {
        let raw = RawPencil { force: 2.0, max_force: 4.0, altitude: Some(FRAC_PI_2), azimuth: Some(0.0), roll: Some(-FRAC_PI_2) };
        assert!(close(sample(&raw, false).pressure, 0.0));
        let s = sample(&raw, true);
        assert!(close(s.pressure, 0.5));
        assert!(close(s.rotation, 270.0), "{}", s.rotation);
        assert!(!s.eraser);
        assert_eq!(rotation(Some(f64::NAN)), 0.0);
    }

    #[test]
    fn preferred_actions_map_and_unknown_is_ignore() {
        assert_eq!(PreferredAction::from_raw(1), PreferredAction::SwitchEraser);
        assert_eq!(PreferredAction::from_raw(5), PreferredAction::ShowContextualPalette);
        assert_eq!(PreferredAction::from_raw(99), PreferredAction::Ignore);
        assert_eq!(PreferredAction::from_raw(-1), PreferredAction::Ignore);
    }
}
