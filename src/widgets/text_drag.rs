//! Selected text dragged out of a widget by the pointer, and text dragged
//! over one: what every widget showing text shares of it.

use super::super::app::context::EventCx;
use super::super::base::geometry::Point;
use super::super::base::theme::Theme;
use super::super::input::event::{Input, PointerButton};
use super::super::render::icon::logical;
use super::drag::DRAG_THRESHOLD;

// ========================================================================
// Data Structures
// ========================================================================

/// The text drags of one widget.
#[derive(Clone, Debug, Default)]
pub(super) struct TextDrag {
    /// Whether the selection was dragged out of this widget last.
    is_out: bool,
    /// Where text dragged over the widget would land in its text.
    landing: Option<usize>,
    /// The press held on the selection, until it drags it or is let go.
    press: Option<HeldPress>,
    /// The theme the selection was drawn in, for the label of its drag.
    theme: Option<Box<Theme>>,
}

/// A press on selected text.
#[derive(Clone, Copy, Debug, PartialEq)]
struct HeldPress {
    at: Point,
    /// How far, in physical pixels, the pointer must move to drag the text.
    threshold: f32,
}

/// What became of a press held on selected text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum HeldText {
    /// It was let go where it was: a click, made here.
    Clicked(Point),
    /// It has not moved far enough yet.
    Held,
    /// It drags the text, which is now to be handed to the desktop.
    Dragged,
}

// ========================================================================
// TextDrag Implementations
// ========================================================================

impl TextDrag {
    /// Notes that the widget was drawn in `theme`, with or without a
    /// selection that could be dragged.
    pub(super) fn note_drawn(&mut self, has_selection: bool, theme: &Theme) {
        match has_selection {
            true if self.theme.as_deref() == Some(theme) => {}
            true => self.theme = Some(Box::new(theme.clone())),
            false => self.theme = None,
        }
    }

    /// Takes a single left press at `at`, `on_selection` or elsewhere in
    /// the text, and says whether it is held to drag the selection. It is
    /// not where the desktop takes no text from the window (`can_drag`).
    pub(super) fn press(
        &mut self,
        at: Point,
        on_selection: bool,
        scale_factor: f64,
        can_drag: bool,
    ) -> bool {
        self.is_out = false;
        let held = on_selection && self.theme.is_some() && can_drag;
        self.press = held.then(|| HeldPress {
            at,
            threshold: logical(DRAG_THRESHOLD, scale_factor),
        });
        held
    }

    /// Follows `input` while a press is held on the selection; `None` when
    /// none is held.
    pub(super) fn follow(&mut self, input: &Input) -> Option<HeldText> {
        let press = self.press?;
        match input {
            Input::PointerButton(button)
                if button.button == PointerButton::Left && !button.pressed =>
            {
                self.press = None;
                Some(HeldText::Clicked(press.at))
            }
            Input::PointerMoved(point) => {
                let moved = (point.x - press.at.x).hypot(point.y - press.at.y);
                if moved < press.threshold {
                    return Some(HeldText::Held);
                }
                self.press = None;
                Some(HeldText::Dragged)
            }
            _ => None,
        }
    }

    /// Hands the drag of the selection, `text`, to the desktop.
    pub(super) fn start(&mut self, text: Option<&str>, cx: &mut EventCx<'_>) {
        if let (Some(text), Some(theme)) = (text, &self.theme) {
            self.is_out = cx.drag_text(text, theme);
        }
    }

    /// Lets go of a press held on the selection.
    pub(super) fn release(&mut self) {
        self.press = None;
    }

    /// Where text dragged over the widget would land.
    pub(super) fn landing(&self) -> Option<usize> {
        self.landing
    }

    /// Notes where text dragged over the widget would land now, if any is,
    /// asking for a redraw when that changed.
    pub(super) fn land_at(&mut self, landing: Option<usize>, cx: &mut EventCx<'_>) {
        if self.landing != landing {
            self.landing = landing;
            cx.request_redraw();
        }
    }

    /// Takes in that `text` was dropped on the widget, and says whether it
    /// is its own selection, `selected`, moved within it.
    pub(super) fn is_moved_by_drop(&mut self, text: &str, selected: Option<&str>) -> bool {
        self.landing = None;
        std::mem::take(&mut self.is_out) && selected == Some(text)
    }
}
