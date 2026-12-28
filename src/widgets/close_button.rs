//! [`CloseButton`]: a square button showing a cross, which closes what it
//! sits on, as a floating panel's header has. Named for screen readers by
//! the theme's [`Strings::close`](crate::Strings).
//!
//! Keys, while it has the keyboard: Enter or Space presses it. A left
//! press on it presses it too; the pointer over it lights it.

use accesskit::{Action, Node, Role};

use super::super::app::access::AccessAction;
use super::super::app::context::EventCx;
use super::super::app::control::{Control, MeasureCx};
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::widget::{Response, Widget};
use super::super::base::geometry::{Point, Rect};
use super::super::base::key::{KeyCode, Mods};
use super::super::base::look::{Interaction, Role as LookRole};
use super::super::base::theme::{ControlSize, Theme};
use super::super::input::event::{Input, PointerButton};
use super::super::render::icon::Icon;

// ========================================================================
// Constants
// ========================================================================

/// The cross's size and the thickness of its strokes, in logical pixels.
const ICON_SIZE: f32 = 8.0;
const STROKE: f32 = 1.0;

// ========================================================================
// Data Structures
// ========================================================================

/// A button showing a cross that reports a press as
/// [`CloseButtonResponse::Pressed`].
#[derive(Clone, Debug, Default)]
pub(crate) struct CloseButton {
    /// Where it was drawn last, if it was.
    drawn: Option<Rect>,
    /// Whether it has the keyboard.
    focused: bool,
    /// Whether the pointer is over it.
    hovered: bool,
    /// What screen readers call it: the theme's word for closing.
    label: String,
}

/// What a close button did with an input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CloseButtonResponse {
    /// It took the input without being pressed: the pointer lit it.
    Handled,
    /// It left the input alone.
    Ignored,
    /// It was pressed.
    Pressed,
}

// ========================================================================
// CloseButton Implementations
// ========================================================================

impl CloseButton {
    /// Describes the button as last drawn to screen readers as `id`: a
    /// clickable button named by the theme's word for closing.
    pub(crate) fn access(&self, frame: &mut Frame, id: FocusId) {
        let Some(drawn) = self.drawn else {
            return;
        };
        let mut node = Node::new(Role::Button);
        node.set_label(self.label.as_str());
        node.add_action(Action::Click);
        frame.access(id, drawn, node);
    }

    /// Does what a screen reader's `action` on the button described as
    /// `id` asks: a click presses it.
    pub(crate) fn access_action(
        &mut self,
        id: FocusId,
        action: AccessAction,
    ) -> CloseButtonResponse {
        match action {
            AccessAction::Click(target) if target == id => CloseButtonResponse::Pressed,
            AccessAction::Click(_)
            | AccessAction::Decrement(_)
            | AccessAction::Focus(_)
            | AccessAction::Increment(_)
            | AccessAction::SelectText(_)
            | AccessAction::SetText(_) => CloseButtonResponse::Ignored,
        }
    }

    /// Where it was drawn last; `None` before it first was.
    pub(crate) fn drawn(&self) -> Option<Rect> {
        self.drawn
    }

    /// Whether `point` is over the button as last drawn.
    fn is_over(&self, point: Point) -> bool {
        self.drawn.is_some_and(|drawn| drawn.contains(point))
    }
}

impl Widget for CloseButton {
    type Output = Rect;
    type Response = CloseButtonResponse;

    /// Reacts to `input`: Enter or Space while focused and a left press
    /// over it press it, and the pointer coming and going lights it.
    fn handle(&mut self, input: &Input, cx: &mut EventCx<'_>) -> CloseButtonResponse {
        let response = match input {
            Input::Key(key)
                if self.focused
                    && key.mods == Mods::NONE
                    && matches!(key.code, KeyCode::Enter | KeyCode::Char(' ')) =>
            {
                CloseButtonResponse::Pressed
            }
            Input::PointerButton(button)
                if button.pressed
                    && button.button == PointerButton::Left
                    && self.is_over(button.position) =>
            {
                CloseButtonResponse::Pressed
            }
            Input::PointerMoved(point) => {
                let over = self.is_over(*point);
                match std::mem::replace(&mut self.hovered, over) == over {
                    true => CloseButtonResponse::Ignored,
                    false => CloseButtonResponse::Handled,
                }
            }
            Input::PointerLeft if self.hovered => {
                self.hovered = false;
                CloseButtonResponse::Handled
            }
            Input::AppearanceChanged(_)
            | Input::CloseRequested
            | Input::FileDropped(_)
            | Input::FileHovered(_)
            | Input::FileHoverCancelled
            | Input::ImageDropped(_)
            | Input::TextDropped(_)
            | Input::FocusGained
            | Input::FocusLost
            | Input::Ime(_)
            | Input::Key(_)
            | Input::KeyReleased(_)
            | Input::PointerButton(_)
            | Input::PointerLeft
            | Input::Wheel(_) => CloseButtonResponse::Ignored,
        };
        if !response.is_ignored() {
            cx.request_redraw();
        }
        response
    }

    /// Draws the button as a square as tall as `area`, at its right, lit
    /// while the pointer is over it, and returns the square.
    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) -> Rect {
        let scale_factor = frame.scale_factor();
        let side = area.height.min(area.width);
        let square = Rect::new(
            area.x + area.width - side,
            (area.y + (area.height - side) / 2.0).round(),
            side,
            side,
        );
        let state = Interaction {
            hover: f32::from(u8::from(self.hovered)),
            ..Interaction::default()
        };
        frame.draw_look(square, &theme.look(LookRole::Quiet, state, scale_factor));
        for stroke in Icon::Close.strokes(square, ICON_SIZE, STROKE, scale_factor) {
            frame.fill_rect_over_text(stroke, theme.foreground);
        }
        if self.label != theme.strings.close {
            self.label = theme.strings.close.to_string();
        }
        self.drawn = Some(square);
        square
    }

    fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
    }

    fn is_focused(&self) -> bool {
        self.focused
    }
}

impl Control for CloseButton {
    type Props<'a> = ();
    type Value = ();

    /// Nothing to copy: the button shows the same cross whatever the app.
    fn sync(&mut self, _props: ()) {}

    /// As tall as a regular control.
    fn measure(&self, _width: f32, cx: &MeasureCx) -> f32 {
        cx.control_height(ControlSize::Regular)
    }

    /// A press, for the app to close what the button sits on.
    fn changed(&self, response: CloseButtonResponse) -> Option<()> {
        (response == CloseButtonResponse::Pressed).then_some(())
    }
}

impl Response for CloseButtonResponse {
    fn is_ignored(&self) -> bool {
        matches!(self, Self::Ignored)
    }
}
