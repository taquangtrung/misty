//! Input methods. AppKit hands each key to the one in use, which calls back
//! with what it made of it: text, a text still being composed, a command, or
//! nothing.

use super::super::{ImeEvent, WindowEvent};
use super::event_loop::Client;
use super::window::Surface;

// ========================================================================
// Data Structures
// ========================================================================

/// What an input method is doing in a window.
#[derive(Debug, Default)]
pub(super) struct Composing {
    /// What it made so far of the key it is asked about, while it is.
    heard: Option<Heard>,
    /// The text it is composing, empty when there is none.
    marked: String,
}

/// What an input method made of a key.
#[derive(Debug, Default)]
struct Heard {
    /// Whether it took the key for a command, as an arrow is.
    has_command: bool,
    /// The text it typed.
    inserted: Option<String>,
    /// Whether it was composing when it got the key.
    was_composing: bool,
}

/// What is to come of a key: nothing when the input method has it.
#[derive(Debug, Eq, PartialEq)]
pub(super) struct Outcome {
    /// The text that is typed.
    pub(super) commit: Option<String>,
    /// Whether the key is the window's, after that text.
    pub(super) is_key: bool,
}

// ========================================================================
// Composing Implementations
// ========================================================================

impl Composing {
    /// Whether a text is being composed.
    pub(super) fn is_composing(&self) -> bool {
        !self.marked.is_empty()
    }

    /// How long the text composed is, in the units AppKit counts.
    pub(super) fn length(&self) -> usize {
        self.marked.encode_utf16().count()
    }

    /// Notes that the input method is asked about a key.
    pub(super) fn begin_key(&mut self) {
        self.heard = Some(Heard {
            was_composing: self.is_composing(),
            ..Heard::default()
        });
    }

    /// What is to come of the key, which types `typed` on its own.
    pub(super) fn end_key(&mut self, typed: &str) -> Outcome {
        let heard = self.heard.take().unwrap_or_default();
        let is_composing = heard.was_composing || self.is_composing();
        // The key itself says more than its text: it may be a chord.
        let is_plain = !is_composing && heard.inserted.as_deref().is_none_or(|text| text == typed);
        Outcome {
            commit: heard.inserted.filter(|_| !is_plain),
            is_key: is_plain || heard.has_command,
        }
    }

    /// Takes out the text the key typed so far, as more is composed after it.
    pub(super) fn take_inserted(&mut self) -> Option<String> {
        let heard = self.heard.as_mut()?;
        let inserted = heard.inserted.take()?;
        heard.was_composing = true;
        Some(inserted)
    }

    /// Notes that `text` is typed. It comes back when no key typed it.
    pub(super) fn insert(&mut self, text: String) -> Option<String> {
        self.marked.clear();
        let Some(heard) = &mut self.heard else {
            return Some(text);
        };
        heard
            .inserted
            .get_or_insert_with(String::new)
            .push_str(&text);
        None
    }

    /// Notes that `text` is being composed, and says whether one was before.
    pub(super) fn mark(&mut self, text: &str) -> bool {
        let was_composing = self.is_composing();
        text.clone_into(&mut self.marked);
        was_composing
    }

    /// Notes that the key is a command.
    pub(super) fn note_command(&mut self) {
        if let Some(heard) = &mut self.heard {
            heard.has_command = true;
        }
    }

    /// Takes out the text being composed, if there is one.
    pub(super) fn take_marked(&mut self) -> Option<String> {
        Some(std::mem::take(&mut self.marked)).filter(|text| !text.is_empty())
    }
}

// ========================================================================
// Client Implementations
// ========================================================================

impl Client {
    /// Shows `text` as being composed in `surface`, its caret or selection
    /// the units `selected`; it may be the first or the last of it.
    pub(super) fn compose(
        &self,
        surface: &Surface,
        text: String,
        selected: (usize, usize),
        was_composing: bool,
    ) {
        if text.is_empty() {
            if was_composing {
                self.finish_composing(surface, None);
            }
            return;
        }
        if !was_composing {
            self.tell_ime(surface, ImeEvent::Enabled);
        }
        let cursor = Some((byte_at(&text, selected.0), byte_at(&text, selected.1)));
        self.tell_ime(surface, ImeEvent::Preedit { cursor, text });
    }

    /// Types `text` into `surface`, in place of what was being composed.
    pub(super) fn commit(&self, surface: &Surface, text: String) {
        self.finish_composing(surface, Some(text));
    }

    /// Ends composing in `surface`, which leaves `text`.
    pub(super) fn finish_composing(&self, surface: &Surface, text: Option<String>) {
        let nothing = ImeEvent::Preedit {
            cursor: None,
            text: String::new(),
        };
        self.tell_ime(surface, nothing);
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            self.tell_ime(surface, ImeEvent::Commit(text));
        }
        self.tell_ime(surface, ImeEvent::Disabled);
    }

    /// Tells `surface` of `event`.
    fn tell_ime(&self, surface: &Surface, event: ImeEvent) {
        self.add(surface.handle, WindowEvent::Ime(event));
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Where in the bytes of `text` the character is that `unit`, one of
/// AppKit's, is in; its end when it is past that.
fn byte_at(text: &str, unit: usize) -> usize {
    let mut units = 0;
    for (byte, c) in text.char_indices() {
        if units >= unit {
            return byte;
        }
        units += c.len_utf16();
    }
    text.len()
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    /// The key is the window's, and that is all.
    const KEY: Outcome = Outcome {
        commit: None,
        is_key: true,
    };

    /// The input method has the key.
    const NOTHING: Outcome = Outcome {
        commit: None,
        is_key: false,
    };

    /// `text` is typed, and then the key is the window's or not.
    fn commit(text: &str, is_key: bool) -> Outcome {
        Outcome {
            commit: Some(text.to_owned()),
            is_key,
        }
    }

    /// What comes of a key typing `typed`, of which the input method makes
    /// what `made` does.
    fn outcome(composing: &mut Composing, typed: &str, made: impl Fn(&mut Composing)) -> Outcome {
        composing.begin_key();
        made(composing);
        composing.end_key(typed)
    }

    #[test]
    fn test_plain_typing_and_commands_are_keys() {
        let mut composing = Composing::default();
        let typed = outcome(&mut composing, "a", |c| {
            assert_eq!(c.insert("a".to_owned()), None);
        });
        assert_eq!(typed, KEY);
        let arrow = outcome(&mut composing, "\u{f702}", Composing::note_command);
        assert_eq!(arrow, KEY);
        let unknown = outcome(&mut composing, "", |_| {});
        assert_eq!(unknown, KEY);
    }

    #[test]
    fn test_a_dead_key_and_its_letter_type_one_character() {
        let mut composing = Composing::default();
        let accent = outcome(&mut composing, "", |c| {
            c.mark("´");
        });
        assert_eq!(accent, NOTHING);
        assert!(composing.is_composing());
        // The letter with the accent is what the key types on its own too.
        let letter = outcome(&mut composing, "é", |c| {
            c.insert("é".to_owned());
        });
        assert_eq!(letter, commit("é", false));
        assert!(!composing.is_composing());
    }

    #[test]
    fn test_a_key_that_ends_composing_is_not_the_windows() {
        let mut composing = Composing::default();
        composing.mark("に");
        let enter = outcome(&mut composing, "\r", |c| {
            c.insert("に".to_owned());
        });
        assert_eq!(enter, commit("に", false));
        composing.mark("に");
        let escape = outcome(&mut composing, "\u{1b}", |c| {
            c.mark("");
        });
        assert_eq!(escape, NOTHING);
    }

    #[test]
    fn test_a_command_after_a_syllable_is_still_the_windows() {
        let mut composing = Composing::default();
        composing.mark("한");
        let enter = outcome(&mut composing, "\r", |c| {
            c.insert("한".to_owned());
            c.note_command();
        });
        assert_eq!(enter, commit("한", true));
    }

    #[test]
    fn test_a_syllable_is_typed_before_the_next_is_composed() {
        let mut composing = Composing::default();
        composing.mark("한");
        let next = outcome(&mut composing, "r", |c| {
            c.insert("한".to_owned());
            assert_eq!(c.take_inserted().as_deref(), Some("한"));
            c.mark("ㄱ");
        });
        assert_eq!(next, NOTHING);
        assert!(composing.is_composing());
    }

    #[test]
    fn test_text_that_no_key_typed_comes_back() {
        let text = Composing::default().insert("🙂".to_owned());
        assert_eq!(text.as_deref(), Some("🙂"));
    }

    #[test]
    fn test_units_are_told_as_bytes() {
        assert_eq!(byte_at("にほn", 2), 6);
        assert_eq!(byte_at("a🙂b", 3), 5);
        assert_eq!(byte_at("ab", 9), 2);
    }
}
