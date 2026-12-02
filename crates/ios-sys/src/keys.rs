//! Hardware keyboard presses as plain data, and the names of the keys UIKit reports by HID usage
//! (`UIKey.keyCode`, USB HID keyboard page 0x07). The names are egui's key names, so the shell
//! can turn them into `egui::Key`s; this crate stays free of egui.

/// Modifier keys held during a press (`UIKeyModifierFlags`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    /// ⌘ (the command key).
    pub command: bool,
    pub caps_lock: bool,
}

impl Mods {
    /// `UIKeyModifierFlags` bits: alpha shift 1<<16, shift 1<<17, control 1<<18, alternate 1<<19,
    /// command 1<<20 (the `NSEvent` values).
    pub fn from_flags(flags: isize) -> Self {
        let bit = |n: u32| flags & (1 << n) != 0;
        Self { caps_lock: bit(16), shift: bit(17), control: bit(18), alt: bit(19), command: bit(20) }
    }

    /// A shortcut modifier is held: the press is a command, never text.
    pub fn shortcut(&self) -> bool {
        self.control || self.alt || self.command
    }
}

/// One key going down or up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyPress {
    /// The HID usage (`UIKeyboardHIDUsage`).
    pub usage: i64,
    /// What the key types without modifiers (`charactersIgnoringModifiers`), for the logical key
    /// on layouts other than US.
    pub unmodified: String,
    /// What the key types with the modifiers held (`characters`).
    pub text: String,
    pub mods: Mods,
    pub down: bool,
}

/// The egui name of the key at HID `usage` (`egui::Key::from_name` reads it), or `None` for a
/// modifier or a key egui has no name for.
pub fn name(usage: i64) -> Option<&'static str> {
    const LETTERS: [&str; 26] =
        ["A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S", "T", "U", "V", "W", "X", "Y", "Z"];
    const DIGITS: [&str; 10] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"];
    const F: [&str; 12] = ["F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12"];
    const F13: [&str; 8] = ["F13", "F14", "F15", "F16", "F17", "F18", "F19", "F20"];
    let at = |table: &'static [&'static str], first: i64| usize::try_from(usage - first).ok().and_then(|i| table.get(i).copied());
    Some(match usage {
        0x04..=0x1D => return at(&LETTERS, 0x04),
        0x1E..=0x27 => return at(&DIGITS, 0x1E),
        0x28 | 0x58 => "Enter",
        0x29 => "Escape",
        0x2A => "Backspace",
        0x2B => "Tab",
        0x2C => "Space",
        0x2D | 0x56 => "Minus",
        0x2E => "Equals",
        0x2F => "OpenBracket",
        0x30 => "CloseBracket",
        0x31 => "Backslash",
        0x33 => "Semicolon",
        0x34 => "Quote",
        0x35 => "Backtick",
        0x36 => "Comma",
        0x37 | 0x63 => "Period",
        0x38 | 0x54 => "Slash",
        0x3A..=0x45 => return at(&F, 0x3A),
        0x49 => "Insert",
        0x4A => "Home",
        0x4B => "PageUp",
        0x4C => "Delete",
        0x4D => "End",
        0x4E => "PageDown",
        0x4F => "ArrowRight",
        0x50 => "ArrowLeft",
        0x51 => "ArrowDown",
        0x52 => "ArrowUp",
        0x57 => "Plus",
        0x59..=0x61 => return at(&DIGITS, 0x59),
        0x62 => "0",
        0x68..=0x6F => return at(&F13, 0x68),
        _ => return None,
    })
}

/// Keys that never arrive as typed text (`insertText:`/`deleteBackward`), so they are reported
/// as presses even while a text field has the keyboard.
pub fn is_special(usage: i64) -> bool {
    matches!(usage, 0x29 | 0x3A..=0x45 | 0x49..=0x52 | 0x68..=0x6F)
}

/// Whether HID `usage` is a modifier key (left/right control, shift, option, command).
pub fn is_modifier(usage: i64) -> bool {
    (0xE0..=0xE7).contains(&usage) || usage == 0x39
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_digits_and_named_keys() {
        assert_eq!(name(0x04), Some("A"));
        assert_eq!(name(0x1D), Some("Z"));
        assert_eq!(name(0x1E), Some("1"));
        assert_eq!(name(0x27), Some("0"));
        assert_eq!(name(0x62), Some("0"), "keypad 0");
        assert_eq!(name(0x50), Some("ArrowLeft"));
        assert_eq!(name(0x45), Some("F12"));
        assert_eq!(name(0x6F), Some("F20"));
        assert_eq!(name(0xE3), None, "a modifier has no key name");
        assert_eq!(name(-1), None);
        assert_eq!(name(i64::MAX), None);
    }

    #[test]
    fn modifier_flags() {
        let m = Mods::from_flags(1 << 20 | 1 << 17);
        assert!(m.command && m.shift && !m.control && !m.alt);
        assert!(m.shortcut());
        assert!(!Mods::from_flags(1 << 17).shortcut(), "shift alone types text");
    }

    #[test]
    fn special_keys_are_not_text() {
        assert!(is_special(0x29) && is_special(0x50) && is_special(0x3A));
        assert!(!is_special(0x04) && !is_special(0x2A) && !is_special(0x28), "letters, backspace and return arrive as text");
        assert!(is_modifier(0xE3) && !is_modifier(0x04));
    }
}
