//! [`Dialog`]: a modal box with a title, a body of rich [`Paragraph`]s
//! wrapped to its width, and a row of buttons, laid out with the
//! [`layout`](super::layout) engine and centered over a dimmed backdrop.
//!
//! Keys: Tab and Shift+Tab (or Right and Left, `l` and `h`) move the focus
//! between the buttons, wrapping; Enter or Space chooses the focused
//! button; Esc dismisses the dialog. The first primary button has the
//! focus when the dialog opens. A click on a button chooses it and a click
//! on a link in the body hands back its target; a click elsewhere does
//! nothing, so a stray click never answers a question.
//!
//! A dialog built [`Dialog::with_close_button`] shows a cross at its
//! title's right, which closes it as Esc does.
//!
//! A body taller than the window leaves it room for scrolls under the
//! title, the buttons kept in sight: the wheel, Up and Down, Page Up and
//! Page Down, and Home and End move through it.
//!
//! [`Dialog::confirm`] makes the standard dialog for a [`Confirmation`]:
//! its yes, pressed by its first letter or `y`, and Cancel, by `c` or `n`,
//! the yes focused and, for a destructive one, drawn in the danger color
//! under a warning's mark.
//!
//! A dialog built [`Dialog::with_content`] keeps room under its body for a
//! widget of the app's, such as a form or a table; a list of rows has
//! [`ListDialog`](crate::widgets::ListDialog). A window too short for the
//! room gives it fewer rows. The dialog draws its box around the room and says where
//! it is ([`Dialog::content_rect`]); the app draws its widget there after
//! the dialog, in the frame's overlay. The content has the focus when the
//! dialog opens, and Tab and Shift+Tab move it on to the buttons and back.
//! While the content has the focus, hand each key to the content's widget
//! first and to the dialog only the keys it ignored: the dialog then
//! answers Tab, Shift+Tab, and Esc and ignores the rest, so Enter, Space,
//! and the letters stay the content's. Pointer input over the content is
//! [`DialogResponse::Ignored`] (the content takes the focus), for the app
//! to hand to its widget.

use accesskit::{Action, Node, Role};

use super::super::app::access::AccessAction;
use super::super::app::context::EventCx;
use super::super::app::control::MeasureCx;
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::widget::{Response, Widget};
use super::super::base::confirmation::{
    CANCEL_LABEL, CANCEL_LETTER, Confirmation, NO_ALIAS, YES_ALIAS,
};
use super::super::base::geometry::{Point, Rect};
use super::super::base::key::{Key, KeyCode, Mods};
use super::super::base::notice::Severity;
use super::super::base::styled::{Span, TextColor, TextSize};
use super::super::base::theme::{ControlSize, POPUP_TITLE_SCALE, Theme, ThemeToken};
use super::super::input::event::{Input, PointerButton, WheelDelta, wheel_lines};
use super::super::render::icon::Icon;
use super::super::render::layout::{
    Align, Edges, Element, Extent, Justify, Length, Style, TextUnit,
};
use super::super::render::paragraph::{InlineBox, Paragraph, ParagraphLayout};
use super::button::{ButtonFace, ButtonVariant};
use super::close_button::{CloseButton, CloseButtonResponse};
use super::label::{label_space, label_width};
use super::popup::{Popup, draw_backdrop};
use super::text_field::framed_height;

// ========================================================================
// Constants
// ========================================================================

/// The child index of the first body paragraph's accessibility node; the
/// buttons' count from 0.
const PARAGRAPH_NODES: u64 = 1 << 32;

/// The child index of the close button's accessibility node, past the
/// paragraphs' and clear of the one the view's text field takes.
const CLOSE_NODE: u64 = 1 << 34;

/// How wide the dialog is unless told otherwise ([`Dialog::with_width`]),
/// in [`label_space`] units: a question reads as a short column, not a
/// line across the window.
const WIDTH_SPACES: f32 = 46.0;

/// The fewest lines of body a dialog keeps in sight, however short the
/// window: below it the dialog runs past the window rather than hide the
/// whole body.
const MIN_BODY_LINES: f32 = 2.0;

/// The fewest rows the app's content is cut to in a short window, before
/// the body scrolls instead: a list dialog's field, one row, and status
/// line. Content asking for fewer keeps them.
const MIN_CONTENT_ROWS: f32 = 5.0;

/// The margin kept between the dialog and the window's edges, in
/// [`label_space`] units.
const WINDOW_MARGIN_SPACES: f32 = 2.0;

/// The space inside the dialog's edge, in [`label_space`] units.
const PADDING_SPACES: f32 = 2.5;

/// The space between the title and the body, and between paragraphs, in
/// rows.
const TEXT_GAP_ROWS: f32 = 0.6;

/// The space above the buttons, setting them apart from the text, in rows.
const BUTTONS_GAP_ROWS: f32 = 1.5;

/// The space between a severity's icon and the title.
const SEVERITY_GAP: &str = " ";

/// The side of a severity's icon, as a share of the title's line, and how
/// much of the icon stands above the baseline, centering it on the capitals.
const SEVERITY_SHARE: f32 = 0.95;
const SEVERITY_ASCENT: f32 = 0.8;

/// The space on each side of a button's label, in [`label_space`] units.
const BUTTON_PADDING_SPACES: f32 = 2.0;

/// The narrowest a button is, in [`label_space`] units, so a short label
/// (`Stop`) still reads as a button and sits evenly beside its neighbors.
const BUTTON_MIN_SPACES: f32 = 10.0;

/// The title's color.
const TITLE_COLOR: TextColor = TextColor::Token(ThemeToken::Foreground);

/// The body's color, under the title.
const BODY_COLOR: ThemeToken = ThemeToken::Muted;

// ========================================================================
// Data Structures
// ========================================================================

/// The room a [`Dialog`] keeps under its body for the app's content.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Room {
    /// A framed text field's height.
    Field,
    /// This many rows.
    Rows(usize),
}

/// A modal dialog whose buttons hand back values of type `T`.
#[derive(Clone, Debug)]
pub struct Dialog<T> {
    /// The body's paragraphs, top to bottom.
    body: Vec<Paragraph>,
    /// The buttons, left to right.
    buttons: Vec<DialogButton<T>>,
    /// The cross at the title's right that closes it as Esc does, or
    /// `None` for a dialog without one.
    close: Option<CloseButton>,
    /// The room the app's content takes under the body, or `None` for a
    /// dialog with no content.
    content_rows: Option<Room>,
    /// Whether the content, rather than a button, has the focus.
    content_focused: bool,
    /// The index of the focused button.
    focus: usize,
    /// Where the parts were drawn last, for the pointer.
    layout: Option<DialogLayout>,
    /// Where the pointer is, or `None` outside the window.
    pointer: Option<Point>,
    /// What kind of message it is, marked before the title in its color;
    /// `None` for a plain question.
    severity: Option<Severity>,
    /// The heading.
    title: String,
    /// How far the body is scrolled, in physical pixels, when it is taller
    /// than the window leaves it room for.
    scroll: f32,
    /// How wide it is, short of the window's margins.
    width: Extent,
}

/// One button of a [`Dialog`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DialogButton<T> {
    /// A second letter that chooses it, not underlined: the `y` and `n`
    /// every confirmation takes, on buttons whose own letter is their
    /// label's.
    alias: Option<char>,
    /// Whether choosing it destroys something: drawn in the danger color.
    danger: bool,
    /// What it says.
    label: String,
    /// Whether it is the answer the dialog proposes, drawn in the accent.
    primary: bool,
    /// The letter that chooses it while a button has the focus, underlined
    /// in its label.
    shortcut: Option<char>,
    /// What choosing it hands back.
    value: T,
}

/// What became of a key or event offered to a [`Dialog`].
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum DialogResponse<T> {
    /// The button with this value was chosen: close the dialog and act.
    Activated(T),
    /// The user dismissed the dialog with Esc: close it, doing nothing.
    Closed,
    /// The dialog used the key or event.
    Handled,
    /// The key is not the dialog's.
    Ignored,
    /// The link to this target in the body was clicked: follow it; the
    /// dialog stays open.
    Link(String),
}

/// Where a dialog's parts were drawn.
#[derive(Clone, Debug, PartialEq)]
struct DialogLayout {
    /// Where the body shows, when it is taller than the window leaves it
    /// room for and scrolls; `None` while it shows whole.
    body: Option<Rect>,
    /// Each button.
    buttons: Vec<Rect>,
    /// A line of the label font, the step the arrow keys scroll by.
    line: f32,
    /// The room kept for the app's content, in a dialog with content.
    content: Option<Rect>,
    /// The whole dialog.
    page: Rect,
    /// Where each body paragraph was drawn.
    paragraph_rects: Vec<Rect>,
    /// Where each body paragraph's text and links landed.
    paragraphs: Vec<ParagraphLayout>,
    /// How far the body scrolls at most; 0 while it shows whole.
    scroll_max: f32,
}

/// The parts of a dialog's layout tree.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Part {
    /// The body paragraph at this index.
    Paragraph(usize),
    /// The button at this index.
    Button(usize),
    /// The room kept for the app's content.
    Content,
    /// The whole dialog.
    Page,
    /// The heading.
    Title,
}

// ========================================================================
// Dialog Implementations
// ========================================================================

impl<T: Clone> Dialog<T> {
    /// The dialog asking `confirmation`: its title and message, its yes
    /// handing back `yes` and its Cancel `cancel`, the yes focused. A
    /// destructive one is marked a warning and its yes drawn in the danger
    /// color; a key-only user answers by the letters on the buttons, or by
    /// `y` and `n`.
    pub fn confirm(confirmation: &Confirmation, yes: T, cancel: T) -> Self {
        let body = confirmation
            .paragraphs()
            .map(|paragraph| Paragraph::plain(paragraph, BODY_COLOR.into()))
            .collect();
        let shown = DialogButton::new(yes, confirmation.yes())
            .with_shortcut(confirmation.yes_letter())
            .with_alias(YES_ALIAS);
        let shown = match confirmation.is_destructive() {
            true => shown.danger(),
            false => shown.primary(),
        };
        let dialog = Self::new(confirmation.title(), body)
            .with_button(shown)
            .with_button(
                DialogButton::new(cancel, CANCEL_LABEL)
                    .with_shortcut(CANCEL_LETTER)
                    .with_alias(NO_ALIAS),
            );
        match confirmation.is_destructive() {
            true => dialog.with_severity(Severity::Warning),
            false => dialog,
        }
    }

    /// A dialog headed `title` showing the paragraphs of `body`, with no
    /// buttons yet.
    pub fn new(title: impl Into<String>, body: Vec<Paragraph>) -> Self {
        Self {
            body,
            buttons: Vec::new(),
            close: None,
            content_rows: None,
            content_focused: false,
            focus: 0,
            layout: None,
            pointer: None,
            severity: None,
            title: title.into(),
            scroll: 0.0,
            width: Extent::Text(WIDTH_SPACES),
        }
    }

    /// This dialog `width` wide, rather than the short column a question
    /// takes: narrower only where the window is (it keeps a margin from
    /// the window's edges), and never narrower than its buttons need, so
    /// no width draws it broken. [`Extent::Fraction`] is a share of the
    /// area it is drawn over; [`Extent::Auto`] spans it.
    pub fn with_width(self, width: Extent) -> Self {
        Self { width, ..self }
    }

    /// This dialog marked as `severity`: its icon, in its color, leading
    /// the title, as an error, a warning, or a note reads at a glance.
    pub fn with_severity(self, severity: Severity) -> Self {
        Self {
            severity: Some(severity),
            ..self
        }
    }

    /// This dialog with `button` added at the right of its buttons. The
    /// first primary button takes the focus.
    pub fn with_button(mut self, button: DialogButton<T>) -> Self {
        let has_primary = self.buttons.iter().any(|button| button.primary);
        if button.primary && !has_primary {
            self.focus = self.buttons.len();
        }
        self.buttons.push(button);
        self
    }

    /// This dialog with a cross at its title's right, lit under the
    /// pointer, which closes it as Esc does
    /// ([`DialogResponse::Closed`]). Give it one where Esc closes it, so
    /// the pointer can too.
    pub fn with_close_button(self) -> Self {
        Self {
            close: Some(CloseButton::default()),
            ..self
        }
    }

    /// This dialog with room `rows` rows tall under its body for a widget
    /// of the app's (a table, a form), which has the focus when the dialog
    /// opens. A window too short for the whole dialog cuts the room to
    /// fewer rows, down to five, before the body scrolls. See the module documentation for
    /// drawing it and routing its input.
    pub fn with_content(self, rows: usize) -> Self {
        Self {
            content_rows: Some(Room::Rows(rows)),
            content_focused: true,
            ..self
        }
    }

    /// This dialog with room under its body for a framed text field
    /// (see [`TextField::with_frame`](super::text_field::TextField::with_frame)),
    /// as tall as one, which has the focus when the dialog opens.
    pub fn with_field(self) -> Self {
        Self {
            content_rows: Some(Room::Field),
            content_focused: true,
            ..self
        }
    }

    /// Where the room for the app's content was in the last frame drawn, in
    /// physical pixels, to draw the content's widget there; `None` before
    /// the first frame and in a dialog with no content.
    pub fn content_rect(&self) -> Option<Rect> {
        self.layout.as_ref().and_then(|layout| layout.content)
    }

    /// Where the close button was in the last frame drawn, in physical
    /// pixels, to show its tooltip; `None` before the first frame and in a
    /// dialog without one.
    pub fn close_rect(&self) -> Option<Rect> {
        self.close.as_ref().and_then(CloseButton::drawn)
    }

    /// Whether the app's content, rather than a button, has the focus: the
    /// content's widget then takes the keys first and draws as focused.
    pub fn is_content_focused(&self) -> bool {
        self.content_focused
    }

    /// Gives the focus to button `index`, counted from the left, as an app
    /// that moves the focus with keys of its own does; an index past the
    /// last button changes nothing.
    pub fn set_focus(&mut self, index: usize) {
        self.focus_button(index);
    }

    /// The value of the focused button, or `None` without buttons or while
    /// the content has the focus.
    pub fn focused(&self) -> Option<&T> {
        match self.content_focused {
            true => None,
            false => self.buttons.get(self.focus).map(|button| &button.value),
        }
    }

    /// Reacts to `key`. Hand the dialog every key while it is open; while
    /// its content has the focus, only those the content's widget ignored.
    pub(crate) fn handle_key(&mut self, key: Key) -> DialogResponse<T> {
        let plain = key.mods == Mods::NONE;
        let shifted = key.mods == Mods::SHIFT;
        if self.content_focused {
            return match key.code {
                KeyCode::Esc if plain => DialogResponse::Closed,
                KeyCode::Tab if shifted => self.focus_button(self.buttons.len().saturating_sub(1)),
                KeyCode::Tab if plain => self.focus_button(0),
                KeyCode::Backspace
                | KeyCode::Char(_)
                | KeyCode::Delete
                | KeyCode::Down
                | KeyCode::End
                | KeyCode::Enter
                | KeyCode::Esc
                | KeyCode::F(_)
                | KeyCode::Home
                | KeyCode::Insert
                | KeyCode::Left
                | KeyCode::PageDown
                | KeyCode::PageUp
                | KeyCode::Right
                | KeyCode::Tab
                | KeyCode::Up => DialogResponse::Ignored,
            };
        }
        if let (KeyCode::Char(typed), true) = (key.code, plain || shifted)
            && let Some(button) = self.button_for(typed)
        {
            return DialogResponse::Activated(button.value.clone());
        }
        if plain && let Some(step) = self.scroll_step(key.code) {
            let scrolled = self.scroll_by(step);
            if !matches!(scrolled, DialogResponse::Ignored) {
                return scrolled;
            }
        }
        match key.code {
            KeyCode::Esc if plain => DialogResponse::Closed,
            KeyCode::Enter | KeyCode::Char(' ') if plain => match self.focused() {
                Some(value) => DialogResponse::Activated(value.clone()),
                None => DialogResponse::Handled,
            },
            KeyCode::Tab if shifted => self.move_focus(-1),
            KeyCode::Tab | KeyCode::Right | KeyCode::Char('l') if plain => self.move_focus(1),
            KeyCode::Left | KeyCode::Char('h') if plain => self.move_focus(-1),
            KeyCode::Backspace
            | KeyCode::Char(_)
            | KeyCode::Delete
            | KeyCode::Down
            | KeyCode::End
            | KeyCode::Enter
            | KeyCode::Esc
            | KeyCode::F(_)
            | KeyCode::Home
            | KeyCode::Insert
            | KeyCode::Left
            | KeyCode::PageDown
            | KeyCode::PageUp
            | KeyCode::Right
            | KeyCode::Tab
            | KeyCode::Up => DialogResponse::Ignored,
        }
    }

    /// Reacts to pointer `input`: a click on a button chooses it, and one
    /// on the close button closes the dialog. The dialog is modal: every
    /// pointer press is its own.
    fn handle_pointer(&mut self, input: &Input, cx: &mut EventCx<'_>) -> DialogResponse<T> {
        // The close button lights itself and asks for its own redraw; the
        // dialog still tracks the pointer for its buttons and links.
        let close = self.close.as_mut().map(|close| close.handle(input, cx));
        if close == Some(CloseButtonResponse::Pressed) {
            return DialogResponse::Closed;
        }
        match input {
            Input::PointerButton(button) if self.is_over_content(button.position) => {
                self.pointer = Some(button.position);
                if button.pressed && !self.content_focused {
                    self.content_focused = true;
                    cx.request_redraw();
                }
                DialogResponse::Ignored
            }
            Input::Wheel(wheel) if self.is_over_content(wheel.position) => DialogResponse::Ignored,
            Input::PointerButton(button)
                if button.pressed && button.button == PointerButton::Left =>
            {
                self.pointer = Some(button.position);
                cx.request_redraw();
                if let Some(target) = self.link_at_pointer() {
                    return DialogResponse::Link(target.to_owned());
                }
                match self.button_at_pointer() {
                    Some(index) => {
                        self.focus = index;
                        self.content_focused = false;
                        DialogResponse::Activated(self.buttons[index].value.clone())
                    }
                    None => DialogResponse::Handled,
                }
            }
            Input::PointerLeft => {
                if self.button_at_pointer().is_some() {
                    cx.request_redraw();
                }
                self.pointer = None;
                match self.content_rows {
                    Some(_) => DialogResponse::Ignored,
                    None => DialogResponse::Handled,
                }
            }
            Input::PointerMoved(position) => {
                let before = self.button_at_pointer();
                self.pointer = Some(*position);
                // The button under the pointer is lit: a move onto one, off
                // one, or across to another draws the dialog again.
                if self.button_at_pointer() != before {
                    cx.request_redraw();
                }
                match self.is_over_content(*position) {
                    true => DialogResponse::Ignored,
                    false => DialogResponse::Handled,
                }
            }
            Input::Wheel(wheel) => {
                let line = self.layout.as_ref().map_or(0.0, |layout| layout.line);
                let pixels = match wheel.delta {
                    WheelDelta::Lines(lines) => -lines.y * wheel_lines() * line,
                    WheelDelta::Pixels(pixels) => -pixels.y,
                };
                if matches!(self.scroll_by(pixels), DialogResponse::Handled) {
                    cx.request_redraw();
                }
                DialogResponse::Handled
            }
            Input::PointerButton(_) => DialogResponse::Handled,
            Input::KeyReleased(_)
            | Input::AppearanceChanged(_)
            | Input::CloseRequested
            | Input::FileDropped(_)
            | Input::FileHovered(_)
            | Input::FileHoverCancelled
            | Input::ImageDropped(_)
            | Input::TextDropped(_)
            | Input::FocusGained
            | Input::FocusLost
            | Input::Ime(_)
            | Input::Key(_) => DialogResponse::Ignored,
        }
    }

    /// Describes the dialog as last drawn to screen readers as `id`: a
    /// modal dialog named by its title, holding its body paragraphs (the
    /// `index`th is child `1 << 32` plus `index` of `id`) and its buttons
    /// (the `index`th is child `index`), each clickable; the focused button
    /// has the focus while the dialog does. Nothing before the first
    /// frame.
    pub fn access(&self, frame: &mut Frame, id: FocusId) {
        let Some(layout) = &self.layout else {
            return;
        };
        let mut dialog = Node::new(Role::Dialog);
        dialog.set_label(self.title.as_str());
        dialog.set_modal();
        frame.enter_access(id, layout.page, dialog);
        for (index, (paragraph, rect)) in self.body.iter().zip(&layout.paragraph_rects).enumerate()
        {
            let mut node = Node::new(Role::Paragraph);
            node.set_label(paragraph.text());
            frame.access(id.child(PARAGRAPH_NODES + index as u64), *rect, node);
        }
        for (index, (button, rect)) in self.buttons.iter().zip(&layout.buttons).enumerate() {
            let mut node = Node::new(Role::Button);
            node.set_label(button.label.as_str());
            node.add_action(Action::Click);
            frame.access(id.child(index as u64), *rect, node);
        }
        if let Some(close) = &self.close {
            close.access(frame, id.child(CLOSE_NODE));
        }
        frame.leave_access();
        // The content's widget describes itself, and its focus with it.
        if !self.content_focused {
            frame
                .access
                .set_inner_focus(id, id.child(self.focus as u64));
        }
    }

    /// Does what a screen reader's `action` on the dialog described as `id`
    /// asks: a click on a button chooses it, and one on the close button
    /// closes the dialog. Ignored for other actions and nodes.
    pub fn access_action(&mut self, id: FocusId, action: AccessAction) -> DialogResponse<T> {
        if let Some(close) = &mut self.close
            && close.access_action(id.child(CLOSE_NODE), action.clone())
                == CloseButtonResponse::Pressed
        {
            return DialogResponse::Closed;
        }
        let AccessAction::Click(target) = action else {
            return DialogResponse::Ignored;
        };
        match (0..self.buttons.len()).find(|index| id.child(*index as u64) == target) {
            Some(index) => {
                self.focus = index;
                self.content_focused = false;
                DialogResponse::Activated(self.buttons[index].value.clone())
            }
            None => DialogResponse::Ignored,
        }
    }

    /// The heading as drawn: the title in bold at [`POPUP_TITLE_SCALE`], led by
    /// room for the severity's icon, wrapping when it is long, on a line of
    /// text `line` logical pixels tall.
    fn heading(&self, line: f32, theme: &Theme) -> Paragraph {
        let size = TextSize::Scale(POPUP_TITLE_SCALE);
        let mut heading = Paragraph::new();
        if self.severity.is_some() {
            let side = line * POPUP_TITLE_SCALE * SEVERITY_SHARE;
            let room = InlineBox::new(side, side).with_baseline(side * SEVERITY_ASCENT);
            heading = heading
                .with_box(room)
                .with(Span::new(SEVERITY_GAP, TITLE_COLOR).size(size));
        }
        let title = Span::new(self.title.as_str(), TITLE_COLOR)
            .emphasized(theme.emphasis)
            .size(size);
        heading.with(title)
    }

    /// Draws button `index` in `rect`: a destructive one filled with the
    /// danger color, the primary one with the accent, the focused one
    /// outlined.
    fn draw_button(&self, frame: &mut Frame, index: usize, rect: Rect, theme: &Theme) {
        let button = &self.buttons[index];
        let variant = match (button.danger, button.primary) {
            (true, _) => ButtonVariant::Danger,
            (false, true) => ButtonVariant::Primary,
            (false, false) => ButtonVariant::Default,
        };
        let face = ButtonFace {
            active: false,
            compact: false,
            enabled: true,
            focus_ring: !self.content_focused && index == self.focus,
            hover: match self.button_at_pointer() == Some(index) {
                true => 1.0,
                false => 0.0,
            },
            icon: None,
            label: &button.label,
            neutral_icon: false,
            pressed: false,
            shortcut: button.shortcut,
            tone: None,
            variant,
        };
        face.draw(frame, rect, theme);
    }

    /// Moves the focus `delta` buttons, wrapping, or onto the content from
    /// the last button forward or the first back, in a dialog with content.
    fn move_focus(&mut self, delta: isize) -> DialogResponse<T> {
        let count = self.buttons.len();
        if count == 0 {
            return DialogResponse::Handled;
        }
        let next = self.focus as isize + delta;
        if self.content_rows.is_some() && !(0..count as isize).contains(&next) {
            self.content_focused = true;
            return DialogResponse::Handled;
        }
        self.focus = next.rem_euclid(count as isize) as usize;
        DialogResponse::Handled
    }

    /// Gives the focus to button `index` from the content, or keeps it on
    /// the content in a dialog with no buttons.
    fn focus_button(&mut self, index: usize) -> DialogResponse<T> {
        if index < self.buttons.len() {
            self.focus = index;
            self.content_focused = false;
        }
        DialogResponse::Handled
    }

    /// Whether `point` is over the room kept for the content, as last drawn.
    fn is_over_content(&self, point: Point) -> bool {
        self.content_rect().is_some_and(|rect| rect.contains(point))
    }

    /// The target of the body link under the pointer, as last drawn.
    fn link_at_pointer(&self) -> Option<&str> {
        let point = self.pointer?;
        let layout = self.layout.as_ref()?;
        if layout.body.is_some_and(|body| !body.contains(point)) {
            return None;
        }
        layout
            .paragraphs
            .iter()
            .find_map(|paragraph| paragraph.link_at(point))
    }

    /// Scrolls a body taller than the window by `pixels`, toward its end
    /// for a positive count. Handled when the body scrolls, scrolled to its
    /// end or not; ignored while it shows whole.
    fn scroll_by(&mut self, pixels: f32) -> DialogResponse<T> {
        let Some(max) = self.layout.as_ref().map(|layout| layout.scroll_max) else {
            return DialogResponse::Ignored;
        };
        if max <= 0.0 {
            return DialogResponse::Ignored;
        }
        self.scroll = (self.scroll + pixels).clamp(0.0, max);
        DialogResponse::Handled
    }

    /// How wide the dialog is drawn over `window`: its width, short of
    /// the window's `margin` on each side, and never narrower than `least`,
    /// what its buttons need, nor wider than the window.
    fn width_in(&self, window: Rect, margin: f32, least: f32, measure: &MeasureCx) -> f32 {
        let room = window.width - 2.0 * margin;
        let unit = TextUnit {
            across: measure.label_space,
            down: measure.label_line,
        };
        let asked = match self.width.length(true, unit, measure.scale_factor) {
            Length::Fixed(pixels) => pixels,
            Length::Percent(share) => share * window.width,
            Length::Auto | Length::Flex(_) => room,
        };
        asked
            .min(room)
            .max(least)
            .min(window.width)
            .max(0.0)
            .floor()
    }

    /// The step the key `code` scrolls a body taller than the window by,
    /// as `(line, page)` steps it takes; `None` for any other key.
    fn scroll_step(&self, code: KeyCode) -> Option<f32> {
        let layout = self.layout.as_ref()?;
        let page = layout
            .body
            .map_or(0.0, |body| body.height - layout.line)
            .max(layout.line);
        match code {
            KeyCode::Up => Some(-layout.line),
            KeyCode::Down => Some(layout.line),
            KeyCode::PageUp => Some(-page),
            KeyCode::PageDown => Some(page),
            KeyCode::Home => Some(-layout.scroll_max),
            KeyCode::End => Some(layout.scroll_max),
            _ => None,
        }
    }

    /// The button whose shortcut is `typed`, matched without regard to
    /// case.
    fn button_for(&self, typed: char) -> Option<&DialogButton<T>> {
        let lower = |ch: char| ch.to_lowercase().next().unwrap_or(ch);
        self.buttons
            .iter()
            .find(|button| button.shortcut.map(lower) == Some(lower(typed)))
            .or_else(|| {
                self.buttons
                    .iter()
                    .find(|button| button.alias.map(lower) == Some(lower(typed)))
            })
    }

    /// The button under the pointer, as last drawn.
    fn button_at_pointer(&self) -> Option<usize> {
        let point = self.pointer?;
        self.layout
            .as_ref()?
            .buttons
            .iter()
            .position(|rect| rect.contains(point))
    }
}

impl<T: Clone> Widget for Dialog<T> {
    type Output = Rect;
    type Response = DialogResponse<T>;

    /// Reacts to `input`: keys as the module documentation lists, and a
    /// click on a button choosing it. The dialog is modal: every pointer
    /// press is its own. Asks for a redraw whenever it used the input.
    fn handle(&mut self, input: &Input, cx: &mut EventCx<'_>) -> DialogResponse<T> {
        let response = match input {
            // `C-g` closes it as Esc does, for an app taking the Emacs keys.
            Input::Key(key)
                if cx.key_scheme().emacs && *key == Key::new(KeyCode::Char('g'), Mods::CTRL) =>
            {
                DialogResponse::Closed
            }
            Input::Key(key) => self.handle_key(*key),
            Input::KeyReleased(_)
            | Input::AppearanceChanged(_)
            | Input::CloseRequested
            | Input::FileDropped(_)
            | Input::FileHovered(_)
            | Input::FileHoverCancelled
            | Input::ImageDropped(_)
            | Input::TextDropped(_)
            | Input::FocusGained
            | Input::FocusLost
            | Input::Ime(_)
            | Input::PointerButton(_)
            | Input::PointerLeft
            | Input::PointerMoved(_)
            | Input::Wheel(_) => return self.handle_pointer(input, cx),
        };
        if !matches!(response, DialogResponse::Ignored) {
            cx.request_redraw();
        }
        response
    }

    /// Draws the dialog centered in `area` in the frame's overlay, over a
    /// dimmed backdrop across `area`, and returns where the dialog itself was drawn (for a
    /// [`FocusTree`](crate::FocusTree) trap).
    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) -> Rect {
        let metrics = frame.cell_metrics();
        let scale_factor = frame.scale_factor();
        let window = area;
        let (space, row) = (label_space(frame, theme), metrics.height);
        let inset = Popup::inset(&theme.shape, scale_factor);
        let margin = WINDOW_MARGIN_SPACES * space;
        let measure = MeasureCx::new(frame, theme);
        let padding = (PADDING_SPACES * space).round() + inset;
        let button_widths: Vec<f32> = self
            .buttons
            .iter()
            .map(|button| {
                let padding = 2.0 * BUTTON_PADDING_SPACES * space;
                (label_width(frame, theme, &button.label) + padding)
                    .max(BUTTON_MIN_SPACES * space)
                    .ceil()
            })
            .collect();
        let gaps = button_widths.len().saturating_sub(1) as f32 * space;
        let least = button_widths.iter().sum::<f32>() + gaps + 2.0 * padding;
        let width = self.width_in(window, margin, least, &measure);
        let button_height = measure.control_height(ControlSize::Regular);
        let buttons = button_widths
            .iter()
            .enumerate()
            .map(|(index, &width)| {
                let style = Style::new()
                    .with_width(Length::Fixed(width))
                    .with_height(Length::Fixed(button_height));
                Element::leaf(style).with_key(Part::Button(index))
            })
            .collect();
        let line = |rows: f32| Style::new().with_height(Length::Fixed(rows * row));
        let content = self
            .content_rows
            .map(|room| match room {
                Room::Field => {
                    Style::new().with_height(Length::Fixed(framed_height(row, scale_factor)))
                }
                Room::Rows(rows) => line(rows as f32),
            })
            .map(|style| Element::leaf(style).with_key(Part::Content));
        let line = measure.label_line / scale_factor as f32;
        let heading = self.heading(line, theme);
        // The close button is as tall as a button, and the title wraps
        // short of it and a space beside it.
        let close_side = self.close.as_ref().map(|_| button_height);
        let title_style = match close_side {
            Some(side) => Style::new().with_margin(Edges {
                right: side + space,
                ..Edges::default()
            }),
            None => Style::new(),
        };
        let (page, title, paragraphs, button_rects, content_rect, viewport, cut) = {
            let measurer: &Frame = frame;
            let heading = &heading;
            let measure_heading = move |width| measurer.measure_paragraph(heading, width);
            let body = self
                .body
                .iter()
                .enumerate()
                .map(|(index, paragraph)| {
                    let measure = move |width| measurer.measure_paragraph(paragraph, width);
                    Element::measured(Style::new(), measure).with_key(Part::Paragraph(index))
                })
                .collect::<Vec<_>>();
            let tree = Element::column(
                Style::new()
                    .with_width(Length::Fixed(width))
                    .with_padding(Edges::all(padding))
                    .with_gap(BUTTONS_GAP_ROWS * row),
                [Element::column(
                    Style::new().with_gap(TEXT_GAP_ROWS * row),
                    [Element::measured(title_style, measure_heading).with_key(Part::Title)]
                        .into_iter()
                        .chain(body)
                        .collect(),
                )]
                .into_iter()
                .chain(content)
                .chain([Element::row(
                    Style::new()
                        .with_justify(Justify::End)
                        .with_align(Align::Center)
                        .with_gap(space),
                    buttons,
                )])
                .collect(),
            )
            .with_key(Part::Page);
            let probe = tree.compute(window);
            let size = probe.rect(&Part::Page).unwrap_or_default();
            let x = (window.x + (window.width - size.width) / 2.0).round();
            let layout = tree.compute(Rect::new(x, window.y, size.width, window.height));
            let rect = |part| layout.rect(&part).unwrap_or_default();
            let mut paragraphs: Vec<Rect> = (0..self.body.len())
                .map(|index| rect(Part::Paragraph(index)))
                .collect();
            // A body taller than the window leaves it room for scrolls
            // under the title, the buttons kept in sight below it.
            let body = paragraphs
                .first()
                .zip(paragraphs.last())
                .map(|(first, last)| (first.y, last.y + last.height - first.y));
            let room = (window.height - 2.0 * margin).max(0.0);
            // Content gives up whole rows first, staying on the cell grid.
            let shrink = match self.content_rows {
                Some(Room::Rows(rows)) => {
                    let spare = (rows as f32 - MIN_CONTENT_ROWS).max(0.0);
                    ((size.height - room).max(0.0) / row).ceil().min(spare) * row
                }
                Some(Room::Field) | None => 0.0,
            };
            let height_wanted = size.height - shrink;
            let cut = match body {
                Some((_, height)) => (height_wanted - room)
                    .max(0.0)
                    .min((height - MIN_BODY_LINES * measure.label_line).max(0.0)),
                None => 0.0,
            };
            let page_height = height_wanted - cut;
            let y = (window.y + (window.height - page_height).max(0.0) / 2.0).round();
            let down = y - window.y;
            self.scroll = self.scroll.clamp(0.0, cut);
            let viewport = body
                .filter(|_| cut > 0.0)
                .map(|(top, height)| Rect::new(x, top + down, size.width, height - cut));
            for paragraph in &mut paragraphs {
                paragraph.y += down - self.scroll;
            }
            let below = |part| {
                let at = rect(part);
                Rect::new(at.x, at.y + down - cut, at.width, at.height)
            };
            let buttons: Vec<Rect> = (0..self.buttons.len())
                .map(|index| {
                    let button = below(Part::Button(index));
                    Rect::new(button.x, button.y - shrink, button.width, button.height)
                })
                .collect();
            let content = self.content_rows.map(|_| {
                let content = below(Part::Content);
                let height = content.height - shrink;
                Rect::new(content.x, content.y, content.width, height)
            });
            let title = rect(Part::Title);
            let page = Rect::new(x, y, size.width, page_height);
            let title = Rect::new(title.x, title.y + down, title.width, title.height);
            (page, title, paragraphs, buttons, content, viewport, cut)
        };
        // At the right of the content, centred on the title's first line.
        let close_rect = close_side.map(|side| {
            let first_line = frame.measure_paragraph(&heading, f32::INFINITY);
            Rect::new(
                page.x + page.width - padding - side,
                (title.y + (first_line - side) / 2.0).round(),
                side,
                side,
            )
        });
        draw_backdrop(frame, window, theme);
        let open = Popup::with_rect(page).open(frame, theme);
        let mut drawn = Vec::with_capacity(self.body.len());
        frame.overlay(|frame| {
            let placed = frame.draw_paragraph(&heading, title, theme);
            if let (Some(severity), [room, ..]) = (self.severity, placed.inline_boxes()) {
                let icon = Icon::of_severity(severity);
                frame.draw_own_icon(icon, *room, severity.color(theme));
            }
            let body = self.body.iter().zip(&paragraphs);
            match viewport {
                Some(viewport) => frame.clipped(viewport, |frame| {
                    for (paragraph, rect) in body {
                        drawn.push(frame.draw_paragraph(paragraph, *rect, theme));
                    }
                }),
                None => {
                    for (paragraph, rect) in body {
                        drawn.push(frame.draw_paragraph(paragraph, *rect, theme));
                    }
                }
            }
            for (index, rect) in button_rects.iter().enumerate() {
                self.draw_button(frame, index, *rect, theme);
            }
            if let (Some(close), Some(rect)) = (&mut self.close, close_rect) {
                close.draw(frame, rect, theme);
            }
        });
        frame.close_box(open);
        self.layout = Some(DialogLayout {
            body: viewport,
            buttons: button_rects,
            content: content_rect,
            line: measure.label_line,
            page,
            paragraph_rects: paragraphs,
            paragraphs: drawn,
            scroll_max: cut,
        });
        page
    }
}

impl<T> Response for DialogResponse<T> {
    fn is_ignored(&self) -> bool {
        matches!(self, Self::Ignored)
    }
}

// ========================================================================
// DialogButton Implementations
// ========================================================================

impl<T> DialogButton<T> {
    /// A button saying `label` that hands back `value`.
    pub fn new(value: T, label: impl Into<String>) -> Self {
        Self {
            alias: None,
            danger: false,
            label: label.into(),
            primary: false,
            shortcut: None,
            value,
        }
    }

    /// This button chosen by typing `letter` too, unshown: a second
    /// shortcut, as every confirmation's `y` and `n` are.
    pub fn with_alias(self, letter: char) -> Self {
        Self {
            alias: Some(letter),
            ..self
        }
    }

    /// This button as the answer the dialog proposes, which destroys
    /// something: drawn in the danger color, focused when the dialog opens.
    pub fn danger(self) -> Self {
        Self {
            danger: true,
            ..self.primary()
        }
    }

    /// This button chosen by typing `letter` too, while a button of the
    /// dialog has the focus; the letter is underlined in the label where
    /// the label has it.
    pub fn with_shortcut(self, letter: char) -> Self {
        Self {
            shortcut: Some(letter),
            ..self
        }
    }

    /// This button as the answer the dialog proposes: drawn in the accent,
    /// focused when the dialog opens.
    pub fn primary(self) -> Self {
        Self {
            primary: true,
            ..self
        }
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::access::{Focusable, find_node, node_id};
    use crate::app::offscreen;
    use crate::base::color::Rgba;
    use crate::base::key::parse_key;
    use crate::input::event::ButtonInput;
    use crate::testing::TestWindow;

    fn dialog() -> Dialog<&'static str> {
        Dialog::new(
            "Unsaved changes",
            vec![Paragraph::plain(
                "Save notes.txt before closing?",
                ThemeToken::Foreground.into(),
            )],
        )
        .with_button(DialogButton::new("discard", "Don't Save"))
        .with_button(DialogButton::new("cancel", "Cancel"))
        .with_button(DialogButton::new("save", "Save").primary())
    }

    #[test]
    fn test_c_g_closes_a_dialog_only_for_an_app_taking_the_emacs_keys() {
        let key = Input::Key(parse_key("C-g").expect("a valid key"));
        let mut emacs = TestWindow::keyboard_first(800, 600);
        assert!(matches!(
            dialog().handle(&key, &mut emacs.cx()),
            DialogResponse::Closed
        ));
        let mut plain = TestWindow::new(800, 600);
        assert!(!matches!(
            dialog().handle(&key, &mut plain.cx()),
            DialogResponse::Closed
        ));
    }

    fn press(dialog: &mut Dialog<&'static str>, spec: &str) -> DialogResponse<&'static str> {
        dialog.handle_key(parse_key(spec).expect("a valid key"))
    }

    #[test]
    fn test_a_confirmation_focuses_its_yes_and_answers_to_its_letters_and_y_and_n() {
        let asked = Confirmation::destructive("Discard Changes?", "Lost for good.", "Discard");
        let mut dialog = Dialog::confirm(&asked, "yes", "no");
        assert_eq!(dialog.focused(), Some(&"yes"));
        assert_eq!(dialog.severity, Some(Severity::Warning), "it warns");
        assert!(dialog.buttons[0].danger, "its yes in the danger color");
        for (key, answer) in [("d", "yes"), ("y", "yes"), ("c", "no"), ("n", "no")] {
            assert_eq!(
                press(&mut dialog, key),
                DialogResponse::Activated(answer),
                "{key}"
            );
        }
        let safe = Dialog::confirm(&Confirmation::new("Rename?", "", "Rename"), 1, 0);
        assert_eq!(safe.severity, None, "a safe one only asks");
        assert!(!safe.buttons[0].danger && safe.buttons[0].primary);
    }

    #[test]
    fn test_the_primary_button_starts_focused_and_tab_wraps_both_ways() {
        let mut dialog = dialog();
        assert_eq!(dialog.focused(), Some(&"save"));
        press(&mut dialog, "<tab>");
        assert_eq!(dialog.focused(), Some(&"discard"), "wrapped forward");
        press(&mut dialog, "S-<tab>");
        press(&mut dialog, "h");
        assert_eq!(dialog.focused(), Some(&"cancel"));
        assert_eq!(
            press(&mut dialog, "<cr>"),
            DialogResponse::Activated("cancel")
        );
        assert_eq!(press(&mut dialog, "<esc>"), DialogResponse::Closed);
        assert_eq!(press(&mut dialog, "x"), DialogResponse::Ignored);
    }

    #[test]
    fn test_the_dialog_is_centered_with_its_buttons_right_aligned_and_lit() {
        let theme = Theme::dark();
        let mut dialog = dialog();
        press(&mut dialog, "<tab>");
        let (width, height) = (800, 400);
        let Some(snapshot) = offscreen::render(width, height, |frame| {
            frame.clear(Rgba::from(theme.background));
            let bounds = frame.bounds();
            dialog.draw(frame, bounds, &theme);
        }) else {
            return;
        };
        let buttons = dialog.layout.as_ref().expect("drawn").buttons.clone();
        let [discard, cancel, save] = [buttons[0], buttons[1], buttons[2]];
        assert!(discard.x < cancel.x && cancel.x < save.x, "left to right");
        let space = label_space(&offscreen::plain_frame(width, height), &theme);
        let page_right = (width as f32 + WIDTH_SPACES * space) / 2.0;
        let padding = (PADDING_SPACES + 1.0) * space;
        assert!(save.x + save.width <= page_right && save.x + save.width > page_right - padding);
        snapshot.assert_pixel(
            save.x + 4.0,
            save.y + save.height / 2.0,
            theme.accent,
            "primary",
        );
        let middle = discard.y + discard.height / 2.0;
        snapshot.assert_pixel(discard.x, middle, theme.accent, "the focus ring");
        snapshot.assert_pixel(discard.x + 4.0, middle, theme.control, "inside the ring");
        snapshot.assert_pixel(
            cancel.x + 4.0,
            cancel.y + 4.0,
            theme.control,
            "a plain button",
        );
        snapshot.assert_pixel(
            cancel.x + 1.0,
            cancel.y + cancel.height / 2.0,
            theme.control,
            "no ring",
        );
    }

    /// The page `dialog` is drawn as over a window `width` by `height`;
    /// `None` where no GPU renders offscreen.
    fn drawn_page(dialog: &mut Dialog<&'static str>, width: u32, height: u32) -> Option<Rect> {
        let theme = Theme::dark();
        offscreen::render(width, height, |frame| {
            let bounds = frame.bounds();
            dialog.draw(frame, bounds, &theme);
        })?;
        dialog.layout.as_ref().map(|layout| layout.page)
    }

    #[test]
    fn test_a_dialog_is_as_wide_as_asked_within_the_window() {
        let theme = Theme::dark();
        let frame = offscreen::plain_frame(1200, 400);
        let (space, scale) = (label_space(&frame, &theme), frame.scale_factor() as f32);
        let width = |dialog: Dialog<&'static str>, window: u32| {
            drawn_page(&mut dialog.clone(), window, 400).map(|page| page.width)
        };
        let Some(question) = width(dialog(), 1200) else {
            return;
        };
        assert!(
            (question - WIDTH_SPACES * space).abs() <= 1.0,
            "the default"
        );
        let text = width(dialog().with_width(Extent::Text(72.0)), 1200).expect("drawn");
        assert!((text - 72.0 * space).abs() <= 1.0);
        let px = width(dialog().with_width(Extent::Px(500.0)), 1200).expect("drawn");
        assert!((px - 500.0 * scale).abs() <= 1.0, "logical pixels, scaled");
        let half = width(dialog().with_width(Extent::Fraction(0.5)), 1200).expect("drawn");
        assert!((half - 600.0).abs() <= 1.0, "a share of the area");
        let auto = width(dialog().with_width(Extent::Auto), 400).expect("drawn");
        assert!(
            auto <= 400.0 - 2.0 * WINDOW_MARGIN_SPACES * space + 1.0,
            "in the margins"
        );
    }

    #[test]
    fn test_no_width_draws_the_dialog_narrower_than_its_buttons() {
        for asked in [Extent::Hairline, Extent::Fraction(0.0), Extent::Text(-5.0)] {
            let mut shown = dialog().with_width(asked);
            let Some(page) = drawn_page(&mut shown, 1200, 400) else {
                return;
            };
            let layout = shown.layout.as_ref().expect("drawn");
            for button in &layout.buttons {
                assert!(
                    button.x >= page.x && button.x + button.width <= page.x + page.width,
                    "{asked:?}: every button inside the dialog"
                );
            }
        }
    }

    #[test]
    fn test_a_body_taller_than_the_window_scrolls_with_its_buttons_in_sight() {
        let lines: Vec<Paragraph> = (0..80)
            .map(|line| Paragraph::plain(format!("line {line}"), ThemeToken::Foreground.into()))
            .collect();
        let mut tall =
            Dialog::new("Build failed", lines).with_button(DialogButton::new("ok", "OK").primary());
        let Some(page) = drawn_page(&mut tall, 800, 400) else {
            return;
        };
        assert!(
            page.y >= 0.0 && page.y + page.height <= 400.0,
            "in the window"
        );
        let layout = tall.layout.clone().expect("drawn");
        let ok = layout.buttons[0];
        assert!(ok.y + ok.height <= page.y + page.height, "OK in sight");
        let body = layout.body.expect("the body scrolls");
        assert!(layout.scroll_max > 0.0);

        assert_eq!(press(&mut tall, "<down>"), DialogResponse::Handled);
        assert!((tall.scroll - layout.line).abs() < 0.5, "a line down");
        press(&mut tall, "<end>");
        assert_eq!(tall.scroll, layout.scroll_max, "to the end");
        press(&mut tall, "<pagedown>");
        assert_eq!(tall.scroll, layout.scroll_max, "never past it");
        press(&mut tall, "<home>");
        assert_eq!(tall.scroll, 0.0);
        assert_eq!(press(&mut tall, "<cr>"), DialogResponse::Activated("ok"));
        assert!(body.height >= MIN_BODY_LINES * layout.line - 0.5);

        let mut short = dialog();
        drawn_page(&mut short, 800, 400).expect("drawn");
        assert!(
            short.layout.as_ref().expect("drawn").body.is_none(),
            "whole"
        );
        assert_eq!(press(&mut short, "<down>"), DialogResponse::Ignored);
    }

    #[test]
    fn test_a_shortcut_letter_chooses_its_button_in_either_case() {
        let mut dialog = Dialog::new("Replace?", Vec::new())
            .with_button(DialogButton::new("yes", "Yes").with_shortcut('y').primary())
            .with_button(DialogButton::new("no", "No").with_shortcut('n'));
        assert_eq!(press(&mut dialog, "n"), DialogResponse::Activated("no"));
        assert_eq!(press(&mut dialog, "Y"), DialogResponse::Activated("yes"));
        assert_eq!(
            press(&mut dialog, "x"),
            DialogResponse::Ignored,
            "no button's"
        );
    }

    #[test]
    fn test_the_focus_set_by_the_app_is_the_button_enter_chooses() {
        let mut dialog = dialog();
        dialog.set_focus(1);
        assert_eq!(
            press(&mut dialog, "<cr>"),
            DialogResponse::Activated("cancel")
        );
        dialog.set_focus(9);
        assert_eq!(
            dialog.focused(),
            Some(&"cancel"),
            "past the last changes nothing"
        );
    }

    #[test]
    fn test_a_letter_typed_into_the_content_is_no_shortcut() {
        let mut dialog = Dialog::new("Name?", Vec::new())
            .with_content(1)
            .with_button(DialogButton::new("ok", "OK").with_shortcut('o').primary());
        assert_eq!(
            press(&mut dialog, "o"),
            DialogResponse::Ignored,
            "the field's"
        );
    }

    #[test]
    fn test_the_button_under_the_pointer_is_lit() {
        let theme = Theme::dark();
        let mut dialog = dialog();
        let (width, height) = (800, 400);
        let draw = |dialog: &mut Dialog<&'static str>| {
            offscreen::render(width, height, |frame| {
                frame.clear(Rgba::from(theme.background));
                let bounds = frame.bounds();
                dialog.draw(frame, bounds, &theme);
            })
        };
        let Some(rest) = draw(&mut dialog) else {
            return;
        };
        let cancel = dialog.layout.as_ref().expect("drawn").buttons[1];
        let inside = (cancel.x + 4.0, cancel.y + 4.0);
        dialog.pointer = Some(Point::new(cancel.x + 2.0, cancel.y + 2.0));
        let Some(lit) = draw(&mut dialog) else {
            return;
        };
        assert_ne!(
            lit.pixel(inside.0, inside.1),
            rest.pixel(inside.0, inside.1),
            "lit under the pointer"
        );
    }

    #[test]
    fn test_the_dialog_describes_its_text_and_buttons_and_its_focused_button_has_focus() {
        let id = FocusId::new("dialog");
        let mut dialog = dialog();
        let mut frame = offscreen::plain_frame(800, 600);
        let bounds = frame.bounds();
        let rect = dialog.draw(&mut frame, bounds, &Theme::dark());
        dialog.access(&mut frame, id);
        let focusable = Focusable {
            id,
            parent: None,
            rect,
        };
        frame.access.set_focus(vec![focusable], Some(id));
        let update = frame.access.tree_update("t");
        let node = |id| find_node(&update, id).expect("described");
        let page = node(id);
        assert_eq!(
            (page.role(), page.label(), page.is_modal()),
            (Role::Dialog, Some("Unsaved changes"), true)
        );
        let body = node(id.child(PARAGRAPH_NODES));
        assert_eq!(body.label(), Some("Save notes.txt before closing?"));
        assert_eq!(node(id.child(0)).label(), Some("Don't Save"));
        assert_eq!(update.focus, node_id(id.child(2)), "the primary button");
        assert_eq!(
            dialog.access_action(id, AccessAction::Click(id.child(1))),
            DialogResponse::Activated("cancel")
        );
        assert_eq!(
            dialog.access_action(id, AccessAction::Click(id.child(PARAGRAPH_NODES))),
            DialogResponse::Ignored,
            "a paragraph is no button"
        );
    }

    #[test]
    fn test_the_close_button_lines_up_with_the_buttons_and_closes_as_esc_does() {
        let mut window = TestWindow::new(800, 600);
        let mut plain = dialog();
        let mut dialog = dialog().with_close_button();
        let mut frame = window.frame();
        let bounds = frame.bounds();
        plain.draw(&mut frame, bounds, &Theme::dark());
        dialog.draw(&mut frame, bounds, &Theme::dark());
        assert_eq!(plain.close_rect(), None, "only where asked for");
        let close = dialog.close_rect().expect("drawn");
        let layout = dialog.layout.as_ref().expect("drawn");
        let save = layout.buttons[2];
        assert!(
            (close.x + close.width - (save.x + save.width)).abs() < 1.0,
            "its right edge on the buttons': {close:?} {save:?}"
        );
        assert!(
            close.y >= layout.page.y && close.y + close.height <= layout.paragraph_rects[0].y,
            "beside the title, above the body: {close:?}"
        );
        let middle = Point::new(close.x + close.width / 2.0, close.y + close.height / 2.0);
        assert_eq!(
            window.feed(&mut dialog, &Input::PointerMoved(middle)),
            DialogResponse::Handled
        );
        assert!(window.take_redraw(), "lit under the pointer");
        let press = ButtonInput::press(PointerButton::Left, middle);
        assert_eq!(
            window.feed(&mut dialog, &Input::PointerButton(press)),
            DialogResponse::Closed
        );
    }

    #[test]
    fn test_the_close_button_is_described_and_a_screen_reader_s_click_closes() {
        let id = FocusId::new("dialog");
        let mut dialog = dialog().with_close_button();
        let mut frame = offscreen::plain_frame(800, 600);
        let bounds = frame.bounds();
        dialog.draw(&mut frame, bounds, &Theme::dark());
        dialog.access(&mut frame, id);
        let update = frame.access.tree_update("t");
        let close = find_node(&update, id.child(CLOSE_NODE)).expect("described");
        assert_eq!((close.role(), close.label()), (Role::Button, Some("Close")));
        assert_eq!(
            dialog.access_action(id, AccessAction::Click(id.child(CLOSE_NODE))),
            DialogResponse::Closed
        );
    }

    /// A dialog with five rows of content above a Close and a primary Add
    /// button.
    fn with_content() -> Dialog<&'static str> {
        Dialog::new("Dictionaries", Vec::new())
            .with_content(5)
            .with_button(DialogButton::new("close", "Close"))
            .with_button(DialogButton::new("add", "Add").primary())
    }

    #[test]
    fn test_content_starts_focused_leaves_its_keys_alone_and_tab_steps_through_the_buttons() {
        let mut dialog = with_content();
        assert!(dialog.is_content_focused());
        assert_eq!(dialog.focused(), None, "no button while the content is");
        for spec in ["<cr>", "<space>", "l", "j", "<down>"] {
            assert_eq!(press(&mut dialog, spec), DialogResponse::Ignored, "{spec}");
        }
        assert!(dialog.is_content_focused());
        press(&mut dialog, "<tab>");
        assert_eq!(dialog.focused(), Some(&"close"), "the first button");
        press(&mut dialog, "<tab>");
        assert_eq!(press(&mut dialog, "<cr>"), DialogResponse::Activated("add"));
        press(&mut dialog, "<tab>");
        assert!(dialog.is_content_focused(), "past the last button");
        press(&mut dialog, "S-<tab>");
        assert_eq!(dialog.focused(), Some(&"add"), "back to the last button");
        press(&mut dialog, "S-<tab>");
        press(&mut dialog, "S-<tab>");
        assert!(dialog.is_content_focused(), "before the first button");
        assert_eq!(press(&mut dialog, "<esc>"), DialogResponse::Closed);
    }

    #[test]
    fn test_the_content_room_sits_between_body_and_buttons_and_its_pointer_is_the_app_s() {
        let mut window = TestWindow::new(800, 600);
        let mut plain = dialog();
        plain.draw(
            &mut window.frame(),
            Rect::new(0.0, 0.0, 800.0, 600.0),
            &Theme::dark(),
        );
        assert_eq!(plain.content_rect(), None, "no content, no room");
        let mut dialog = with_content();
        press(&mut dialog, "<tab>");
        let mut frame = window.frame();
        let bounds = frame.bounds();
        let page = dialog.draw(&mut frame, bounds, &Theme::dark());
        let content = dialog.content_rect().expect("room for the content");
        let metrics = frame.cell_metrics();
        assert_eq!(content.height, 5.0 * metrics.height, "five rows");
        let buttons = dialog.layout.as_ref().expect("drawn").buttons.clone();
        assert!(
            content.y + content.height <= buttons[0].y,
            "above the buttons"
        );
        assert!(
            page.contains(Point::new(content.x, content.y)),
            "inside the box"
        );
        let inside = Point::new(content.x + 4.0, content.y + 4.0);
        let press_at = |point| Input::PointerButton(ButtonInput::press(PointerButton::Left, point));
        assert_eq!(
            window.feed(&mut dialog, &press_at(inside)),
            DialogResponse::Ignored,
            "the content's widget takes it"
        );
        assert!(dialog.is_content_focused(), "and the focus with it");
        let add = Point::new(buttons[1].x + 2.0, buttons[1].y + 2.0);
        assert_eq!(
            window.feed(&mut dialog, &press_at(add)),
            DialogResponse::Activated("add")
        );
        assert!(!dialog.is_content_focused());
    }

    #[test]
    fn test_a_short_window_cuts_the_content_by_whole_rows_before_the_body_scrolls() {
        let window = TestWindow::new(800, 400);
        let mut frame = window.frame();
        let bounds = frame.bounds();
        let row = frame.cell_metrics().height;
        let mut dialog = dialog().with_content(40);
        let page = dialog.draw(&mut frame, bounds, &Theme::dark());
        let content = dialog.content_rect().expect("room");
        let rows = content.height / row;
        assert!((5.0..40.0).contains(&rows) && rows.fract() < 0.01, "{rows}");
        assert!(page.y >= 0.0 && page.y + page.height <= bounds.height);
        let layout = dialog.layout.as_ref().expect("drawn");
        assert_eq!(layout.scroll_max, 0.0, "the body shows whole");
        let button = layout.buttons[0];
        assert!(content.y + content.height < button.y);
        assert!(button.y + button.height < page.y + page.height);
    }

    #[test]
    fn test_one_handle_takes_keys_and_clicks_and_asks_a_redraw_only_for_what_it_used() {
        let mut window = TestWindow::new(800, 600);
        let mut dialog = dialog();
        let key = |spec| Input::Key(parse_key(spec).expect("a valid key"));
        assert_eq!(window.feed(&mut dialog, &key("x")), DialogResponse::Ignored);
        assert!(!window.take_redraw(), "nothing changed");
        assert_eq!(
            window.feed(&mut dialog, &key("<tab>")),
            DialogResponse::Handled
        );
        assert!(window.take_redraw());
        let mut frame = window.frame();
        let rect = dialog.draw(
            &mut frame,
            Rect::new(0.0, 0.0, 800.0, 600.0),
            &Theme::dark(),
        );
        let outside = ButtonInput::press(PointerButton::Left, Point::new(rect.x - 5.0, 5.0));
        let response = window.feed(&mut dialog, &Input::PointerButton(outside));
        assert_eq!(
            response,
            DialogResponse::Handled,
            "modal: the press is its own"
        );
        assert_eq!(
            window.feed(&mut dialog, &key("<cr>")),
            DialogResponse::Activated("discard")
        );
    }
}
