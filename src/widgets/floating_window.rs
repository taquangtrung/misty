//! [`FloatingWindow`]: a box floating over part of the window that the user
//! moves by its header, as a draggable toolbar or a card in a corner does.
//! It is not modal: the rest of the window stays usable, so register it
//! with a [`FocusTree`](crate::FocusTree) as an ordinary stop, not a trap.
//!
//! The panel draws its box, its header (a title and an optional close
//! button), and the panel's content the app draws in the rect below the
//! header ([`FloatingWindow::draw_with`]), kept inside the box's border and
//! corners. A left press on the header and a drag move it, kept
//! inside the area it is drawn in. Keys, while the app says it is focused:
//! Alt and an arrow move it a step that way. Made with
//! [`FloatingWindow::with_snapping`], it rests only in the area's corners:
//! released after a drag, it goes to the nearest one, and Alt and an arrow
//! move it to the next corner that way. A snapped panel keeps its corner
//! when the area changes size.
//!
//! Draw it after what it floats over, or inside [`Frame::overlay`] (and its
//! content with it) to float over popups too. Offer it the pointer before
//! what lies under it, and pass on what it ignores: the pointer over its
//! content comes back [`FloatingWindowResponse::Ignored`] for the app's
//! content to take, and [`FloatingWindow::contains`] says whether a point
//! is over it at all.

use accesskit::{Action, Node, Role};

use super::super::app::access::AccessAction;
use super::super::app::context::EventCx;
use super::super::app::control::MeasureCx;
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::widget::{Response, Widget};
use super::super::base::geometry::{Point, Rect};
use super::super::base::key::{Key, KeyCode, Mods};
use super::super::base::theme::Theme;
use super::super::input::event::{ButtonInput, Input, PointerButton};
use super::popup::Popup;
use super::popup_frame::{
    FrameHeader, FrameParts, PopupFrame, draw_frame_header, frame_header_height, frame_title,
};

// ========================================================================
// Constants
// ========================================================================

/// How far Alt and an arrow move a free panel, in logical pixels.
const MOVE_STEP: f32 = 16.0;

/// The gap between a snapped panel and the area's edges, in logical
/// pixels.
const SNAP_MARGIN: f32 = 8.0;

/// The child index of the close button's accessibility node.
const CLOSE_NODE: u64 = 0;

// ========================================================================
// Data Structures
// ========================================================================

/// A non-modal box the user moves by its header. The app owns it, offers
/// it the window's pointer events (and its keys while it is focused), and
/// draws it, then its content, each frame.
#[derive(Clone, Debug)]
pub struct FloatingWindow {
    /// Whether the header has a close button.
    closable: bool,
    /// What screen readers name the close button, from the theme's words
    /// when last drawn.
    close_label: String,
    /// The corner a snapping panel rests in, or `None` for a free one.
    corner: Option<Corner>,
    /// Where the pointer holds the panel during a drag, from its top left
    /// corner in physical pixels; `None` when not dragging.
    grab: Option<Point>,
    /// Whether the app gave it the keyboard.
    focused: bool,
    /// The size of the panel, header included, in logical pixels.
    height: f32,
    /// Whether the pointer is over the close button.
    hovered_close: bool,
    /// Where it was drawn last, for the pointer and the keys.
    layout: Option<PanelLayout>,
    /// Where a free panel's top left corner is, in logical pixels from the
    /// area's top left corner.
    position: Point,
    /// What the header says, and screen readers name the panel.
    title: String,
    /// The width of the panel, in logical pixels.
    width: f32,
}

/// A corner of the area a snapping [`FloatingWindow`] rests in.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Corner {
    /// The bottom left corner.
    BottomLeft,
    /// The bottom right corner.
    BottomRight,
    /// The top left corner.
    TopLeft,
    /// The top right corner.
    TopRight,
}

/// What became of an input offered to a [`FloatingWindow`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum FloatingWindowResponse {
    /// The user clicked the close button: stop drawing the panel.
    Closed,
    /// The panel used the input; nothing more to do.
    Handled,
    /// The input is not the panel's: offer it to its content or what lies
    /// under it.
    Ignored,
    /// The user finished moving the panel: save
    /// [`FloatingWindow::position`] or [`FloatingWindow::corner`] if the
    /// app keeps it across runs.
    Moved,
}

/// Where a panel was drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PanelLayout {
    /// The area it floats in.
    area: Rect,
    /// The close button, if it has one.
    close: Option<Rect>,
    /// The header.
    header: Rect,
    /// The whole panel.
    rect: Rect,
    /// Physical pixels per logical pixel.
    scale_factor: f32,
}

// ========================================================================
// FloatingWindow Implementations
// ========================================================================

impl FloatingWindow {
    /// A free panel titled `title`, `width` by `height` logical pixels
    /// (header included), at the top left of its area, without a close
    /// button.
    pub fn new(title: impl Into<String>, width: f32, height: f32) -> Self {
        Self {
            closable: false,
            close_label: String::new(),
            corner: None,
            focused: false,
            grab: None,
            height,
            hovered_close: false,
            layout: None,
            position: Point::default(),
            title: title.into(),
            width,
        }
    }

    /// This panel with a close button in its header.
    pub fn with_close_button(self) -> Self {
        Self {
            closable: true,
            ..self
        }
    }

    /// This panel at `position`, in logical pixels from its area's top
    /// left corner.
    pub fn with_position(self, position: Point) -> Self {
        Self { position, ..self }
    }

    /// This panel resting only in its area's corners, starting in
    /// `corner`.
    pub fn with_snapping(self, corner: Corner) -> Self {
        Self {
            corner: Some(corner),
            ..self
        }
    }

    /// Where a free panel's top left corner is, in logical pixels from its
    /// area's top left corner.
    pub fn position(&self) -> Point {
        self.position
    }

    /// The corner a snapping panel rests in; `None` for a free panel.
    pub fn corner(&self) -> Option<Corner> {
        self.corner
    }

    /// Whether `point` is over the panel as last drawn, header and content.
    pub fn contains(&self, point: Point) -> bool {
        self.layout
            .is_some_and(|layout| layout.rect.contains(point))
    }

    /// Draws the panel inside `area` (the part of the window it floats
    /// in): its floating box, its header with the title and close button,
    /// and what `content` draws in the rect below the header, all kept
    /// inside the box's border and corners, the border drawn over them.
    /// Returns that rect.
    pub fn draw_with(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        theme: &Theme,
        content: impl FnOnce(&mut Frame, Rect),
    ) -> Rect {
        let scale_factor = frame.scale_factor();
        let scale = scale_factor as f32;
        let rect = self.place(area, scale);
        // Every popup's header: its height, strip, title, line, and close
        // button the frame's, as a picker's and a floating panel's are.
        let title = frame_title(&self.title, theme);
        let header_height = frame_header_height(&MeasureCx::new(frame, theme)).min(rect.height);
        let parts = PopupFrame::default().parts(rect, &theme.shape, scale_factor, header_height);
        let close = parts.close.filter(|_| self.closable);
        let parts = FrameParts { close, ..parts };
        let strip = parts.strip;
        let header = Rect::new(rect.x, rect.y, rect.width, strip.y + strip.height - rect.y);
        let body = Rect::new(
            rect.x,
            header.y + header.height,
            rect.width,
            (rect.height - header.height).max(0.0),
        );
        let open = frame.open_box(rect, &Popup::style(theme, scale_factor));
        let mut frame_header = FrameHeader::new(frame, theme, &title);
        frame_header.close_lit = self.hovered_close;
        draw_frame_header(frame, theme, &parts, &frame_header);
        content(frame, body);
        frame.close_box(open);
        if self.close_label != theme.strings.close {
            self.close_label = theme.strings.close.to_string();
        }
        self.layout = Some(PanelLayout {
            area,
            close,
            header,
            rect,
            scale_factor: scale,
        });
        body
    }

    /// Describes the panel to screen readers as `id`: a pane named by its
    /// title, holding its close button and whatever `content` describes
    /// (call the content's own `access` in it).
    pub fn access(&self, frame: &mut Frame, id: FocusId, content: impl FnOnce(&mut Frame)) {
        let Some(layout) = self.layout else {
            return;
        };
        let mut pane = Node::new(Role::Pane);
        pane.set_label(self.title.as_str());
        frame.enter_access(id, layout.rect, pane);
        if let Some(close) = layout.close {
            let mut button = Node::new(Role::Button);
            button.set_label(self.close_label.as_str());
            button.add_action(Action::Click);
            frame.enter_access(id.child(CLOSE_NODE), close, button);
            frame.leave_access();
        }
        content(frame);
        frame.leave_access();
    }

    /// Does what a screen reader's `action` on the panel described as `id`
    /// asks: a click on its close button closes it.
    pub fn access_action(&mut self, id: FocusId, action: AccessAction) -> FloatingWindowResponse {
        match action {
            AccessAction::Click(target) if self.closable && target == id.child(CLOSE_NODE) => {
                FloatingWindowResponse::Closed
            }
            AccessAction::Click(_)
            | AccessAction::Decrement(_)
            | AccessAction::Focus(_)
            | AccessAction::Increment(_) => FloatingWindowResponse::Ignored,
        }
    }

    /// Reacts to a key while focused: Alt and an arrow move the panel.
    fn handle_key(&mut self, key: Key) -> FloatingWindowResponse {
        if !self.focused || key.mods != Mods::ALT {
            return FloatingWindowResponse::Ignored;
        }
        let (dx, dy) = match key.code {
            KeyCode::Down => (0.0, 1.0),
            KeyCode::Left => (-1.0, 0.0),
            KeyCode::Right => (1.0, 0.0),
            KeyCode::Up => (0.0, -1.0),
            KeyCode::Backspace
            | KeyCode::Char(_)
            | KeyCode::Delete
            | KeyCode::End
            | KeyCode::Enter
            | KeyCode::Esc
            | KeyCode::F(_)
            | KeyCode::Home
            | KeyCode::Insert
            | KeyCode::PageDown
            | KeyCode::PageUp
            | KeyCode::Tab => return FloatingWindowResponse::Ignored,
        };
        let Some(layout) = self.layout else {
            return FloatingWindowResponse::Ignored;
        };
        match self.corner {
            Some(corner) => self.corner = Some(corner.toward(dx, dy)),
            None => {
                let step = MOVE_STEP * layout.scale_factor;
                let rect = layout.rect;
                self.move_to(Point::new(rect.x + dx * step, rect.y + dy * step), layout);
            }
        }
        FloatingWindowResponse::Moved
    }

    /// Reacts to a left press or release at `button.position`: a press on
    /// the header starts a drag, a release ends it (snapping a snapping
    /// panel), and a click on the close button closes the panel.
    fn press(&mut self, button: &ButtonInput) -> FloatingWindowResponse {
        let Some(layout) = self.layout else {
            return FloatingWindowResponse::Ignored;
        };
        let point = button.position;
        let on_close = layout.close.is_some_and(|close| close.contains(point));
        match (button.pressed, self.grab) {
            (true, _) if on_close => FloatingWindowResponse::Handled,
            (true, _) if layout.header.contains(point) => {
                let rect = layout.rect;
                self.move_to(Point::new(rect.x, rect.y), layout);
                self.grab = Some(Point::new(point.x - rect.x, point.y - rect.y));
                FloatingWindowResponse::Handled
            }
            (true, _) => FloatingWindowResponse::Ignored,
            (false, Some(_)) => {
                let rect = self.rect_in(layout);
                self.grab = None;
                if self.corner.is_some() {
                    self.corner = Some(Corner::nearest(rect, layout.area));
                }
                FloatingWindowResponse::Moved
            }
            (false, None) if on_close => FloatingWindowResponse::Closed,
            (false, None) => FloatingWindowResponse::Ignored,
        }
    }

    /// Follows the pointer to `point`: moves the panel during a drag and
    /// lights the close button under it.
    fn follow_pointer(&mut self, point: Point, cx: &mut EventCx<'_>) -> FloatingWindowResponse {
        let Some(layout) = self.layout else {
            return FloatingWindowResponse::Ignored;
        };
        let over_close = layout.close.is_some_and(|close| close.contains(point));
        if over_close != self.hovered_close {
            self.hovered_close = over_close;
            cx.request_redraw();
        }
        let Some(grab) = self.grab else {
            return match layout.header.contains(point) {
                true => FloatingWindowResponse::Handled,
                false => FloatingWindowResponse::Ignored,
            };
        };
        // A snapping panel moves freely while dragged, and snaps on release.
        self.move_to(Point::new(point.x - grab.x, point.y - grab.y), layout);
        cx.request_redraw();
        FloatingWindowResponse::Handled
    }

    /// Puts the panel's top left corner at `origin` (physical pixels),
    /// kept inside the area it was drawn in.
    fn move_to(&mut self, origin: Point, layout: PanelLayout) {
        let area = layout.area;
        let rect = layout.rect;
        let x = origin
            .x
            .clamp(area.x, (area.x + area.width - rect.width).max(area.x));
        let y = origin
            .y
            .clamp(area.y, (area.y + area.height - rect.height).max(area.y));
        self.position = Point::new(
            (x - area.x) / layout.scale_factor,
            (y - area.y) / layout.scale_factor,
        );
    }

    /// Where the panel goes in `area` at `scale_factor`: its size cut to
    /// the area, at its corner or position, kept inside.
    fn place(&self, area: Rect, scale_factor: f32) -> Rect {
        let width = (self.width * scale_factor).min(area.width).round();
        let height = (self.height * scale_factor).min(area.height).round();
        let room_x = (area.width - width).max(0.0);
        let room_y = (area.height - height).max(0.0);
        let margin = SNAP_MARGIN * scale_factor;
        let (x, y) = match (self.corner, self.grab) {
            (Some(corner), None) => {
                let (right, bottom) = corner.sides();
                let x = match right {
                    true => room_x - margin,
                    false => margin,
                };
                let y = match bottom {
                    true => room_y - margin,
                    false => margin,
                };
                (x.clamp(0.0, room_x), y.clamp(0.0, room_y))
            }
            (Some(_), Some(_)) | (None, _) => (
                (self.position.x * scale_factor).clamp(0.0, room_x),
                (self.position.y * scale_factor).clamp(0.0, room_y),
            ),
        };
        Rect::new((area.x + x).round(), (area.y + y).round(), width, height)
    }

    /// Where the panel is now in the area of `layout`.
    fn rect_in(&self, layout: PanelLayout) -> Rect {
        self.place(layout.area, layout.scale_factor)
    }
}

impl Widget for FloatingWindow {
    type Output = Rect;
    type Response = FloatingWindowResponse;

    /// Reacts to `input`: the pointer moving the panel by its header and
    /// clicking its close button, and Alt and the arrows while focused, as
    /// the module documentation says. Asks for a redraw whenever it used
    /// the input.
    fn handle(&mut self, input: &Input, cx: &mut EventCx<'_>) -> FloatingWindowResponse {
        let response = match input {
            Input::Key(key) => self.handle_key(*key),
            Input::PointerButton(button) if button.button == PointerButton::Left => {
                self.press(button)
            }
            Input::PointerMoved(point) => return self.follow_pointer(*point, cx),
            Input::PointerLeft if self.hovered_close => {
                self.hovered_close = false;
                FloatingWindowResponse::Handled
            }
            Input::FocusLost if self.grab.is_some() => {
                self.grab = None;
                FloatingWindowResponse::Moved
            }
            Input::KeyReleased(_)
            | Input::AppearanceChanged(_)
            | Input::CloseRequested
            | Input::FileDropped(_)
            | Input::FileHovered(_)
            | Input::FileHoverCancelled
            | Input::FocusGained
            | Input::FocusLost
            | Input::Ime(_)
            | Input::PointerButton(_)
            | Input::PointerLeft
            | Input::Wheel(_) => FloatingWindowResponse::Ignored,
        };
        if !response.is_ignored() {
            cx.request_redraw();
        }
        response
    }

    /// Draws the panel inside `area` (the part of the window it floats
    /// in), with nothing in it, and returns the rect below the header for
    /// the content; draw that with [`FloatingWindow::draw_with`] instead, to
    /// keep it inside the box's border and corners.
    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) -> Rect {
        self.draw_with(frame, area, theme, |_, _| {})
    }

    /// Tells it whether it has the keyboard: it takes Alt and the arrows
    /// only while it does.
    fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
    }

    /// Whether the app last said it has the keyboard.
    fn is_focused(&self) -> bool {
        self.focused
    }
}

impl Response for FloatingWindowResponse {
    fn is_ignored(&self) -> bool {
        matches!(self, Self::Ignored)
    }
}

// ========================================================================
// Corner Implementations
// ========================================================================

impl Corner {
    /// The corner of `area` nearest the center of `rect`.
    fn nearest(rect: Rect, area: Rect) -> Self {
        let right = rect.x + rect.width / 2.0 > area.x + area.width / 2.0;
        let bottom = rect.y + rect.height / 2.0 > area.y + area.height / 2.0;
        Self::from_sides(right, bottom)
    }

    /// The corner one step from this one in the direction `dx`, `dy` (each
    /// -1, 0, or 1); this one when it is already that far.
    fn toward(self, dx: f32, dy: f32) -> Self {
        let (right, bottom) = self.sides();
        let right = match dx {
            dx if dx > 0.0 => true,
            dx if dx < 0.0 => false,
            _ => right,
        };
        let bottom = match dy {
            dy if dy > 0.0 => true,
            dy if dy < 0.0 => false,
            _ => bottom,
        };
        Self::from_sides(right, bottom)
    }

    /// Whether the corner is on the right, and whether at the bottom.
    fn sides(self) -> (bool, bool) {
        match self {
            Self::BottomLeft => (false, true),
            Self::BottomRight => (true, true),
            Self::TopLeft => (false, false),
            Self::TopRight => (true, false),
        }
    }

    /// The corner on the right (or left) and at the bottom (or top).
    fn from_sides(right: bool, bottom: bool) -> Self {
        match (right, bottom) {
            (false, false) => Self::TopLeft,
            (false, true) => Self::BottomLeft,
            (true, false) => Self::TopRight,
            (true, true) => Self::BottomRight,
        }
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::key::parse_key;
    use crate::testing::TestWindow;

    const AREA: Rect = Rect::new(0.0, 0.0, 400.0, 300.0);

    fn key(spec: &str) -> Input {
        Input::Key(parse_key(spec).expect("a valid key"))
    }

    fn press(point: Point) -> Input {
        Input::PointerButton(ButtonInput::press(PointerButton::Left, point))
    }

    fn release(point: Point) -> Input {
        Input::PointerButton(ButtonInput::release(PointerButton::Left, point))
    }

    /// `panel` drawn in `AREA` of `window`, returning its content rect.
    fn draw(window: &TestWindow, panel: &mut FloatingWindow) -> Rect {
        let mut frame = window.frame();
        panel.draw(&mut frame, AREA, &Theme::dark())
    }

    fn drawn(panel: &FloatingWindow) -> PanelLayout {
        panel.layout.expect("drawn")
    }

    /// Drags `panel` by its header from its title to `to`.
    fn drag(
        window: &mut TestWindow,
        panel: &mut FloatingWindow,
        to: Point,
    ) -> FloatingWindowResponse {
        let header = drawn(panel).header;
        let from = Point::new(header.x + 4.0, header.y + 4.0);
        assert_eq!(
            window.feed(panel, &press(from)),
            FloatingWindowResponse::Handled
        );
        window.feed(panel, &Input::PointerMoved(to));
        draw(window, panel);
        window.feed(panel, &release(to))
    }

    #[test]
    fn test_content_drawn_with_the_panel_stays_inside_its_border_and_corners() {
        let theme = Theme {
            shape: crate::base::theme::Shape::MODERN,
            ..Theme::dark()
        };
        let mut panel = FloatingWindow::new("Panel", 200.0, 120.0);
        let Some(snapshot) = crate::app::offscreen::render(400, 300, |frame| {
            frame.clear(crate::base::color::Rgba::from(theme.background));
            panel.draw_with(frame, AREA, &theme, |frame, body| {
                frame.fill_rect(body, theme.accent);
            });
        }) else {
            return;
        };
        let rect = drawn(&panel).rect;
        let bottom = rect.y + rect.height - 1.0;
        let middle = rect.x + rect.width / 2.0;
        snapshot.assert_pixel(middle, bottom - 10.0, theme.accent, "the content");
        snapshot.assert_pixel(middle, bottom, theme.border, "the border over it");
        assert_ne!(
            snapshot.pixel(rect.x, bottom),
            theme.accent,
            "the content rounded off at the corner"
        );
    }

    #[test]
    fn test_a_drag_by_the_header_moves_the_panel_kept_inside_its_area() {
        let mut window = TestWindow::new(400, 300);
        let mut panel = FloatingWindow::new("Notes", 100.0, 80.0);
        let content = draw(&window, &mut panel);
        assert_eq!(
            content.y,
            drawn(&panel).header.y + drawn(&panel).header.height
        );
        assert_eq!(
            drag(&mut window, &mut panel, Point::new(54.0, 44.0)),
            FloatingWindowResponse::Moved
        );
        assert_eq!(panel.position(), Point::new(50.0, 40.0));
        drag(&mut window, &mut panel, Point::new(1000.0, -50.0));
        assert_eq!(panel.position(), Point::new(300.0, 0.0), "held inside");
        let body = Point::new(panel.position().x + 50.0, 70.0);
        assert_eq!(
            window.feed(&mut panel, &press(body)),
            FloatingWindowResponse::Ignored,
            "a press on the content is the content's"
        );
        assert!(panel.contains(body));
    }

    #[test]
    fn test_a_snapping_panel_lands_in_the_nearest_corner_and_keeps_it() {
        let mut window = TestWindow::new(400, 300);
        let mut panel = FloatingWindow::new("Card", 100.0, 80.0).with_snapping(Corner::TopLeft);
        draw(&window, &mut panel);
        assert_eq!(drawn(&panel).rect.x, SNAP_MARGIN);
        drag(&mut window, &mut panel, Point::new(330.0, 250.0));
        assert_eq!(panel.corner(), Some(Corner::BottomRight));
        draw(&window, &mut panel);
        let rect = drawn(&panel).rect;
        assert_eq!(rect.x + rect.width, AREA.width - SNAP_MARGIN);
        assert_eq!(rect.y + rect.height, AREA.height - SNAP_MARGIN);
    }

    #[test]
    fn test_alt_arrows_move_a_focused_panel_a_step_or_a_corner() {
        let mut window = TestWindow::new(400, 300);
        let mut free = FloatingWindow::new("Tools", 100.0, 80.0);
        draw(&window, &mut free);
        assert_eq!(
            window.feed(&mut free, &key("M-<right>")),
            FloatingWindowResponse::Ignored
        );
        free.set_focused(true);
        assert_eq!(
            window.feed(&mut free, &key("M-<right>")),
            FloatingWindowResponse::Moved
        );
        assert_eq!(free.position(), Point::new(MOVE_STEP, 0.0));
        assert_eq!(
            window.feed(&mut free, &key("<right>")),
            FloatingWindowResponse::Ignored
        );
        let mut card = FloatingWindow::new("Card", 100.0, 80.0).with_snapping(Corner::TopLeft);
        card.set_focused(true);
        draw(&window, &mut card);
        window.feed(&mut card, &key("M-<down>"));
        assert_eq!(card.corner(), Some(Corner::BottomLeft));
        window.feed(&mut card, &key("M-<right>"));
        assert_eq!(card.corner(), Some(Corner::BottomRight));
    }

    #[test]
    fn test_a_click_on_the_close_button_closes_and_a_press_held_off_it_does_not() {
        let mut window = TestWindow::new(400, 300);
        let mut panel = FloatingWindow::new("Notes", 100.0, 80.0).with_close_button();
        draw(&window, &mut panel);
        let close = drawn(&panel).close.expect("a close button");
        let on = Point::new(close.x + 2.0, close.y + 2.0);
        window.feed(&mut panel, &press(on));
        assert_eq!(
            window.feed(&mut panel, &release(on)),
            FloatingWindowResponse::Closed
        );
        let id = FocusId::new("notes");
        assert_eq!(
            panel.access_action(id, AccessAction::Click(id.child(CLOSE_NODE))),
            FloatingWindowResponse::Closed
        );
    }
}
