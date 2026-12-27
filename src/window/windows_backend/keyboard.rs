//! Windows' keys as this layer's. A key is named by what the user's layout
//! types with it, which Windows says in messages of its own that follow the
//! press.

use std::ops::RangeInclusive;

use super::super::{ImeEvent, KeyEvent, KeyName, Modifiers, WindowEvent};
use super::event_loop::Client;
use super::system::{self, Handle, KeyMessage, Typed};

// ========================================================================
// Constants
// ========================================================================

/// The keys typing characters, by where they sit, each with what a US
/// layout types there without Shift: the number of a row's first key and
/// the row's characters.
const CHARACTER_ROWS: [(u16, &str); 6] = [
    (0x02, "1234567890-="),
    (0x10, "qwertyuiop[]"),
    (0x1e, "asdfghjkl;'`"),
    (0x2b, "\\zxcvbnm,./"),
    (0x37, "*"),
    (0x39, " "),
];

/// The number pad's keys, by where they sit, with what they type.
const PAD_ROWS: [(u16, &str); 1] = [(0x47, "789-456+1230.")];

/// The first halves of characters that come in two.
const HIGH_HALVES: RangeInclusive<u16> = 0xd800..=0xdbff;

/// The first and last function key by Windows' name.
const F1: u16 = 0x70;
const F24: u16 = 0x87;

// ========================================================================
// Data Structures
// ========================================================================

/// The state of the keyboard as the windows were told it.
#[derive(Debug, Default)]
pub(super) struct Keyboard {
    /// The first half of a character that comes in two messages.
    half: Option<u16>,
    /// Whether the layout types with the right Alt key, which Windows then
    /// says is Ctrl and Alt.
    has_alt_graph: Option<bool>,
    modifiers: Modifiers,
}

// ========================================================================
// Keyboard Implementations
// ========================================================================

impl Keyboard {
    /// Notes that the user chose another layout.
    pub(super) fn forget_layout(&mut self) {
        self.has_alt_graph = None;
    }

    /// The character `unit` ends, one of the units of a text.
    fn complete(&mut self, unit: u16) -> Option<char> {
        let half = self.half.take();
        if HIGH_HALVES.contains(&unit) {
            self.half = Some(unit);
            return None;
        }
        let units = half.into_iter().chain([unit]);
        char::decode_utf16(units).find_map(Result::ok)
    }
}

// ========================================================================
// Client Implementations
// ========================================================================

impl Client {
    /// Follows a key pressed or released on `window`.
    pub(super) fn follow_key(&self, window: Handle, message: KeyMessage) {
        self.follow_modifiers(window);
        let typed = match message.pressed {
            true => system::take_typed(window),
            false => Typed::default(),
        };
        // An input method has it.
        if message.key == system::KEY_OF_INPUT_METHOD {
            return;
        }
        let text: Vec<char> = char::decode_utf16(typed.units.iter().copied())
            .filter_map(Result::ok)
            .collect();
        let named = name_of(message.key);
        let key = match (named, text.as_slice()) {
            (Some(_), _) => named,
            (None, _) if typed.is_dead => None,
            (None, [c]) if !c.is_control() => Some(KeyName::Char(*c)),
            // More than one key can name: an accent and a letter it does not
            // go on, or an emoji.
            (None, [_, _, ..]) => None,
            (None, _) => system::character_of(message)
                .or_else(|| character_at(message.place))
                .map(KeyName::Char),
        };
        self.add(
            window,
            WindowEvent::Key(KeyEvent {
                key,
                place: place_of(message),
                pressed: message.pressed,
                repeat: message.repeat,
                synthetic: false,
            }),
        );
        if text.len() > 1 {
            self.commit(window, text.into_iter().collect());
        }
    }

    /// Takes `unit` of a text another program types into `window`, as an
    /// on-screen keyboard does.
    pub(super) fn follow_character(&self, window: Handle, unit: u16) {
        let typed = self.keyboard.borrow_mut().complete(unit);
        if let Some(c) = typed.filter(|c| !c.is_control()) {
            self.commit(window, c.into());
        }
    }

    /// Tells `window` which modifiers are held, where that changed.
    pub(super) fn follow_modifiers(&self, window: Handle) {
        let has_alt_graph = self.keyboard.borrow().has_alt_graph;
        let has_alt_graph = has_alt_graph.unwrap_or_else(system::has_alt_graph);
        let held = system::modifiers(has_alt_graph);
        self.set_modifiers(window, held);
        self.keyboard.borrow_mut().has_alt_graph = Some(has_alt_graph);
    }

    /// Tells `window` that the modifiers `held` are, where that changed.
    pub(super) fn set_modifiers(&self, window: Handle, held: Modifiers) {
        let before = std::mem::replace(&mut self.keyboard.borrow_mut().modifiers, held);
        if before != held {
            self.add(window, WindowEvent::ModifiersChanged(held));
        }
    }

    /// Types `text` into `window`.
    fn commit(&self, window: Handle, text: String) {
        self.add(window, WindowEvent::Ime(ImeEvent::Commit(text)));
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The name of the key Windows calls `key`, for one that types nothing or
/// is known by its name.
fn name_of(key: u16) -> Option<KeyName> {
    Some(match key {
        0x08 => KeyName::Backspace,
        0x09 => KeyName::Tab,
        0x0d => KeyName::Enter,
        0x1b => KeyName::Escape,
        0x21 => KeyName::PageUp,
        0x22 => KeyName::PageDown,
        0x23 => KeyName::End,
        0x24 => KeyName::Home,
        0x25 => KeyName::Left,
        0x26 => KeyName::Up,
        0x27 => KeyName::Right,
        0x28 => KeyName::Down,
        0x2d => KeyName::Insert,
        0x2e => KeyName::Delete,
        F1..=F24 => KeyName::F((key - F1) as u8 + 1),
        _ => return None,
    })
}

/// The key a US layout has where `message` is from, as it types without
/// Shift.
fn place_of(message: KeyMessage) -> Option<KeyName> {
    name_of(message.key).or_else(|| character_at(message.place).map(KeyName::Char))
}

/// What a US layout types without Shift at `place`.
fn character_at(place: u16) -> Option<char> {
    // Those marked as extra are the second key of a kind; only the number
    // pad's slash types, where the first is.
    let place = match place {
        0xe035 => 0x35,
        place => place,
    };
    CHARACTER_ROWS
        .iter()
        .chain(&PAD_ROWS)
        .find_map(|(first, row)| {
            let index = place.checked_sub(*first)?;
            row.chars().nth(index.into())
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
            (0x02, '1'),
            (0x0d, '='),
            (0x1b, ']'),
            (0x29, '`'),
            (0x2b, '\\'),
            (0x35, '/'),
            (0xe035, '/'),
            (0x39, ' '),
            (0x52, '0'),
        ];
        for (place, c) in places {
            assert_eq!(character_at(place), Some(c), "{place:#x}");
        }
        // Tab, left Shift, the right Alt key, and the Windows key.
        for place in [0x0f, 0x2a, 0xe038, 0xe05b] {
            assert_eq!(character_at(place), None, "{place:#x}");
        }
    }

    #[test]
    fn test_a_character_in_two_halves_is_one() {
        let mut keyboard = Keyboard::default();
        let mut units = [0; 2];
        '🙂'.encode_utf16(&mut units);
        assert_eq!(keyboard.complete(units[0]), None);
        assert_eq!(keyboard.complete(units[1]), Some('🙂'));
        assert_eq!(keyboard.complete(u16::from(b'a')), Some('a'));
    }
}
