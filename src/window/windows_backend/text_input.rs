//! Input methods, through the messages every Windows app can hear.

use super::super::{ImeEvent, WindowEvent};
use super::event_loop::Client;
use super::system::{self, Composed};
use super::window::Surface;

// ========================================================================
// Client Implementations
// ========================================================================

impl Client {
    /// An input method starts composing in `surface`.
    pub(super) fn start_composing(&self, surface: &Surface) {
        self.tell_ime(surface, ImeEvent::Enabled);
        surface.place_candidates();
    }

    /// An input method typed or is composing in `surface`.
    pub(super) fn follow_composing(&self, surface: &Surface, composed: Composed) {
        let Composed { committed, preedit } = composed;
        if let Some(text) = committed.filter(|text| !text.is_empty()) {
            self.tell_ime(
                surface,
                ImeEvent::Preedit {
                    cursor: None,
                    text: String::new(),
                },
            );
            self.tell_ime(surface, ImeEvent::Commit(text));
        }
        if let Some((units, caret)) = preedit {
            let (text, caret) = text_and_caret(&units, caret);
            let cursor = Some((caret, caret));
            self.tell_ime(surface, ImeEvent::Preedit { cursor, text });
        }
    }

    /// The input method is done with `surface`.
    pub(super) fn stop_composing(&self, surface: &Surface) {
        self.tell_ime(surface, ImeEvent::Disabled);
    }

    /// Tells `surface` of `event`.
    fn tell_ime(&self, surface: &Surface, event: ImeEvent) {
        self.add(surface.handle, WindowEvent::Ime(event));
    }
}

// ========================================================================
// Surface Implementations
// ========================================================================

impl Surface {
    /// Has the input method show its candidates beside the text.
    pub(super) fn place_candidates(&self) {
        let area = self.status().text_area;
        if let Some((position, size)) = area {
            system::place_candidates(self.handle, position, size);
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The text of `units`, and where in its bytes the caret is that is `caret`
/// units into it.
fn text_and_caret(units: &[u16], caret: usize) -> (String, usize) {
    let (before, after) = units.split_at(caret.min(units.len()));
    let mut text = String::from_utf16_lossy(before);
    let caret = text.len();
    text.push_str(&String::from_utf16_lossy(after));
    (text, caret)
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_the_caret_in_units_is_one_in_bytes() {
        let units: Vec<u16> = "にほn".encode_utf16().collect();
        assert_eq!(text_and_caret(&units, 2), ("にほn".to_owned(), 6));
        assert_eq!(text_and_caret(&units, 9), ("にほn".to_owned(), 7));
    }
}
