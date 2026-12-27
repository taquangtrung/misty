//! What the keyboard types: the keymap of the window system, dead keys and
//! compose sequences, and the repeats of a key held down, which on Wayland
//! are the app's to make.

use std::time::{Duration, Instant};

use kbvm::lookup::LookupTable;
use kbvm::xkb::compose::{self, ComposeTable, FeedResult};
use kbvm::xkb::diagnostic::WriteToLog;
use kbvm::xkb::{Context, Keymap};
use kbvm::{Components, GroupIndex, Keycode, Keysym, ModifierMask, syms};

use super::super::{KeyEvent, KeyName, Modifiers, SystemError, WindowId};

// ========================================================================
// Constants
// ========================================================================

/// How long a key is held before it repeats, and how long between repeats,
/// until the compositor says.
const DEFAULT_REPEAT: Repeat = Repeat {
    delay: Duration::from_millis(400),
    interval: Duration::from_millis(40),
};

/// The keys typing characters, by the kernel's codes, each with what a US
/// layout types there without Shift: the code of a row's first key and the
/// row's characters.
const CHARACTER_ROWS: [(u32, &str); 5] = [
    (2, "1234567890-="),
    (16, "qwertyuiop[]"),
    (30, "asdfghjkl;'`"),
    (43, "\\zxcvbnm,./"),
    (57, " "),
];

// ========================================================================
// Data Structures
// ========================================================================

/// The state of a seat's keyboard.
pub(crate) struct Keyboard {
    /// The user's compose sequences and how far into one the keys are.
    compose: Option<(ComposeTable, compose::State)>,
    /// The modifiers and layout in effect.
    components: Components,
    /// The window with the keyboard.
    pub(crate) focus: Option<WindowId>,
    /// The key held down that repeats, if any.
    held: Option<Held>,
    /// What each key types, once the compositor has said.
    keymap: Option<LookupTable>,
    /// How keys repeat, or `None` when they do not.
    repeat: Option<Repeat>,
}

/// How a key held down repeats.
#[derive(Clone, Copy, Debug)]
struct Repeat {
    delay: Duration,
    interval: Duration,
}

/// A key held down that repeats.
#[derive(Clone, Copy, Debug)]
struct Held {
    /// The key, by the kernel's code.
    code: u32,
    /// What it typed when it was pressed.
    event: KeyEvent,
    /// When it repeats next.
    next: Instant,
}

// ========================================================================
// Keyboard Implementations
// ========================================================================

impl Default for Keyboard {
    fn default() -> Self {
        let compose = Context::default()
            .compose_table_builder()
            .build(WriteToLog)
            .map(|table| {
                let state = table.create_state();
                (table, state)
            });
        Self {
            compose,
            components: Components::default(),
            focus: None,
            held: None,
            keymap: None,
            repeat: Some(DEFAULT_REPEAT),
        }
    }
}

impl Keyboard {
    /// Takes `keymap`, in the XKB text format, for what the keys type.
    pub(crate) fn read_keymap(&mut self, keymap: &[u8]) -> Result<(), SystemError> {
        self.set_keymap(&Context::default().keymap_from_bytes(WriteToLog, None, keymap)?);
        Ok(())
    }

    /// Takes `keymap` for what the keys type.
    pub(crate) fn set_keymap(&mut self, keymap: &Keymap) {
        self.keymap = Some(keymap.to_builder().build_lookup_table());
    }

    /// Takes how keys repeat: `rate` times a second after `delay`
    /// milliseconds, or never at a rate of 0.
    pub(crate) fn set_repeat(&mut self, rate: i32, delay: i32) {
        let rate = u32::try_from(rate).unwrap_or(0);
        self.repeat = Duration::from_secs(1)
            .checked_div(rate)
            .map(|interval| Repeat {
                delay: Duration::from_millis(u64::try_from(delay).unwrap_or(0)),
                interval,
            });
    }

    /// Takes the modifiers `pressed`, `latched`, and `locked` and the layout
    /// `group`, and says what is held.
    pub(crate) fn set_modifiers(
        &mut self,
        pressed: u32,
        latched: u32,
        locked: u32,
        group: u32,
    ) -> Modifiers {
        self.components.mods_pressed = ModifierMask(pressed);
        self.components.mods_latched = ModifierMask(latched);
        self.components.mods_locked = ModifierMask(locked);
        self.components.group_locked = GroupIndex(group);
        self.components.update_effective();
        let mods = self.components.mods;
        Modifiers {
            alt: mods.contains(ModifierMask::ALT),
            ctrl: mods.contains(ModifierMask::CONTROL),
            logo: mods.contains(ModifierMask::SUPER),
            shift: mods.contains(ModifierMask::SHIFT),
        }
    }

    /// Follows the key of the kernel's `code` going down at `now`.
    pub(crate) fn press(&mut self, code: u32, now: Instant) -> KeyEvent {
        let (symbol, repeats) = self.symbol_of(code);
        let event = KeyEvent {
            key: symbol.and_then(|symbol| self.typed(symbol)),
            place: place_of(code),
            pressed: true,
            repeat: false,
            synthetic: false,
        };
        // A modifier or a dead key leaves the key held before it repeating.
        if repeats && event.key.is_some() {
            self.held = self.repeat.map(|repeat| Held {
                code,
                event,
                next: now + repeat.delay,
            });
        }
        event
    }

    /// Follows the key of the kernel's `code` going up.
    pub(crate) fn release(&mut self, code: u32) -> KeyEvent {
        if self.held.is_some_and(|held| held.code == code) {
            self.held = None;
        }
        KeyEvent {
            key: self.symbol_of(code).0.and_then(name_of),
            place: place_of(code),
            pressed: false,
            repeat: false,
            synthetic: false,
        }
    }

    /// Forgets the key held and the sequence begun: the keyboard went
    /// elsewhere.
    pub(crate) fn leave(&mut self) {
        self.focus = None;
        self.held = None;
        if let Some((table, state)) = &mut self.compose {
            *state = table.create_state();
        }
    }

    /// When the key held repeats next.
    pub(crate) fn next_repeat(&self) -> Option<Instant> {
        self.held.map(|held| held.next)
    }

    /// The repeat due at `now`, if one is. Those missed by an app that was
    /// busy are not made up for.
    pub(crate) fn take_repeat(&mut self, now: Instant) -> Option<KeyEvent> {
        let interval = self.repeat?.interval;
        let held = self.held.as_mut().filter(|held| held.next <= now)?;
        held.next = (held.next + interval).max(now);
        Some(KeyEvent {
            repeat: true,
            ..held.event
        })
    }

    /// The symbol the layout gives the key of the kernel's `code`, and
    /// whether the key repeats.
    fn symbol_of(&self, code: u32) -> (Option<Keysym>, bool) {
        let Some(keymap) = &self.keymap else {
            return (None, false);
        };
        let Components { group, mods, .. } = self.components;
        let lookup = keymap
            .lookup(group, mods, Keycode::from_evdev(code))
            .with_ctrl_transform(false)
            .with_ctrl_fallback(false);
        let mut symbols = lookup.into_iter();
        let symbol = match (symbols.next(), symbols.next()) {
            (Some(symbol), None) => Some(symbol.keysym()),
            (Some(_), Some(_)) | (None, _) => None,
        };
        (symbol, lookup.repeats())
    }

    /// The key `symbol` types, a dead key or one inside a compose sequence
    /// typing none, and the last of a sequence what the sequence makes.
    fn typed(&mut self, symbol: Keysym) -> Option<KeyName> {
        let Some((table, state)) = &mut self.compose else {
            return name_of(symbol);
        };
        match table.feed(state, symbol) {
            None => name_of(symbol),
            Some(FeedResult::Aborted | FeedResult::Pending) => None,
            Some(FeedResult::Composed { string, keysym }) => {
                let mut chars = string.unwrap_or_default().chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) => Some(KeyName::Char(c)),
                    (Some(_), Some(_)) => None,
                    (None, _) => keysym.and_then(name_of),
                }
            }
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The name of the key typing `symbol`; `None` for one with no name here (a
/// dead key, a media key, a lone modifier).
fn name_of(symbol: Keysym) -> Option<KeyName> {
    Some(match symbol {
        syms::BackSpace => KeyName::Backspace,
        syms::Delete | syms::KP_Delete => KeyName::Delete,
        syms::Down | syms::KP_Down => KeyName::Down,
        syms::End | syms::KP_End => KeyName::End,
        syms::Escape => KeyName::Escape,
        syms::Home | syms::KP_Home => KeyName::Home,
        syms::ISO_Left_Tab | syms::KP_Tab | syms::Tab => KeyName::Tab,
        syms::Insert | syms::KP_Insert => KeyName::Insert,
        syms::KP_Enter | syms::Return => KeyName::Enter,
        syms::KP_Left | syms::Left => KeyName::Left,
        syms::KP_Page_Down | syms::Page_Down => KeyName::PageDown,
        syms::KP_Page_Up | syms::Page_Up => KeyName::PageUp,
        syms::KP_Right | syms::Right => KeyName::Right,
        syms::KP_Up | syms::Up => KeyName::Up,
        Keysym(symbol) if (syms::F1.0..=syms::F24.0).contains(&symbol) => {
            KeyName::F(u8::try_from(symbol - syms::F1.0 + 1).ok()?)
        }
        other => KeyName::Char(other.char().filter(|c| !c.is_control())?),
    })
}

/// The key a US layout has at the kernel's `code`, as it types without
/// Shift; `None` for a place with no name here.
fn place_of(code: u32) -> Option<KeyName> {
    for (first, row) in CHARACTER_ROWS {
        let index = code.checked_sub(first).map(|index| index as usize);
        if let Some(c) = index.and_then(|index| row.chars().nth(index)) {
            return Some(KeyName::Char(c));
        }
    }
    Some(match code {
        1 => KeyName::Escape,
        14 => KeyName::Backspace,
        15 => KeyName::Tab,
        28 | 96 => KeyName::Enter,
        59..=68 => KeyName::F(u8::try_from(code - 58).ok()?),
        87 | 88 => KeyName::F(u8::try_from(code - 76).ok()?),
        102 => KeyName::Home,
        103 => KeyName::Up,
        104 => KeyName::PageUp,
        105 => KeyName::Left,
        106 => KeyName::Right,
        107 => KeyName::End,
        108 => KeyName::Down,
        109 => KeyName::PageDown,
        110 => KeyName::Insert,
        111 => KeyName::Delete,
        183..=194 => KeyName::F(u8::try_from(code - 170).ok()?),
        _ => return None,
    })
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    /// The kernel's codes of some keys.
    const A: u32 = 30;
    const LEFT_SHIFT: u32 = 42;
    const SLASH: u32 = 53;

    /// A keymap of a letter, a dead key, and Shift.
    const KEYMAP: &[u8] = br#"xkb_keymap {
        xkb_keycodes { <a> = 38; <acute> = 48; <shift> = 50; <slash> = 61; };
        xkb_types {
            type "TWO" {
                modifiers = Shift;
                map[Shift] = Level2;
                level_name[Level1] = "Base";
                level_name[Level2] = "Shift";
            };
        };
        xkb_compat { };
        xkb_symbols {
            key.repeat = true;
            key.type = "TWO";
            key <a> { [ a, A ] };
            key <acute> { [ dead_acute, dead_acute ] };
            key <slash> { [ slash, question ] };
            key <shift> { repeat = false, [ Shift_L, Shift_L ] };
        };
    };"#;

    fn keyboard() -> Keyboard {
        let mut keyboard = Keyboard::default();
        keyboard.read_keymap(KEYMAP).expect("a valid keymap");
        let compose = Context::default();
        let mut builder = compose.compose_table_builder();
        builder.buffer("<dead_acute> <a> : \"\u{e1}\" aacute\n");
        let table = builder.build(WriteToLog).expect("a compose table");
        let state = table.create_state();
        keyboard.compose = Some((table, state));
        keyboard
    }

    #[test]
    fn test_a_key_types_what_the_layout_says_and_keeps_its_place() {
        let mut keyboard = keyboard();
        let now = Instant::now();
        assert_eq!(keyboard.press(SLASH, now).key, Some(KeyName::Char('/')));
        let held = keyboard.set_modifiers(1, 0, 0, 0);
        assert!(held.shift && !held.ctrl);
        let question = keyboard.press(SLASH, now);
        assert_eq!(question.key, Some(KeyName::Char('?')));
        assert_eq!(question.place, Some(KeyName::Char('/')));
        // Ctrl alone, which types control characters in a terminal.
        keyboard.set_modifiers(4, 0, 0, 0);
        assert_eq!(keyboard.press(A, now).key, Some(KeyName::Char('a')));
    }

    #[test]
    fn test_a_dead_key_types_nothing_until_the_next_makes_one_character() {
        let mut keyboard = keyboard();
        let now = Instant::now();
        assert_eq!(keyboard.press(40, now).key, None);
        assert_eq!(keyboard.press(LEFT_SHIFT, now).key, None);
        assert_eq!(keyboard.press(A, now).key, Some(KeyName::Char('\u{e1}')));
        assert_eq!(keyboard.press(A, now).key, Some(KeyName::Char('a')));
    }

    #[test]
    fn test_a_held_key_repeats_until_it_is_let_go() {
        let mut keyboard = keyboard();
        keyboard.set_repeat(20, 300);
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        keyboard.press(A, start);
        keyboard.press(LEFT_SHIFT, at(10));
        assert!(keyboard.take_repeat(at(299)).is_none());
        let repeat = keyboard.take_repeat(at(300)).expect("a repeat");
        assert!(repeat.repeat && repeat.pressed);
        assert_eq!(repeat.key, Some(KeyName::Char('a')), "not what Shift makes");
        assert_eq!(keyboard.next_repeat(), Some(at(350)));
        assert!(keyboard.take_repeat(at(900)).is_some());
        assert_eq!(keyboard.next_repeat(), Some(at(900)), "none made up for");
        keyboard.release(LEFT_SHIFT);
        assert!(keyboard.next_repeat().is_some());
        keyboard.release(A);
        assert_eq!(keyboard.next_repeat(), None);
        keyboard.set_repeat(0, 300);
        keyboard.press(A, at(1000));
        assert_eq!(keyboard.next_repeat(), None, "the user turned it off");
    }

    #[test]
    fn test_places_are_named_by_the_us_layout() {
        for (code, name) in [
            (2, KeyName::Char('1')),
            (13, KeyName::Char('=')),
            (27, KeyName::Char(']')),
            (41, KeyName::Char('`')),
            (43, KeyName::Char('\\')),
            (44, KeyName::Char('z')),
            (SLASH, KeyName::Char('/')),
            (57, KeyName::Char(' ')),
            (59, KeyName::F(1)),
            (88, KeyName::F(12)),
            (183, KeyName::F(13)),
            (194, KeyName::F(24)),
        ] {
            assert_eq!(place_of(code), Some(name), "code {code}");
        }
        assert_eq!(place_of(LEFT_SHIFT), None);
        assert_eq!(place_of(76), None, "a keypad digit");
    }
}
