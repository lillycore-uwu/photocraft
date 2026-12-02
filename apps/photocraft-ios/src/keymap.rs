//! Hardware keyboard presses (`photocraft_ios_sys::keyboard`) as egui key events. ⌘ is egui's
//! `command` (and `mac_cmd`), as on macOS, so every shortcut works as it does there.

use egui::{Event, Key, Modifiers};
use photocraft_ios_sys::keys::{self, KeyPress, Mods};

/// egui's modifiers for UIKit's.
pub fn modifiers(m: Mods) -> Modifiers {
    Modifiers { alt: m.alt, ctrl: m.control, shift: m.shift, mac_cmd: m.command, command: m.command }
}

/// The logical key: what the key types on the user's layout (`charactersIgnoringModifiers`) when
/// that is a key egui names, else the key at that position on a US layout.
fn logical(press: &KeyPress) -> Option<Key> {
    let mut chars = press.unmodified.chars();
    let typed = match (chars.next(), chars.next()) {
        (Some(c), None) if !c.is_control() => Key::from_name(&c.to_uppercase().to_string()),
        _ => None,
    };
    typed.or_else(|| keys::name(press.usage).and_then(Key::from_name))
}

/// The egui event for `press`, if it is a key egui knows. A paste shortcut while text is being
/// typed becomes a `Paste` of `paste_text()` instead (egui-winit, which reads the clipboard on
/// other platforms, has no clipboard on iOS); copy and cut become egui's `Copy` and `Cut`.
pub fn event(press: &KeyPress, typing: bool, paste_text: &mut dyn FnMut() -> Option<String>) -> Option<Event> {
    let key = logical(press)?;
    let modifiers = modifiers(press.mods);
    if typing && press.down && modifiers.command_only() {
        match key {
            Key::C => return Some(Event::Copy),
            Key::X => return Some(Event::Cut),
            Key::V => return paste_text().filter(|t| !t.is_empty()).map(|t| Event::Paste(t.replace("\r\n", "\n"))),
            _ => {}
        }
    }
    let physical_key = keys::name(press.usage).and_then(Key::from_name);
    Some(Event::Key { key, physical_key, pressed: press.down, repeat: false, modifiers })
}

/// The events for a frame's `presses`, oldest first: a `ModifiersChanged` whenever the held
/// modifiers change (egui reads modifiers from that event), then each key's event. `held` carries
/// the modifiers from frame to frame.
pub fn events(presses: &[KeyPress], typing: bool, held: &mut Modifiers, paste_text: &mut dyn FnMut() -> Option<String>) -> Vec<Event> {
    let mut out = Vec::new();
    for press in presses {
        let now = modifiers(press.mods);
        if now != *held {
            *held = now;
            out.push(Event::ModifiersChanged(now));
        }
        out.extend(event(press, typing, paste_text));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(usage: i64, unmodified: &str, mods: Mods) -> KeyPress {
        KeyPress { usage, unmodified: unmodified.into(), text: unmodified.into(), mods, down: true }
    }

    const CMD: Mods = Mods { shift: false, control: false, alt: false, command: true, caps_lock: false };

    #[test]
    fn every_hid_name_is_an_egui_key() {
        for usage in 0..0x100 {
            if let Some(name) = keys::name(usage) {
                assert!(Key::from_name(name).is_some(), "{usage:#x} {name}");
            }
        }
    }

    #[test]
    fn command_z_is_an_undo_shortcut() {
        let e = event(&press(0x1D, "z", CMD), false, &mut || None);
        let Some(Event::Key { key, modifiers, pressed, .. }) = e else { panic!("{e:?}") };
        assert_eq!(key, Key::Z);
        assert!(pressed && modifiers.command && modifiers.mac_cmd && !modifiers.ctrl);
    }

    #[test]
    fn the_layout_decides_the_logical_key() {
        // AZERTY: the key at US "Q" types "a".
        let Some(Event::Key { key, physical_key, .. }) = event(&press(0x14, "a", Mods::default()), false, &mut || None) else { panic!() };
        assert_eq!((key, physical_key), (Key::A, Some(Key::Q)));
        // Arrows type nothing printable: the HID name decides.
        let Some(Event::Key { key, .. }) = event(&press(0x50, "\u{f702}", Mods::default()), false, &mut || None) else { panic!() };
        assert_eq!(key, Key::ArrowLeft);
    }

    #[test]
    fn clipboard_shortcuts_while_typing() {
        assert_eq!(event(&press(0x06, "c", CMD), true, &mut || None), Some(Event::Copy));
        assert_eq!(event(&press(0x1B, "x", CMD), true, &mut || None), Some(Event::Cut));
        assert_eq!(event(&press(0x19, "v", CMD), true, &mut || Some("a\r\nb".into())), Some(Event::Paste("a\nb".into())));
        assert_eq!(event(&press(0x19, "v", CMD), true, &mut || None), None);
        // Not typing: ⌘V stays the Paste command's shortcut.
        assert!(matches!(event(&press(0x19, "v", CMD), false, &mut || None), Some(Event::Key { key: Key::V, .. })));
    }

    #[test]
    fn modifier_changes_are_reported_once() {
        let mut held = Modifiers::default();
        let cmd_down = KeyPress { usage: 0xE3, unmodified: String::new(), text: String::new(), mods: CMD, down: true };
        let z = press(0x1D, "z", CMD);
        let cmd_up = KeyPress { usage: 0xE3, unmodified: String::new(), text: String::new(), mods: Mods::default(), down: false };
        let e = events(&[cmd_down, z, cmd_up], false, &mut held, &mut || None);
        assert!(matches!(e[0], Event::ModifiersChanged(m) if m.command));
        assert!(matches!(e[1], Event::Key { key: Key::Z, .. }));
        assert!(matches!(e[2], Event::ModifiersChanged(m) if !m.command));
        assert_eq!(e.len(), 3);
        assert_eq!(held, Modifiers::default());
    }

    #[test]
    fn modifier_keys_alone_make_no_key_event() {
        assert_eq!(event(&press(0xE3, "", CMD), false, &mut || None), None);
    }
}
