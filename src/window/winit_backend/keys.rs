//! winit's key events as this layer's. A letter or digit key the layout
//! gives no character for (as Windows does for some Ctrl+Alt chords) is
//! named by where it sits: the letter or digit printed there on a US layout.
//! Dead keys and keys with no name here (media keys, lone modifiers) are no
//! key.

use winit::event::{self, ElementState};
use winit::keyboard::{self, KeyCode as Physical, NamedKey};

use super::super::{KeyEvent, KeyName};

// ========================================================================
// Functions
// ========================================================================

/// What `event` says, `synthetic` when the system made it up.
pub(super) fn key_event(event: &event::KeyEvent, synthetic: bool) -> KeyEvent {
    KeyEvent {
        key: key_of(&event.logical_key, event.physical_key),
        place: place_of(event.physical_key),
        pressed: event.state == ElementState::Pressed,
        repeat: event.repeat,
        synthetic,
    }
}

/// The key `logical` names, or, when the layout names none, the letter or
/// digit key at `physical`.
fn key_of(logical: &keyboard::Key, physical: keyboard::PhysicalKey) -> Option<KeyName> {
    match logical {
        keyboard::Key::Character(text) => {
            let mut chars = text.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => Some(KeyName::Char(c)),
                (Some(_), Some(_)) | (None, _) => None,
            }
        }
        keyboard::Key::Dead(_) => None,
        keyboard::Key::Named(named) => name_of(*named),
        keyboard::Key::Unidentified(_) => char_at(physical).map(KeyName::Char),
    }
}

/// The key a US layout has at `physical`, as it types without Shift; `None`
/// for a place with no name here.
fn place_of(physical: keyboard::PhysicalKey) -> Option<KeyName> {
    if let Some(c) = char_at(physical).or_else(|| symbol_at(physical)) {
        return Some(KeyName::Char(c));
    }
    let keyboard::PhysicalKey::Code(code) = physical else {
        return None;
    };
    Some(match code {
        Physical::ArrowDown => KeyName::Down,
        Physical::ArrowLeft => KeyName::Left,
        Physical::ArrowRight => KeyName::Right,
        Physical::ArrowUp => KeyName::Up,
        Physical::Backspace => KeyName::Backspace,
        Physical::Delete => KeyName::Delete,
        Physical::End => KeyName::End,
        Physical::Enter | Physical::NumpadEnter => KeyName::Enter,
        Physical::Escape => KeyName::Escape,
        Physical::Home => KeyName::Home,
        Physical::Insert => KeyName::Insert,
        Physical::PageDown => KeyName::PageDown,
        Physical::PageUp => KeyName::PageUp,
        Physical::Tab => KeyName::Tab,
        function => KeyName::F(function_number(function)?),
    })
}

/// The number of the function key `code`, F1 to F24; `None` for any other
/// key.
fn function_number(code: Physical) -> Option<u8> {
    const KEYS: [Physical; 24] = [
        Physical::F1,
        Physical::F2,
        Physical::F3,
        Physical::F4,
        Physical::F5,
        Physical::F6,
        Physical::F7,
        Physical::F8,
        Physical::F9,
        Physical::F10,
        Physical::F11,
        Physical::F12,
        Physical::F13,
        Physical::F14,
        Physical::F15,
        Physical::F16,
        Physical::F17,
        Physical::F18,
        Physical::F19,
        Physical::F20,
        Physical::F21,
        Physical::F22,
        Physical::F23,
        Physical::F24,
    ];
    let index = KEYS.iter().position(|key| *key == code)?;
    u8::try_from(index + 1).ok()
}

/// The symbol or space a US layout types without Shift on the key at
/// `physical`; `None` for any other key.
fn symbol_at(physical: keyboard::PhysicalKey) -> Option<char> {
    let keyboard::PhysicalKey::Code(code) = physical else {
        return None;
    };
    let c = match code {
        Physical::Backquote => '`',
        Physical::Backslash => '\\',
        Physical::BracketLeft => '[',
        Physical::BracketRight => ']',
        Physical::Comma => ',',
        Physical::Equal => '=',
        Physical::Minus => '-',
        Physical::Period => '.',
        Physical::Quote => '\'',
        Physical::Semicolon => ';',
        Physical::Slash => '/',
        Physical::Space => ' ',
        _ => return None,
    };
    Some(c)
}

/// The letter or digit printed on the key at `physical` on a US layout, in
/// lowercase; `None` for any other key.
fn char_at(physical: keyboard::PhysicalKey) -> Option<char> {
    let keyboard::PhysicalKey::Code(code) = physical else {
        return None;
    };
    let c = match code {
        Physical::Digit0 => '0',
        Physical::Digit1 => '1',
        Physical::Digit2 => '2',
        Physical::Digit3 => '3',
        Physical::Digit4 => '4',
        Physical::Digit5 => '5',
        Physical::Digit6 => '6',
        Physical::Digit7 => '7',
        Physical::Digit8 => '8',
        Physical::Digit9 => '9',
        Physical::KeyA => 'a',
        Physical::KeyB => 'b',
        Physical::KeyC => 'c',
        Physical::KeyD => 'd',
        Physical::KeyE => 'e',
        Physical::KeyF => 'f',
        Physical::KeyG => 'g',
        Physical::KeyH => 'h',
        Physical::KeyI => 'i',
        Physical::KeyJ => 'j',
        Physical::KeyK => 'k',
        Physical::KeyL => 'l',
        Physical::KeyM => 'm',
        Physical::KeyN => 'n',
        Physical::KeyO => 'o',
        Physical::KeyP => 'p',
        Physical::KeyQ => 'q',
        Physical::KeyR => 'r',
        Physical::KeyS => 's',
        Physical::KeyT => 't',
        Physical::KeyU => 'u',
        Physical::KeyV => 'v',
        Physical::KeyW => 'w',
        Physical::KeyX => 'x',
        Physical::KeyY => 'y',
        Physical::KeyZ => 'z',
        _ => return None,
    };
    Some(c)
}

/// The name of the named key `named`, if it has one here.
fn name_of(named: NamedKey) -> Option<KeyName> {
    let code = match named {
        NamedKey::ArrowDown => KeyName::Down,
        NamedKey::ArrowLeft => KeyName::Left,
        NamedKey::ArrowRight => KeyName::Right,
        NamedKey::ArrowUp => KeyName::Up,
        NamedKey::Backspace => KeyName::Backspace,
        NamedKey::Delete => KeyName::Delete,
        NamedKey::End => KeyName::End,
        NamedKey::Enter => KeyName::Enter,
        NamedKey::Escape => KeyName::Escape,
        NamedKey::F1 => KeyName::F(1),
        NamedKey::F2 => KeyName::F(2),
        NamedKey::F3 => KeyName::F(3),
        NamedKey::F4 => KeyName::F(4),
        NamedKey::F5 => KeyName::F(5),
        NamedKey::F6 => KeyName::F(6),
        NamedKey::F7 => KeyName::F(7),
        NamedKey::F8 => KeyName::F(8),
        NamedKey::F9 => KeyName::F(9),
        NamedKey::F10 => KeyName::F(10),
        NamedKey::F11 => KeyName::F(11),
        NamedKey::F12 => KeyName::F(12),
        NamedKey::F13 => KeyName::F(13),
        NamedKey::F14 => KeyName::F(14),
        NamedKey::F15 => KeyName::F(15),
        NamedKey::F16 => KeyName::F(16),
        NamedKey::F17 => KeyName::F(17),
        NamedKey::F18 => KeyName::F(18),
        NamedKey::F19 => KeyName::F(19),
        NamedKey::F20 => KeyName::F(20),
        NamedKey::F21 => KeyName::F(21),
        NamedKey::F22 => KeyName::F(22),
        NamedKey::F23 => KeyName::F(23),
        NamedKey::F24 => KeyName::F(24),
        NamedKey::Home => KeyName::Home,
        NamedKey::Insert => KeyName::Insert,
        NamedKey::PageDown => KeyName::PageDown,
        NamedKey::PageUp => KeyName::PageUp,
        NamedKey::Space => KeyName::Char(' '),
        NamedKey::Tab => KeyName::Tab,
        // `NamedKey` is non-exhaustive and mostly media, browser, and lone
        // modifier keys, none of which has a name here.
        _ => return None,
    };
    Some(code)
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use winit::keyboard::{NativeKey, NativeKeyCode, SmolStr};

    use super::*;

    /// No key at all: what a physical key is when only the logical one
    /// matters.
    const NOWHERE: keyboard::PhysicalKey =
        keyboard::PhysicalKey::Unidentified(NativeKeyCode::Unidentified);

    fn character(text: &str) -> keyboard::Key {
        keyboard::Key::Character(SmolStr::new(text))
    }

    fn at(code: Physical) -> keyboard::PhysicalKey {
        keyboard::PhysicalKey::Code(code)
    }

    #[test]
    fn test_characters_and_named_keys_are_named_and_space_is_a_character() {
        assert_eq!(key_of(&character("?"), NOWHERE), Some(KeyName::Char('?')));
        for (named, name) in [
            (NamedKey::Tab, KeyName::Tab),
            (NamedKey::Space, KeyName::Char(' ')),
            (NamedKey::F13, KeyName::F(13)),
            (NamedKey::Escape, KeyName::Escape),
        ] {
            assert_eq!(key_of(&keyboard::Key::Named(named), NOWHERE), Some(name));
        }
    }

    #[test]
    fn test_keys_with_no_name_are_no_key() {
        let unnamed = [
            keyboard::Key::Dead(Some('`')),
            keyboard::Key::Unidentified(NativeKey::Unidentified),
            keyboard::Key::Named(NamedKey::Shift),
            keyboard::Key::Named(NamedKey::AudioVolumeUp),
            character("ab"),
            character(""),
        ];
        for logical in unnamed {
            assert_eq!(key_of(&logical, NOWHERE), None, "{logical:?}");
        }
    }

    #[test]
    fn test_a_place_is_what_a_us_layout_types_there() {
        assert_eq!(place_of(at(Physical::Slash)), Some(KeyName::Char('/')));
        assert_eq!(place_of(at(Physical::KeyA)), Some(KeyName::Char('a')));
        assert_eq!(place_of(at(Physical::F12)), Some(KeyName::F(12)));
        assert_eq!(place_of(at(Physical::NumpadEnter)), Some(KeyName::Enter));
        assert_eq!(place_of(at(Physical::Numpad5)), None);
        assert_eq!(place_of(NOWHERE), None);
    }

    #[test]
    fn test_a_letter_or_digit_the_layout_gives_no_character_is_named_by_its_place() {
        let unnamed = keyboard::Key::Unidentified(NativeKey::Unidentified);
        let at_z = at(Physical::KeyZ);
        assert_eq!(key_of(&unnamed, at_z), Some(KeyName::Char('z')));
        let at_seven = at(Physical::Digit7);
        assert_eq!(key_of(&unnamed, at_seven), Some(KeyName::Char('7')));
        assert_eq!(key_of(&unnamed, at(Physical::ShiftLeft)), None);
        assert_eq!(key_of(&unnamed, at(Physical::Slash)), None);
    }
}
