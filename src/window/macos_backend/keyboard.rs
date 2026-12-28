//! macOS' keys as this layer's.

use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType};

use super::super::{BarKey, KeyEvent, KeyName, Modifiers, OptionAsAlt, WindowEvent};
use super::event_loop::Client;
use super::window::{Handle, Surface};

// ========================================================================
// Constants
// ========================================================================

/// The keys typing characters, by where they sit, each with what a US
/// layout types there without Shift: the number of the first key of a run
/// and the run's characters.
const CHARACTER_RUNS: [(u16, &str); 11] = [
    (0x00, "asdfhgzxcv"),
    (0x0b, "bqweryt123465=97-80]ou[ip"),
    (0x25, "lj'k;\\,/nm."),
    (0x31, " `"),
    (0x41, "."),
    (0x43, "*"),
    (0x45, "+"),
    (0x4b, "/"),
    (0x4e, "-"),
    (0x51, "=01234567"),
    (0x5b, "89"),
];

/// The function keys F1 to F20, by where they sit.
const FUNCTION_KEYS: [u16; 20] = [
    0x7a, 0x78, 0x63, 0x76, 0x60, 0x61, 0x62, 0x64, 0x65, 0x6d, 0x67, 0x6f, 0x69, 0x6b, 0x71, 0x6a,
    0x40, 0x4f, 0x50, 0x5a,
];

/// What says which Option key is held, in the modifiers of an event.
const LEFT_OPTION: usize = 0x20;
const RIGHT_OPTION: usize = 0x40;

/// The characters AppKit names keys by that type none.
const FUNCTION_CHARACTERS: std::ops::RangeInclusive<char> = '\u{f700}'..='\u{f8ff}';

// ========================================================================
// Client Implementations
// ========================================================================

impl Client {
    /// Follows the key of `event`, pressed or released on `surface`.
    pub(super) fn follow_key(&self, surface: &Surface, event: &NSEvent, pressed: bool) {
        let place = event.keyCode();
        let option_as_alt = surface.status().option_as_alt;
        let key = name_of(place).or_else(|| typed_by(event, option_as_alt).map(KeyName::Char));
        self.add(
            surface.handle,
            WindowEvent::Key(KeyEvent {
                key,
                place: name_of(place).or_else(|| character_at(place).map(KeyName::Char)),
                pressed,
                repeat: pressed && event.isARepeat(),
                synthetic: false,
            }),
        );
    }

    /// Tells `window` which modifiers are held as `event` happens, where that
    /// changed.
    pub(super) fn follow_modifiers(&self, window: Handle, event: &NSEvent) {
        self.set_modifiers(window, modifiers_of(event.modifierFlags()));
    }

    /// Tells `window` that the modifiers `held` are, where that changed.
    pub(super) fn set_modifiers(&self, window: Handle, held: Modifiers) {
        if self.modifiers.replace(held) != held {
            self.add(window, WindowEvent::ModifiersChanged(held));
        }
    }
}

// ========================================================================
// Surface Implementations
// ========================================================================

impl Surface {
    /// Whether the key of `event` may type text here, so an input method is
    /// to have it.
    pub(super) fn takes_text_of(&self, event: &NSEvent) -> bool {
        let status = self.status();
        status.ime_allowed && !acts_as_alt(event.modifierFlags(), status.option_as_alt)
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The key of `event` as a menu would show it.
pub(super) fn shown_key(event: &NSEvent) -> Option<BarKey> {
    let typed = || typed_by(event, OptionAsAlt::Both).map(KeyName::Char);
    Some(BarKey {
        modifiers: modifiers_of(event.modifierFlags()),
        name: name_of(event.keyCode()).or_else(typed)?,
    })
}

/// Whether `event` is of a key pressed.
pub(super) fn is_press(event: &NSEvent) -> bool {
    event.r#type() == NSEventType::KeyDown
}

/// The character the key of `event` types: with Ctrl or Cmd what it does
/// without them, and with an Option key that is Alt what it does without
/// that. An accent that waits for its letter is what the key types without
/// Option, if anything.
fn typed_by(event: &NSEvent, option_as_alt: OptionAsAlt) -> Option<char> {
    let flags = event.modifierFlags();
    let is_chord = flags.intersects(NSEventModifierFlags::Control | NSEventModifierFlags::Command)
        || acts_as_alt(flags, option_as_alt);
    let plain = || event.charactersIgnoringModifiers();
    let typed = match is_chord {
        true => plain(),
        false => event
            .characters()
            .filter(|typed| !typed.is_empty())
            .or_else(plain),
    };
    let typed = typed?.to_string();
    let mut characters = typed.chars();
    match (characters.next(), characters.next()) {
        (Some(c), None) if !c.is_control() && !FUNCTION_CHARACTERS.contains(&c) => Some(c),
        (Some(_), None) => character_at(event.keyCode()),
        (Some(_), Some(_)) | (None, _) => None,
    }
}

/// Whether an Option key held as `flags` say is one that `option_as_alt` has
/// act as Alt.
fn acts_as_alt(flags: NSEventModifierFlags, option_as_alt: OptionAsAlt) -> bool {
    let is_held = |key: usize| flags.0 & key != 0;
    match option_as_alt {
        OptionAsAlt::Both => flags.contains(NSEventModifierFlags::Option),
        OptionAsAlt::Left => is_held(LEFT_OPTION),
        OptionAsAlt::None => false,
        OptionAsAlt::Right => is_held(RIGHT_OPTION),
    }
}

/// The modifiers `flags` say are held.
fn modifiers_of(flags: NSEventModifierFlags) -> Modifiers {
    Modifiers {
        alt: flags.contains(NSEventModifierFlags::Option),
        ctrl: flags.contains(NSEventModifierFlags::Control),
        logo: flags.contains(NSEventModifierFlags::Command),
        shift: flags.contains(NSEventModifierFlags::Shift),
    }
}

/// The name of the key at `place`, for one that types nothing or is known by
/// its name.
fn name_of(place: u16) -> Option<KeyName> {
    Some(match place {
        0x24 | 0x4c => KeyName::Enter,
        0x30 => KeyName::Tab,
        0x33 => KeyName::Backspace,
        0x35 => KeyName::Escape,
        // Help, where other keyboards have Insert.
        0x72 => KeyName::Insert,
        0x73 => KeyName::Home,
        0x74 => KeyName::PageUp,
        0x75 => KeyName::Delete,
        0x77 => KeyName::End,
        0x79 => KeyName::PageDown,
        0x7b => KeyName::Left,
        0x7c => KeyName::Right,
        0x7d => KeyName::Down,
        0x7e => KeyName::Up,
        place => {
            let index = FUNCTION_KEYS.iter().position(|key| *key == place)?;
            KeyName::F(u8::try_from(index + 1).ok()?)
        }
    })
}

/// What a US layout types without Shift at `place`.
fn character_at(place: u16) -> Option<char> {
    CHARACTER_RUNS.iter().find_map(|(first, run)| {
        let index = place.checked_sub(*first)?;
        run.chars().nth(index.into())
    })
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_places_are_those_of_a_us_layout() {
        let places = [
            (0x00, 'a'),
            (0x09, 'v'),
            (0x0b, 'b'),
            (0x12, '1'),
            (0x18, '='),
            (0x1d, '0'),
            (0x23, 'p'),
            (0x25, 'l'),
            (0x2a, '\\'),
            (0x2f, '.'),
            (0x31, ' '),
            (0x32, '`'),
            (0x52, '0'),
            (0x59, '7'),
            (0x5c, '9'),
        ];
        for (place, c) in places {
            assert_eq!(character_at(place), Some(c), "{place:#x}");
        }
        // The key beside a short left Shift, Return, Tab, and Cmd.
        for place in [0x0a, 0x24, 0x30, 0x37] {
            assert_eq!(character_at(place), None, "{place:#x}");
        }
    }

    #[test]
    fn test_only_the_option_keys_asked_for_act_as_alt() {
        let left = NSEventModifierFlags(NSEventModifierFlags::Option.0 | LEFT_OPTION);
        assert!(acts_as_alt(left, OptionAsAlt::Both));
        assert!(acts_as_alt(left, OptionAsAlt::Left));
        assert!(!acts_as_alt(left, OptionAsAlt::Right));
        assert!(!acts_as_alt(left, OptionAsAlt::None));
        assert!(!acts_as_alt(NSEventModifierFlags::Shift, OptionAsAlt::Both));
    }
}
