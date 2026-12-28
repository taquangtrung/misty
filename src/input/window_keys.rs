//! Window-system keys: the window runtime turns the window layer's key
//! presses and releases into misty [`Key`]s here, normalized by
//! [`Key::new`], so however the window system reported a chord there is one
//! key value for it: on Linux a shifted symbol can arrive without Shift in
//! the modifiers (`?` for Shift+/), and an uppercase letter with Ctrl but no
//! Shift; both come out as the same key the reported-with-Shift event gives.
//! Where each key sits is read apart, as a [`PhysicalKey`]: what a US layout
//! types there without Shift, every modifier kept.

use super::super::base::key::{Key, KeyCode, Mods, PhysicalKey};
#[cfg(target_os = "macos")]
use super::super::window::BarKey;
use super::super::window::{KeyEvent, KeyName, Modifiers};
use super::event::Input;

// ========================================================================
// Functions
// ========================================================================

/// What `event` means with `mods` held: the press (or repeat) of a key,
/// [`Input::Key`], or its release, [`Input::KeyReleased`], normalized by
/// [`Key::new`]; `None` for a key with no name. Composition is not seen
/// here: the input reader tracks it.
pub(crate) fn key_input(event: &KeyEvent, mods: Mods) -> Option<Input> {
    let key = Key::new(code_of(event.key?), mods);
    Some(match event.pressed {
        true => Input::Key(key),
        false => Input::KeyReleased(key),
    })
}

/// Where the key of `event` sits, with `mods` held, Shift included; `None`
/// for a place with no name.
pub(crate) fn physical_key(event: &KeyEvent, mods: Mods) -> Option<PhysicalKey> {
    Some(PhysicalKey::new(code_of(event.place?), mods))
}

/// The misty modifiers of `modifiers`.
pub(crate) fn mods_of(modifiers: Modifiers) -> Mods {
    let mut mods = Mods::NONE;
    for (held, modifier) in [
        (modifiers.alt, Mods::ALT),
        (modifiers.ctrl, Mods::CTRL),
        (modifiers.shift, Mods::SHIFT),
        (modifiers.logo, Mods::SUPER),
    ] {
        if held {
            mods |= modifier;
        }
    }
    mods
}

/// `key` as a menu of the system's shows it.
#[cfg(target_os = "macos")]
pub(crate) fn bar_key(key: Key) -> BarKey {
    BarKey {
        modifiers: Modifiers {
            alt: key.mods.contains(Mods::ALT),
            ctrl: key.mods.contains(Mods::CTRL),
            logo: key.mods.contains(Mods::SUPER),
            shift: key.mods.contains(Mods::SHIFT),
        },
        name: match key.code {
            KeyCode::Backspace => KeyName::Backspace,
            KeyCode::Char(c) => KeyName::Char(c),
            KeyCode::Delete => KeyName::Delete,
            KeyCode::Down => KeyName::Down,
            KeyCode::End => KeyName::End,
            KeyCode::Enter => KeyName::Enter,
            KeyCode::Esc => KeyName::Escape,
            KeyCode::F(number) => KeyName::F(number),
            KeyCode::Home => KeyName::Home,
            KeyCode::Insert => KeyName::Insert,
            KeyCode::Left => KeyName::Left,
            KeyCode::PageDown => KeyName::PageDown,
            KeyCode::PageUp => KeyName::PageUp,
            KeyCode::Right => KeyName::Right,
            KeyCode::Tab => KeyName::Tab,
            KeyCode::Up => KeyName::Up,
        },
    }
}

/// The misty key code of the key named `name`.
fn code_of(name: KeyName) -> KeyCode {
    match name {
        KeyName::Backspace => KeyCode::Backspace,
        KeyName::Char(c) => KeyCode::Char(c),
        KeyName::Delete => KeyCode::Delete,
        KeyName::Down => KeyCode::Down,
        KeyName::End => KeyCode::End,
        KeyName::Enter => KeyCode::Enter,
        KeyName::Escape => KeyCode::Esc,
        KeyName::F(number) => KeyCode::F(number),
        KeyName::Home => KeyCode::Home,
        KeyName::Insert => KeyCode::Insert,
        KeyName::Left => KeyCode::Left,
        KeyName::PageDown => KeyCode::PageDown,
        KeyName::PageUp => KeyCode::PageUp,
        KeyName::Right => KeyCode::Right,
        KeyName::Tab => KeyCode::Tab,
        KeyName::Up => KeyCode::Up,
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::key::parse_key;

    const NONE: Mods = Mods::NONE;

    /// The key `key` pressed, at no named place.
    fn pressed(key: KeyName) -> KeyEvent {
        KeyEvent {
            key: Some(key),
            place: None,
            pressed: true,
            repeat: false,
            synthetic: false,
        }
    }

    /// What typing `c` with `mods` held means.
    fn typed(c: char, mods: Mods) -> Option<Input> {
        key_input(&pressed(KeyName::Char(c)), mods)
    }

    fn key(spec: &str) -> Option<Input> {
        Some(Input::Key(parse_key(spec).expect("a valid key")))
    }

    #[test]
    fn test_a_shifted_symbol_is_one_key_with_or_without_shift_reported() {
        assert_eq!(typed('?', NONE), key("?"));
        assert_eq!(typed('?', Mods::SHIFT), key("?"));
        assert_eq!(typed('?', Mods::ALT | Mods::SHIFT), key("M-?"));
    }

    #[test]
    fn test_an_uppercase_letter_means_shift_even_when_shift_is_not_reported() {
        assert_eq!(typed('G', NONE), key("G"));
        assert_eq!(typed('g', Mods::SHIFT), key("G"));
        assert_eq!(typed('F', Mods::CTRL), key("C-S-f"));
        assert_eq!(typed('f', Mods::CTRL | Mods::SHIFT), key("C-S-f"));
        assert_eq!(typed('f', Mods::CTRL), key("C-f"));
    }

    #[test]
    fn test_named_keys_keep_their_modifiers_and_space_is_a_character() {
        let named = |name, mods| key_input(&pressed(name), mods);
        let ctrl_shift = Mods::CTRL | Mods::SHIFT;
        assert_eq!(named(KeyName::Tab, ctrl_shift), key("C-S-<tab>"));
        assert_eq!(typed(' ', Mods::CTRL), key("C-<space>"));
        assert_eq!(named(KeyName::F(13), NONE), key("<f13>"));
        assert_eq!(named(KeyName::Escape, Mods::SUPER), key("s-<esc>"));
    }

    #[test]
    fn test_a_physical_key_keeps_shift_on_symbols_where_the_key_drops_it() {
        let ctrl_shift = Mods::CTRL | Mods::SHIFT;
        let question = KeyEvent {
            place: Some(KeyName::Char('/')),
            ..pressed(KeyName::Char('?'))
        };
        assert_eq!(key_input(&question, ctrl_shift), key("C-?"));
        assert_eq!(
            physical_key(&question, ctrl_shift),
            Some(PhysicalKey::new(KeyCode::Char('/'), ctrl_shift)),
            "the same chord by place, Shift kept"
        );
        assert_eq!(physical_key(&pressed(KeyName::Tab), NONE), None);
    }

    #[test]
    fn test_a_release_is_its_key_released_and_a_key_with_no_name_is_none() {
        let released = KeyEvent {
            pressed: false,
            ..pressed(KeyName::Char('g'))
        };
        let g = parse_key("C-g").expect("a valid key");
        assert_eq!(
            key_input(&released, Mods::CTRL),
            Some(Input::KeyReleased(g))
        );
        let unnamed = KeyEvent {
            key: None,
            ..released
        };
        assert_eq!(key_input(&unnamed, NONE), None);
    }
}
