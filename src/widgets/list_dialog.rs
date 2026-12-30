//! [`ListDialog`]: a [`Dialog`] holding a list of the app's rows, with a
//! text field over it to add to them and a line under it saying what came
//! of that, each where the app asks for it. It places the parts, shrinks
//! the list in a short window, and hands each input to the part it is for.
//!
//! Lend it the rows ([`ListDialog::lend`]) to draw it and to hand it every
//! input while it is open. The list and the field share one place in the
//! Tab order, before the buttons. While they have the keyboard:
//!
//! - with no field, the list takes the keys as [`List`] does;
//! - with a field, what is typed goes in the field, and Up, Down, Page Up,
//!   and Page Down (Ctrl+N and Ctrl+P too, for an app taking the Emacs
//!   keys) move in the list. Enter submits the text
//!   ([`ListDialogResponse::Submitted`]), or activates the row under the
//!   cursor when nothing is typed ([`ListDialogResponse::Activated`]).
//!
//! The rest are the dialog's: Tab and Shift+Tab go to the buttons and back,
//! and Esc closes it. A key with a meaning of the app's, such as Delete for
//! the row under the cursor, is the app's to take first, while
//! [`ListDialog::is_content_focused`].

use std::time::Instant;

use super::super::app::access::AccessAction;
use super::super::app::context::EventCx;
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::widget::{Lent, Response, Widget};
use super::super::base::cursor::CursorIcon;
use super::super::base::geometry::{Point, Rect};
use super::super::base::key::{Key, KeyCode, Mods};
use super::super::base::styled::StyledText;
use super::super::base::theme::{Theme, ThemeToken};
use super::super::input::event::Input;
use super::super::render::icon::logical;
use super::dialog::{Dialog, DialogResponse};
use super::label::draw_styled_label;
use super::list_view::{List, ListResponse, ListSource};
use super::text_field::{TextField, TextFieldResponse, draw_frame, framed_height};

// ========================================================================
// Constants
// ========================================================================

/// The child indexes of the list's and the field's accessibility nodes,
/// clear of the dialog's own.
const LIST_NODE: u64 = 1 << 35;
const FIELD_NODE: u64 = LIST_NODE + 1;

/// The gap between the field and the list, in rows.
const FIELD_GAP_ROWS: f32 = 0.5;

/// The height of the status line with the space over it, in rows.
const STATUS_ROWS: f32 = 1.5;

/// How far the rows sit inside the list's outline, in logical pixels.
const OUTLINE: f32 = 1.0;

// ========================================================================
// Data Structures
// ========================================================================

/// A modal dialog over a list of rows, whose buttons hand back values of
/// type `T`.
#[derive(Clone, Debug)]
pub struct ListDialog<T> {
    /// The box, its title, body, and buttons.
    dialog: Dialog<T>,
    /// The field over the list, if it has one.
    field: Option<TextField>,
    /// The rows' cursor, scrolling, and pending keys.
    list: List,
    /// The text under the list; `None` for a dialog without the line.
    status: Option<String>,
}

/// What became of an input offered to a [`ListDialog`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ListDialogResponse<T> {
    /// This row was double-clicked, or Enter was pressed on it with nothing
    /// typed: open it, or whatever the app's activation means.
    Activated(usize),
    /// The text in the field changed: read it with [`ListDialog::field`].
    Changed,
    /// The button with this value was chosen.
    Chosen(T),
    /// The user dismissed the dialog: close it, doing nothing.
    Closed,
    /// A click or a key moved the cursor to this row.
    CursorMoved(usize),
    /// The dialog used the input.
    Handled,
    /// The input is not the dialog's.
    Ignored,
    /// The link to this target in the body was clicked: follow it.
    Link(String),
    /// Enter was pressed with this text, blanks trimmed, in the field: act
    /// on it, and clear the field once it is done.
    Submitted(String),
}

/// Where the parts go in the dialog's room.
struct Parts {
    field: Option<Rect>,
    list: Rect,
    status: Option<Rect>,
}

// ========================================================================
// ListDialog Implementations
// ========================================================================

impl<T: Clone> ListDialog<T> {
    /// `dialog` over a list, the field and status line included in the
    /// `rows` rows of room they get: fewer in a short window.
    pub fn new(dialog: Dialog<T>, rows: usize) -> Self {
        Self {
            dialog: dialog.with_content(rows),
            field: None,
            list: List::new(),
            status: None,
        }
    }

    /// This dialog with `field` over its list, drawn framed.
    pub fn with_field(self, field: TextField) -> Self {
        Self {
            field: Some(field.with_frame()),
            ..self
        }
    }

    /// This dialog with a line under its list, empty until
    /// [`ListDialog::set_status`].
    pub fn with_status_line(self) -> Self {
        Self {
            status: Some(String::new()),
            ..self
        }
    }

    /// Shows `dialog`, with `rows` rows of room, around the same list and
    /// field: another title, or other buttons. The list has the keyboard
    /// again.
    pub fn set_dialog(&mut self, dialog: Dialog<T>, rows: usize) {
        self.dialog = dialog.with_content(rows);
    }

    /// Says `status` on the line under the list, in a dialog that has one.
    pub fn set_status(&mut self, status: impl Into<String>) {
        if let Some(shown) = &mut self.status {
            *shown = status.into();
        }
    }

    /// The text of the line under the list; empty for none.
    pub fn status(&self) -> &str {
        self.status.as_deref().unwrap_or_default()
    }

    /// The field over the list, in a dialog that has one.
    pub fn field(&self) -> Option<&TextField> {
        self.field.as_ref()
    }

    /// The field over the list, to change its text.
    pub fn field_mut(&mut self) -> Option<&mut TextField> {
        self.field.as_mut()
    }

    /// The list, for its cursor and where its rows were drawn.
    pub fn list(&self) -> &List {
        &self.list
    }

    /// The list, to move its cursor or select rows.
    pub fn list_mut(&mut self) -> &mut List {
        &mut self.list
    }

    /// Whether the list and its field, rather than a button, have the
    /// keyboard.
    pub fn is_content_focused(&self) -> bool {
        self.dialog.is_content_focused()
    }

    /// Where the field's caret is, for the input method's window; `None`
    /// while the field has no keyboard.
    pub fn cursor_area(&self) -> Option<Rect> {
        let field = self.field.as_ref()?;
        self.is_content_focused()
            .then(|| field.cursor_area())
            .flatten()
    }

    /// The pointer's shape at `point`; `None` keeps the arrow.
    pub fn cursor_at(&self, point: Point) -> Option<CursorIcon> {
        self.field.as_ref()?.cursor_at(point)
    }

    /// The dialog lent `rows`, as a [`Widget`] to hand inputs and draw.
    pub fn lend<'a, S: ListSource + ?Sized>(&'a mut self, rows: &'a S) -> Lent<'a, Self, &'a S> {
        Lent::new(self, rows)
    }

    /// Describes the dialog as last drawn to screen readers as `id`: the
    /// dialog with its text and buttons, then the field and the list
    /// showing `rows`. The field has the focus while it takes the keys.
    pub fn access(&self, frame: &mut Frame, id: FocusId, rows: &(impl ListSource + ?Sized)) {
        self.dialog.access(frame, id);
        let (field_id, list_id) = (id.child(FIELD_NODE), id.child(LIST_NODE));
        if let Some(field) = &self.field {
            field.access(frame, field_id);
        }
        self.list.access(frame, list_id, rows);
        if self.is_content_focused() {
            let focused = match (&self.field, self.cursor(rows)) {
                (Some(_), _) => field_id,
                (None, Some(row)) => list_id.child(row as u64),
                (None, None) => list_id,
            };
            frame.access.set_inner_focus(id, focused);
        }
    }

    /// Does what a screen reader's `action` on the dialog described as `id`
    /// asks of its buttons and its field.
    pub fn access_action(&mut self, id: FocusId, action: AccessAction) -> ListDialogResponse<T> {
        if let Some(field) = &mut self.field {
            match field.access_action(id.child(FIELD_NODE), action.clone()) {
                TextFieldResponse::Changed => return ListDialogResponse::Changed,
                TextFieldResponse::Handled => return ListDialogResponse::Handled,
                TextFieldResponse::Ignored => {}
            }
        }
        self.dialog.access_action(id, action).into()
    }

    /// The row under the cursor, if `rows` has any.
    fn cursor(&self, rows: &(impl ListSource + ?Sized)) -> Option<usize> {
        let cursor = self.list.state().cursor();
        (cursor < rows.row_count()).then_some(cursor)
    }

    /// Offers a key to the field and the list.
    fn handle_content_key(
        &mut self,
        key: Key,
        cx: &mut EventCx<'_>,
        rows: &(impl ListSource + ?Sized),
    ) -> ListDialogResponse<T> {
        let input = Input::Key(key);
        let cursor = self.cursor(rows);
        let Some(field) = &mut self.field else {
            return self.list.lend(rows).handle(&input, cx).into();
        };
        let plain = key.mods == Mods::NONE;
        let moves_by_letter = cx.key_scheme().emacs && key.mods == Mods::CTRL;
        match key.code {
            KeyCode::Enter if plain => {
                cx.request_redraw();
                match (field.text().trim(), cursor) {
                    ("", Some(row)) => ListDialogResponse::Activated(row),
                    ("", None) => ListDialogResponse::Handled,
                    (text, _) => ListDialogResponse::Submitted(text.to_owned()),
                }
            }
            KeyCode::Down | KeyCode::PageDown | KeyCode::PageUp | KeyCode::Up if plain => {
                self.list.lend(rows).handle(&input, cx).into()
            }
            KeyCode::Char('n' | 'p') if moves_by_letter => {
                self.list.lend(rows).handle(&input, cx).into()
            }
            _ => field.handle(&input, cx).into(),
        }
    }

    /// Offers input that is no key to the parts. A press or the wheel is
    /// for the part under the pointer; the rest is for all of them, so a
    /// drag begun in the list or the field ends wherever it is let go.
    fn handle_event(
        &mut self,
        input: &Input,
        cx: &mut EventCx<'_>,
        rows: &(impl ListSource + ?Sized),
    ) -> ListDialogResponse<T> {
        let is_typed = matches!(input, Input::Ime(_));
        let from_field = match &mut self.field {
            Some(field) if !is_typed || self.dialog.is_content_focused() => {
                field.handle(input, cx).into()
            }
            Some(_) | None => ListDialogResponse::Ignored,
        };
        // The dialog is told of a press in the field too, which takes the
        // keyboard back from its buttons.
        let from_dialog = ListDialogResponse::from(self.dialog.handle(input, cx));
        let is_aimed = match input {
            Input::PointerButton(button) => button.pressed,
            Input::Wheel(_) => true,
            _ => false,
        };
        let is_taken = !from_field.is_ignored() || !from_dialog.is_ignored();
        let from_list = match is_aimed && is_taken {
            true => ListDialogResponse::Ignored,
            false => self.list.lend(rows).handle(input, cx).into(),
        };
        // What the app acts on comes before a part merely lighting up.
        let mut answer = ListDialogResponse::Ignored;
        for response in [from_field, from_list, from_dialog] {
            match response {
                ListDialogResponse::Ignored => {}
                ListDialogResponse::Handled if answer.is_ignored() => answer = response,
                ListDialogResponse::Handled => {}
                _ => return response,
            }
        }
        answer
    }

    /// Splits `room` between the parts.
    fn place(&self, room: Rect, row: f32, scale_factor: f64) -> Parts {
        let field = self.field.as_ref().map(|_| {
            let height = framed_height(row, scale_factor);
            Rect::new(room.x, room.y, room.width, height)
        });
        let above = field.map_or(0.0, |field| field.height + (FIELD_GAP_ROWS * row).round());
        let below = match self.status {
            Some(_) => (STATUS_ROWS * row).round(),
            None => 0.0,
        };
        let height = (room.height - above - below).max(row);
        let list = Rect::new(room.x, room.y + above, room.width, height);
        let status = self.status.as_ref().map(|_| {
            let bottom = list.y + height + below;
            Rect::new(room.x, bottom - row, room.width, row)
        });
        Parts {
            field,
            list,
            status,
        }
    }
}

impl<T: Clone, S: ListSource + ?Sized> Widget for Lent<'_, ListDialog<T>, &S> {
    type Output = Rect;
    type Response = ListDialogResponse<T>;

    /// Reacts to `input` as the module documentation says.
    fn handle(&mut self, input: &Input, cx: &mut EventCx<'_>) -> ListDialogResponse<T> {
        let (widget, rows) = (&mut *self.widget, self.model);
        // The rows may have changed since the last frame, or none was drawn.
        widget.list.state_mut().set_count(rows.row_count());
        let Input::Key(key) = input else {
            return widget.handle_event(input, cx, rows);
        };
        if widget.is_content_focused() {
            let response = widget.handle_content_key(*key, cx, rows);
            if !response.is_ignored() {
                return response;
            }
        }
        widget.dialog.handle(input, cx).into()
    }

    /// Draws the dialog centered in `area` as [`Dialog`] does, its list and
    /// field in it, and returns where it was drawn.
    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) -> Rect {
        let (widget, rows) = (&mut *self.widget, self.model);
        let page = widget.dialog.draw(frame, area, theme);
        let Some(room) = widget.dialog.content_rect() else {
            return page;
        };
        let has_keys = widget.is_content_focused();
        let scale_factor = frame.scale_factor();
        let parts = widget.place(room, frame.cell_metrics().height, scale_factor);
        let ListDialog {
            field,
            list,
            status,
            ..
        } = widget;
        list.state_mut().set_count(rows.row_count());
        list.set_focused(has_keys);
        frame.overlay(|frame| {
            if let (Some(field), Some(area)) = (field, parts.field) {
                field.set_focused(has_keys);
                field.draw(frame, area, theme);
            }
            draw_frame(frame, parts.list, (false, true), theme);
            let edge = logical(OUTLINE, scale_factor);
            let inside = Rect::new(
                parts.list.x + edge,
                parts.list.y + edge,
                parts.list.width - 2.0 * edge,
                parts.list.height - 2.0 * edge,
            );
            list.lend(rows).draw(frame, inside, theme);
            if let (Some(status), Some(area)) = (status, parts.status) {
                let text = StyledText::plain(status.as_str(), ThemeToken::Muted.into());
                draw_styled_label(frame, theme, &text, Point::new(area.x, area.y), area);
            }
        });
        page
    }

    /// Steps the field's caret and the list's glide, returning when the
    /// next is due.
    fn about_to_wait(&mut self, cx: &mut EventCx<'_>) -> Option<Instant> {
        let list = self.widget.list.about_to_wait(cx);
        let field = self.widget.field.as_mut();
        let caret = field.and_then(|field| field.about_to_wait(cx));
        list.into_iter().chain(caret).min()
    }
}

// ========================================================================
// ListDialogResponse Implementations
// ========================================================================

impl<T> Response for ListDialogResponse<T> {
    fn is_ignored(&self) -> bool {
        matches!(self, Self::Ignored)
    }
}

impl<T> From<DialogResponse<T>> for ListDialogResponse<T> {
    fn from(response: DialogResponse<T>) -> Self {
        match response {
            DialogResponse::Activated(value) => Self::Chosen(value),
            DialogResponse::Closed => Self::Closed,
            DialogResponse::Handled => Self::Handled,
            DialogResponse::Ignored => Self::Ignored,
            DialogResponse::Link(target) => Self::Link(target),
        }
    }
}

impl<T> From<ListResponse> for ListDialogResponse<T> {
    /// Rows dragged out of a dialog have nowhere to go: a drop is only used
    /// up.
    fn from(response: ListResponse) -> Self {
        match response {
            ListResponse::Activated(row) => Self::Activated(row),
            ListResponse::CursorMoved(row) => Self::CursorMoved(row),
            ListResponse::Dropped(_) | ListResponse::Handled => Self::Handled,
            ListResponse::Ignored => Self::Ignored,
        }
    }
}

impl<T> From<TextFieldResponse> for ListDialogResponse<T> {
    fn from(response: TextFieldResponse) -> Self {
        match response {
            TextFieldResponse::Changed => Self::Changed,
            TextFieldResponse::Handled => Self::Handled,
            TextFieldResponse::Ignored => Self::Ignored,
        }
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::super::dialog::DialogButton;
    use super::*;
    use crate::app::access::{Focusable, node_id};
    use crate::app::offscreen;
    use crate::base::key::parse_key;
    use crate::input::event::{ButtonInput, PointerButton};
    use crate::testing::{TestWindow, drawn_text};

    const ROWS: &[&str] = &["one", "two", "three"];

    fn plain() -> ListDialog<&'static str> {
        let dialog = Dialog::new("Lists", Vec::new())
            .with_button(DialogButton::new("import", "Import"))
            .with_button(DialogButton::new("study", "Study").primary());
        ListDialog::new(dialog, 12)
    }

    fn with_field() -> ListDialog<&'static str> {
        plain().with_field(TextField::new()).with_status_line()
    }

    fn draw(dialog: &mut ListDialog<&'static str>, window: &TestWindow) -> Rect {
        let mut frame = window.frame();
        let bounds = frame.bounds();
        dialog.lend(ROWS).draw(&mut frame, bounds, &Theme::dark())
    }

    fn press(
        dialog: &mut ListDialog<&'static str>,
        window: &mut TestWindow,
        spec: &str,
    ) -> ListDialogResponse<&'static str> {
        let key = Input::Key(parse_key(spec).expect("a key"));
        window.feed(&mut dialog.lend(ROWS), &key)
    }

    fn click(
        dialog: &mut ListDialog<&'static str>,
        window: &mut TestWindow,
        at: Point,
    ) -> ListDialogResponse<&'static str> {
        let press = Input::PointerButton(ButtonInput::press(PointerButton::Left, at));
        let release = Input::PointerButton(ButtonInput::release(PointerButton::Left, at));
        let answer = window.feed(&mut dialog.lend(ROWS), &press);
        window.feed(&mut dialog.lend(ROWS), &release);
        answer
    }

    #[test]
    fn test_typing_goes_to_the_field_and_the_arrows_to_the_list() {
        let mut window = TestWindow::new(800, 600);
        let mut dialog = with_field();
        // Before any frame: no key is lost.
        assert_eq!(
            press(&mut dialog, &mut window, "<down>"),
            ListDialogResponse::CursorMoved(1)
        );
        assert_eq!(
            press(&mut dialog, &mut window, "<cr>"),
            ListDialogResponse::Activated(1)
        );
        // `j` moves in a list, but is text here.
        assert_eq!(
            press(&mut dialog, &mut window, "j"),
            ListDialogResponse::Changed
        );
        assert_eq!(
            press(&mut dialog, &mut window, "<cr>"),
            ListDialogResponse::Submitted("j".to_owned())
        );
        assert_eq!(
            press(&mut dialog, &mut window, "<esc>"),
            ListDialogResponse::Closed
        );
    }

    #[test]
    fn test_with_no_field_the_list_takes_the_keys_and_tab_leaves_it() {
        let mut window = TestWindow::new(800, 600);
        let mut dialog = plain();
        press(&mut dialog, &mut window, "<down>");
        assert_eq!(
            press(&mut dialog, &mut window, "<cr>"),
            ListDialogResponse::Activated(1)
        );
        press(&mut dialog, &mut window, "<tab>");
        assert_eq!(
            press(&mut dialog, &mut window, "<cr>"),
            ListDialogResponse::Chosen("import")
        );
    }

    #[test]
    fn test_enter_with_no_rows_and_nothing_typed_asks_nothing() {
        let mut window = TestWindow::new(800, 600);
        let mut dialog = with_field();
        let none: &[&str] = &[];
        let enter = Input::Key(parse_key("<cr>").expect("a key"));
        assert_eq!(
            window.feed(&mut dialog.lend(none), &enter),
            ListDialogResponse::Handled
        );
    }

    #[test]
    fn test_a_click_in_the_field_or_the_list_takes_the_keys_from_the_buttons() {
        let mut window = TestWindow::new(800, 600);
        let mut dialog = with_field();
        draw(&mut dialog, &window);
        let caret = dialog.cursor_area().expect("the field has the keys");
        let middle = |rect: Rect| Point::new(rect.x + 2.0, rect.y + rect.height / 2.0);
        press(&mut dialog, &mut window, "<tab>");
        assert_eq!(dialog.cursor_area(), None);
        click(&mut dialog, &mut window, middle(caret));
        assert!(dialog.is_content_focused());

        press(&mut dialog, &mut window, "<tab>");
        let row = dialog.list().row_rect(2).expect("drawn");
        assert_eq!(
            click(&mut dialog, &mut window, middle(row)),
            ListDialogResponse::CursorMoved(2)
        );
        assert!(dialog.is_content_focused());
    }

    #[test]
    fn test_a_drag_begun_in_the_list_ends_outside_it() {
        let mut window = TestWindow::new(800, 600);
        let mut dialog = plain();
        draw(&mut dialog, &window);
        let row = dialog.list().row_rect(0).expect("drawn");
        let on_row = Point::new(row.x + 2.0, row.y + 2.0);
        let outside = Point::new(1.0, 1.0);
        for input in [
            Input::PointerButton(ButtonInput::press(PointerButton::Left, on_row)),
            Input::PointerMoved(outside),
        ] {
            window.feed(&mut dialog.lend(ROWS), &input);
        }
        assert!(dialog.list().drag().is_dragging());
        let release = ButtonInput::release(PointerButton::Left, outside);
        window.feed(&mut dialog.lend(ROWS), &Input::PointerButton(release));
        assert!(!dialog.list().drag().is_dragging());
    }

    #[test]
    fn test_the_parts_stay_apart_and_inside_however_short_the_window() {
        for height in [240, 320, 600] {
            let window = TestWindow::new(800, height);
            let mut dialog = with_field();
            dialog.set_status("Added 2 words");
            let page = draw(&mut dialog, &window);
            let frame = window.frame();
            let room = dialog.dialog.content_rect().expect("room");
            let row = frame.cell_metrics().height;
            let parts = dialog.place(room, row, frame.scale_factor());
            let (field, status) = (parts.field.expect("field"), parts.status.expect("status"));
            assert!(field.y + field.height < parts.list.y);
            assert!(parts.list.height >= row);
            assert!(parts.list.y + parts.list.height <= status.y);
            assert!(
                status.y + status.height <= room.y + room.height + 1.0,
                "{height}"
            );
            assert!(page.contains(Point::new(status.x, status.y)));
        }
    }

    #[test]
    fn test_the_status_line_shows_only_in_a_dialog_that_has_one() {
        let window = TestWindow::new(800, 600);
        for (mut dialog, is_shown) in [(with_field(), true), (plain(), false)] {
            dialog.set_status("Added 2 words");
            let mut frame = window.frame();
            let bounds = frame.bounds();
            dialog.lend(ROWS).draw(&mut frame, bounds, &Theme::dark());
            let text = drawn_text(&frame).join("\n");
            assert_eq!(text.contains("Added 2 words"), is_shown, "{text}");
        }
    }

    #[test]
    fn test_the_focus_a_screen_reader_hears_is_the_field_the_row_or_the_button() {
        let id = FocusId::new("lists");
        let on_field = id.child(FIELD_NODE);
        let on_row = id.child(LIST_NODE).child(0);
        let on_button = id.child(0);
        let mut window = TestWindow::new(800, 600);
        for (mut dialog, first) in [(with_field(), on_field), (plain(), on_row)] {
            for expected in [first, on_button] {
                let mut frame = offscreen::plain_frame(800, 600);
                let bounds = frame.bounds();
                let rect = dialog.lend(ROWS).draw(&mut frame, bounds, &Theme::dark());
                dialog.access(&mut frame, id, ROWS);
                let focusable = Focusable {
                    id,
                    parent: None,
                    rect,
                };
                frame.access.set_focus(vec![focusable], Some(id));
                assert_eq!(frame.access.tree_update("t").focus, node_id(expected));
                press(&mut dialog, &mut window, "<tab>");
            }
        }
    }
}
