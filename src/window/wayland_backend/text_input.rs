//! Input methods: tells the compositor where text is typed, and gathers
//! what an input method composes and types there.

use std::mem;

use smithay_client_toolkit::globals::GlobalData;
use smithay_client_toolkit::reexports::client::protocol::wl_seat::WlSeat;
use smithay_client_toolkit::reexports::client::{Connection, Dispatch, QueueHandle};
use smithay_client_toolkit::reexports::protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::{self, ZwpTextInputManagerV3};
use smithay_client_toolkit::reexports::protocols::wp::text_input::zv3::client::zwp_text_input_v3::{
    self, ContentHint, ContentPurpose, ZwpTextInputV3,
};

use super::super::{ImeEvent, WindowEvent, WindowId};
use super::popup::LogicalRect;
use super::state::State;

// ========================================================================
// Data Structures
// ========================================================================

/// A seat's line to the user's input method.
pub(super) struct TextInput {
    composing: Composing,
    /// The window with the text focus, whose surface the compositor named.
    focus: Option<WindowId>,
    object: ZwpTextInputV3,
    /// What the compositor was last told.
    told: TextWish,
}

/// Whether a window takes composed text, and where.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct TextWish {
    /// Whether an input method may compose.
    pub(super) allowed: bool,
    /// The caret, which candidates are kept beside.
    pub(super) area: Option<LogicalRect>,
}

/// What an input method is composing. Its changes come in parts, which
/// count together once it is done with them.
#[derive(Clone, Debug, Default, PartialEq)]
struct Composing {
    /// Whether a composition was told and not yet taken back.
    is_shown: bool,
    next_commit: Option<String>,
    next_preedit: Option<ComposedText>,
}

/// Text being composed, its caret or selection the byte range `cursor`.
#[derive(Clone, Debug, PartialEq)]
struct ComposedText {
    cursor: Option<(usize, usize)>,
    text: String,
}

// ========================================================================
// TextInput Implementations
// ========================================================================

impl TextInput {
    /// The line to the input method of `seat`.
    pub(super) fn new(
        manager: &ZwpTextInputManagerV3,
        seat: &WlSeat,
        queue: &QueueHandle<State>,
    ) -> Self {
        Self {
            composing: Composing::default(),
            focus: None,
            object: manager.get_text_input(seat, queue, GlobalData),
            told: TextWish::default(),
        }
    }

    /// The window with the text focus.
    pub(super) fn focus(&self) -> Option<WindowId> {
        self.focus
    }

    /// Tells the compositor `wish`, what the window with the text focus
    /// wants, where it changed, and gives the event that makes for the
    /// window.
    pub(super) fn follow(&mut self, wish: TextWish) -> Option<ImeEvent> {
        if self.told == wish || !(self.told.allowed || wish.allowed) {
            return None;
        }
        let was_allowed = mem::replace(&mut self.told, wish).allowed;
        let event = match (was_allowed, wish.allowed) {
            (false, _) => {
                // Forgets everything told before, so all of it follows.
                self.object.enable();
                self.object
                    .set_content_type(ContentHint::None, ContentPurpose::Normal);
                Some(ImeEvent::Enabled)
            }
            (true, true) => None,
            (true, false) => {
                self.composing = Composing::default();
                self.object.disable();
                Some(ImeEvent::Disabled)
            }
        };
        if let Some(LogicalRect { position, size }) = wish.area.filter(|_| wish.allowed) {
            self.object
                .set_cursor_rectangle(position.x, position.y, size.width, size.height);
        }
        self.object.commit();
        event
    }

    /// Lets go of the input method, as when the seat has lost it.
    pub(super) fn destroy(self) {
        self.object.destroy();
    }
}

// ========================================================================
// Composing Implementations
// ========================================================================

impl Composing {
    /// Takes the text composed next, its caret or selection from byte
    /// `begin` to `end`: hidden at -1, or anywhere no character starts.
    fn compose(&mut self, text: String, begin: i32, end: i32) {
        let index = |at: i32| {
            usize::try_from(at)
                .ok()
                .filter(|at| text.is_char_boundary(*at))
        };
        let cursor = index(begin).map(|begin| (begin, index(end).unwrap_or(begin)));
        self.next_preedit = (!text.is_empty()).then_some(ComposedText { cursor, text });
    }

    /// What the parts since the last time come to: the old composition goes,
    /// what was typed comes, and then what is composed next.
    fn finish(&mut self) -> Vec<ImeEvent> {
        let commit = self.next_commit.take().filter(|text| !text.is_empty());
        let preedit = self.next_preedit.take();
        let was_shown = mem::replace(&mut self.is_shown, preedit.is_some());
        let mut events = Vec::new();
        if was_shown && (commit.is_some() || preedit.is_none()) {
            events.push(ImeEvent::Preedit {
                cursor: None,
                text: String::new(),
            });
        }
        events.extend(commit.map(ImeEvent::Commit));
        events.extend(
            preedit.map(|ComposedText { cursor, text }| ImeEvent::Preedit { cursor, text }),
        );
        events
    }
}

// ========================================================================
// What the compositor says
// ========================================================================

impl Dispatch<ZwpTextInputV3, GlobalData> for State {
    fn event(
        state: &mut Self,
        object: &ZwpTextInputV3,
        event: zwp_text_input_v3::Event,
        _: &GlobalData,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let entered = match &event {
            zwp_text_input_v3::Event::Enter { surface } => {
                state.window_of(surface).map(|window| window.id)
            }
            _ => None,
        };
        let Some(input) = &mut state.text_input else {
            return;
        };
        // What came for one the seat has lost since.
        if input.object != *object {
            return;
        }
        match event {
            zwp_text_input_v3::Event::CommitString { text } => input.composing.next_commit = text,
            zwp_text_input_v3::Event::Done { .. } => {
                let events = input.composing.finish();
                // What it composed before it was told to stop.
                if !input.told.allowed {
                    return;
                }
                if let Some(id) = input.focus {
                    let told = events
                        .into_iter()
                        .map(|event| (id, WindowEvent::Ime(event)));
                    state.events.extend(told);
                }
            }
            zwp_text_input_v3::Event::Enter { .. } => input.focus = entered,
            zwp_text_input_v3::Event::Leave { .. } => {
                let stopped = input.follow(TextWish::default());
                if let (Some(id), Some(event)) = (input.focus.take(), stopped) {
                    state.events.push_back((id, WindowEvent::Ime(event)));
                }
            }
            zwp_text_input_v3::Event::PreeditString {
                cursor_begin,
                cursor_end,
                text,
            } => {
                input
                    .composing
                    .compose(text.unwrap_or_default(), cursor_begin, cursor_end);
            }
            // Asked only of apps that say what is around the caret.
            _ => {}
        }
    }
}

impl Dispatch<ZwpTextInputManagerV3, GlobalData> for State {
    fn event(
        _: &mut Self,
        _: &ZwpTextInputManagerV3,
        _: zwp_text_input_manager_v3::Event,
        _: &GlobalData,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn preedit(text: &str, cursor: Option<(usize, usize)>) -> ImeEvent {
        ImeEvent::Preedit {
            cursor,
            text: text.to_owned(),
        }
    }

    #[test]
    fn test_a_composition_is_replaced_then_typed_then_gone() {
        let mut composing = Composing::default();
        composing.compose("か".to_owned(), 3, 3);
        assert_eq!(composing.finish(), [preedit("か", Some((3, 3)))]);
        composing.compose("かな".to_owned(), 1, 6);
        assert_eq!(
            composing.finish(),
            [preedit("かな", None)],
            "a caret inside a character is hidden"
        );
        composing.next_commit = Some("仮名".to_owned());
        composing.compose("d".to_owned(), -1, -1);
        assert_eq!(
            composing.finish(),
            [
                preedit("", None),
                ImeEvent::Commit("仮名".to_owned()),
                preedit("d", None),
            ],
            "typed before what is composed next"
        );
        assert_eq!(composing.finish(), [preedit("", None)], "given up");
        assert_eq!(composing.finish(), [], "nothing left to take back");
    }
}
