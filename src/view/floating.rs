//! [`floating`]: a box over the window holding any elements, which the
//! user moves by its header and resizes by its edges and corners: a print
//! dialog, an inspector. Put it in an [`overlay`](crate::view::overlay),
//! modal or not.
//!
//! Its place is the app's, in logical pixels from the top left of the
//! area the window's tree is drawn in: [`Floating::place`] puts it there,
//! and [`Floating::on_place`] reports where each move of the pointer
//! dragging its header or an edge takes it, held inside the area and to
//! [`Floating::min_size`], for the app to store and hand back. Until the
//! app gives a place it is centered, [`Floating::size`] in size.
//!
//! The body takes the room under the header; make it scroll
//! ([`Element::scroll`]) when it may not fit. [`Floating::on_close`] puts
//! a close button at the header's right.

use std::rc::Rc;

use super::super::app::access::AccessAction;
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::widget::Widget;
use super::super::base::cursor::CursorIcon;
use super::super::base::geometry::{Point, Rect};
use super::super::base::theme::{ControlSize, Theme, ThemeToken};
use super::super::render::layout::Align;
use super::super::widgets::close_button::{CloseButton, CloseButtonResponse};
use super::controls::{Callback, call};
use super::element::{Element, Kind, column, row, text};
use super::node::{Call, Drawn, Spec};
use super::page::divider;
use super::props::{Extent, PointerDrag, Space};

// ========================================================================
// Constants
// ========================================================================

/// The thickness of the edges a panel is resized by, in logical pixels.
const EDGE: f32 = 6.0;

/// The size of a panel the app gives none, in logical pixels.
const DEFAULT_SIZE: (f32, f32) = (480.0, 360.0);

/// The smallest a panel is resized to unless the app says, in logical
/// pixels.
const DEFAULT_MIN_SIZE: (f32, f32) = (160.0, 96.0);

/// The blank cells left and right of the header's title.
const TITLE_INSET_CELLS: f32 = 1.0;

/// The width of the header's close button, in cell columns.
const CLOSE_CELLS: f32 = 3.0;

// ========================================================================
// Data Structures
// ========================================================================

/// A box over the window that the user moves and resizes, made by
/// [`floating`].
pub struct Floating<'a, A> {
    /// What it holds under its header.
    body: Element<'a, A>,
    /// The smallest it is resized to, in logical pixels.
    min_size: (f32, f32),
    /// What its close button runs, if it has one.
    on_close: Option<Callback<A, ()>>,
    /// What a move or a resize runs, with the new place.
    on_place: Option<Callback<A, Rect>>,
    /// Where the app put it, if it did.
    place: Option<Rect>,
    /// Its size until the app gives it a place.
    size: (f32, f32),
    /// What its header says.
    title: &'a str,
}

/// A panel's close button as an element.
struct Close<A> {
    /// What pressing it runs.
    on_close: Callback<A, ()>,
}

/// What dragging a part of a panel does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Handle {
    /// Its header: moves it.
    Header,
    /// An edge or a corner: moves those sides.
    Sides(Sides),
}

/// The sides of a panel an edge or a corner moves.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Sides {
    bottom: bool,
    left: bool,
    right: bool,
    top: bool,
}

// ========================================================================
// Floating Implementations
// ========================================================================

impl<A> Floating<'_, A> {
    /// The panel at `place`, in logical pixels from the area's top left:
    /// where the app stored the last [`Floating::on_place`]. `None`
    /// centers it.
    pub fn place(self, place: Option<Rect>) -> Self {
        Self { place, ..self }
    }

    /// The panel `width` by `height` logical pixels while it has no
    /// place. Without one it is 480 by 360.
    pub fn size(self, width: f32, height: f32) -> Self {
        Self {
            size: (width, height),
            ..self
        }
    }

    /// The panel resized no smaller than `width` by `height` logical
    /// pixels. Without one, 160 by 96.
    pub fn min_size(self, width: f32, height: f32) -> Self {
        Self {
            min_size: (width, height),
            ..self
        }
    }

    /// What runs on the app's state when the user presses the close
    /// button this puts at the header's right: close the panel. Without
    /// one the header has no close button.
    pub fn on_close(self, apply: impl Fn(&mut A) + 'static) -> Self {
        Self {
            on_close: Some(Rc::new(move |app: &mut A, ()| apply(app))),
            ..self
        }
    }

    /// What runs on the app's state, with the panel's new place, on each
    /// move of the pointer dragging its header or an edge: store it and
    /// hand it to [`Floating::place`]. Without one the panel stays put.
    pub fn on_place(self, apply: impl Fn(&mut A, Rect) + 'static) -> Self {
        Self {
            on_place: Some(Rc::new(apply)),
            ..self
        }
    }
}

impl<'a, A: 'static> From<Floating<'a, A>> for Element<'a, A> {
    fn from(panel: Floating<'a, A>) -> Self {
        let Floating {
            body,
            min_size,
            on_close,
            on_place,
            place,
            size,
            title,
        } = panel;
        let (width, height) = place.map_or(size, |place| (place.width, place.height));
        let grip = |sides, part: Element<'a, A>| {
            grab(
                part,
                Handle::Sides(sides),
                place,
                (width, height),
                min_size,
                &on_place,
            )
        };
        let edge = Extent::Px(EDGE);
        let across = |sides| grip(sides, column(Vec::new()).height(edge).grow(1.0));
        let down = |sides| grip(sides, column(Vec::new()).width(edge));
        let corner = |sides| grip(sides, column(Vec::new()).width(edge).height(edge));
        let top = tight_row([
            corner(Sides::TOP_LEFT),
            across(Sides::TOP),
            corner(Sides::TOP_RIGHT),
        ]);
        let title = Element::from(text(title).muted()).grow(1.0);
        let close = on_close.map(|on_close| {
            Element::new(Kind::Control(Box::new(Close { on_close })))
                .width(Extent::Cells(CLOSE_CELLS))
        });
        let header = row([title].into_iter().chain(close)).padding(TITLE_INSET_CELLS, 0.0);
        let header = grab(
            header.bar_inset(ControlSize::Regular),
            Handle::Header,
            place,
            (width, height),
            min_size,
            &on_place,
        );
        let middle = tight_row([
            down(Sides::LEFT),
            column([header, divider(), body.grow(1.0)]).grow(1.0),
            down(Sides::RIGHT),
        ])
        .align(Align::Stretch);
        let bottom = tight_row([
            corner(Sides::BOTTOM_LEFT),
            across(Sides::BOTTOM),
            corner(Sides::BOTTOM_RIGHT),
        ]);
        let boxed = column([top, middle.grow(1.0), bottom])
            .width(Extent::Px(width))
            .height(Extent::Px(height))
            .shrink(0.0)
            .background(ThemeToken::Raised)
            .border(ThemeToken::Border);
        let filler = || column(Vec::new()).grow(1.0);
        match place {
            Some(place) => column([
                column(Vec::new()).height(Extent::Px(place.y)),
                tight_row([
                    column(Vec::new()).width(Extent::Px(place.x)),
                    boxed,
                    filler(),
                ])
                .shrink(0.0),
                filler(),
            ]),
            None => column([filler(), tight_row([filler(), boxed, filler()]), filler()]),
        }
    }
}

// ========================================================================
// Close Implementations
// ========================================================================

impl<A: 'static> Spec<A> for Close<A> {
    type Widget = CloseButton;

    const KIND: &'static str = "close_button";

    fn create(&self) -> CloseButton {
        CloseButton::default()
    }

    fn props<'b>(&'b self, _name: Option<&'b str>) {}

    fn call(&self, (): ()) -> Option<Call<A>> {
        call(Some(&self.on_close), ())
    }

    fn draw(
        &self,
        widget: &mut CloseButton,
        frame: &mut Frame,
        rect: Rect,
        theme: &Theme,
    ) -> Drawn {
        widget.draw(frame, rect, theme).into()
    }

    fn describe(&self, widget: &CloseButton, frame: &mut Frame, id: FocusId) {
        widget.access(frame, id);
    }

    fn act(
        &self,
        widget: &mut CloseButton,
        id: FocusId,
        action: AccessAction,
    ) -> Option<CloseButtonResponse> {
        Some(widget.access_action(id, action))
    }
}

// ========================================================================
// Sides Implementations
// ========================================================================

impl Sides {
    const BOTTOM: Self = Self {
        bottom: true,
        left: false,
        right: false,
        top: false,
    };
    const BOTTOM_LEFT: Self = Self {
        left: true,
        ..Self::BOTTOM
    };
    const BOTTOM_RIGHT: Self = Self {
        right: true,
        ..Self::BOTTOM
    };
    const LEFT: Self = Self {
        bottom: false,
        left: true,
        right: false,
        top: false,
    };
    const RIGHT: Self = Self {
        bottom: false,
        left: false,
        right: true,
        top: false,
    };
    const TOP: Self = Self {
        bottom: false,
        left: false,
        right: false,
        top: true,
    };
    const TOP_LEFT: Self = Self {
        left: true,
        ..Self::TOP
    };
    const TOP_RIGHT: Self = Self {
        right: true,
        ..Self::TOP
    };

    /// The pointer's shape over an edge or a corner moving these sides.
    fn cursor(self) -> CursorIcon {
        match (self.left || self.right, self.top || self.bottom) {
            (true, true) if self.left == self.top => CursorIcon::NwseResize,
            (true, true) => CursorIcon::NeswResize,
            (true, false) => CursorIcon::EwResize,
            (false, _) => CursorIcon::NsResize,
        }
    }
}

// ========================================================================
// Free functions
// ========================================================================

/// A panel titled `title` holding `body`: centered over the area, 480 by
/// 360 logical pixels, until [`Floating::place`] puts it elsewhere.
pub fn floating<'a, A>(title: &'a str, body: impl Into<Element<'a, A>>) -> Floating<'a, A> {
    Floating {
        body: body.into(),
        min_size: DEFAULT_MIN_SIZE,
        on_close: None,
        on_place: None,
        place: None,
        size: DEFAULT_SIZE,
        title,
    }
}

/// `part` of a panel at `place` (centered when `None`) and of `size`,
/// dragged as `handle` says, each move running `on_place` with where it
/// takes the panel. Nothing without `on_place`.
fn grab<'a, A: 'static>(
    part: Element<'a, A>,
    handle: Handle,
    place: Option<Rect>,
    size: (f32, f32),
    min_size: (f32, f32),
    on_place: &Option<Callback<A, Rect>>,
) -> Element<'a, A> {
    let Some(on_place) = on_place.clone() else {
        return part;
    };
    let part = part.on_pointer_drag(move |app: &mut A, drag: PointerDrag| {
        let area = logical_area(&drag);
        let current = place.unwrap_or_else(|| centered(area, size));
        on_place(app, dragged(current, handle, &drag, area, min_size));
    });
    match handle {
        Handle::Header => part,
        Handle::Sides(sides) => part.cursor(sides.cursor()),
    }
}

/// A row of `children` with no gap between them, as a panel's edges and
/// the room around it need.
fn tight_row<'a, A>(children: impl IntoIterator<Item = Element<'a, A>>) -> Element<'a, A> {
    row(children).gap(Space::Px(0.0))
}

/// The area `drag` was drawn in, in logical pixels, at the origin.
fn logical_area(drag: &PointerDrag) -> Rect {
    let scale = drag.scale as f32;
    Rect::new(0.0, 0.0, drag.area.width / scale, drag.area.height / scale)
}

/// Where a panel of `size` centered in `area` is.
fn centered(area: Rect, (width, height): (f32, f32)) -> Rect {
    Rect::new(
        ((area.width - width) / 2.0).max(0.0),
        ((area.height - height) / 2.0).max(0.0),
        width,
        height,
    )
}

/// Where `drag` of `handle` takes a panel at `current`, inside `area` and
/// no smaller than `min_size`. The handle's top left goes where the
/// pointer is less where it was pressed on the handle, which holds however
/// far the panel moved since the handle was drawn.
fn dragged(
    current: Rect,
    handle: Handle,
    drag: &PointerDrag,
    area: Rect,
    (min_width, min_height): (f32, f32),
) -> Rect {
    let scale = drag.scale as f32;
    let to = Point::new(
        (drag.origin.x + drag.point.x - drag.start.x - drag.area.x) / scale,
        (drag.origin.y + drag.point.y - drag.start.y - drag.area.y) / scale,
    );
    let (mut left, mut top) = (current.x, current.y);
    let (mut right, mut bottom) = (left + current.width, top + current.height);
    match handle {
        Handle::Header => {
            // The header sits inside the top and left edges.
            left = hold(to.x - EDGE, 0.0, area.width - current.width);
            top = hold(to.y - EDGE, 0.0, area.height - current.height);
            right = left + current.width;
            bottom = top + current.height;
        }
        Handle::Sides(sides) => {
            if sides.left {
                left = hold(to.x, 0.0, right - min_width);
            }
            if sides.right {
                right = hold(to.x + EDGE, left + min_width, area.width);
            }
            if sides.top {
                top = hold(to.y, 0.0, bottom - min_height);
            }
            if sides.bottom {
                bottom = hold(to.y + EDGE, top + min_height, area.height);
            }
        }
    }
    Rect::new(left, top, right - left, bottom - top)
}

/// `value` no larger than `high`, then no smaller than `low`: `low` wins
/// when they cross, as when a panel is larger than its area.
fn hold(value: f32, low: f32, high: f32) -> f32 {
    value.min(high).max(low)
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use accesskit::Role;

    use super::*;
    use crate::testing::TreeWindow;
    use crate::view::overlay;
    use crate::{App, Element, Input, WindowId};

    /// An app showing one panel over its window, its place its own.
    struct Probe {
        /// How many times its close button was pressed.
        closed: usize,
        /// Where the panel is, once moved.
        place: Option<Rect>,
        /// The colors it is drawn in.
        theme: Theme,
    }

    impl App for Probe {
        fn view(&self, _window: WindowId) -> Element<'_, Self> {
            let panel = floating("Panel", text("body"))
                .place(self.place)
                .size(200.0, 100.0)
                .min_size(120.0, 80.0)
                .on_place(|probe: &mut Self, place| probe.place = Some(place))
                .on_close(|probe: &mut Self| probe.closed += 1);
            column(Vec::new()).grow(1.0).overlay(overlay(panel).modal())
        }

        fn theme(&self) -> &Theme {
            &self.theme
        }
    }

    /// A window 400 by 300 pixels showing the panel, `place` its place.
    fn window(place: Option<Rect>) -> TreeWindow<Probe> {
        let probe = Probe {
            closed: 0,
            place,
            theme: Theme::dark(),
        };
        TreeWindow::new(probe, "t", 400, 300)
    }

    /// The panel's place after a drag from `from` to `to`.
    fn drag(window: &mut TreeWindow<Probe>, from: Point, to: Point) -> Rect {
        window.drag(from, to);
        window.app().place.expect("the drag placed the panel")
    }

    #[test]
    fn test_dragging_the_header_moves_a_centered_panel_with_the_pointer() {
        let mut window = window(None);
        // Centered, the panel spans 100..300 across and 100..200 down.
        let place = drag(
            &mut window,
            Point::new(150.0, 112.0),
            Point::new(90.0, 62.0),
        );
        assert_eq!(place, Rect::new(40.0, 50.0, 200.0, 100.0));
    }

    #[test]
    fn test_a_moved_panel_stays_inside_the_window() {
        let mut window = window(Some(Rect::new(40.0, 50.0, 200.0, 100.0)));
        let place = drag(
            &mut window,
            Point::new(60.0, 62.0),
            Point::new(390.0, 290.0),
        );
        assert_eq!(place, Rect::new(200.0, 200.0, 200.0, 100.0));
        let place = drag(
            &mut window,
            Point::new(220.0, 212.0),
            Point::new(-50.0, -50.0),
        );
        assert_eq!(place, Rect::new(0.0, 0.0, 200.0, 100.0));
    }

    #[test]
    fn test_the_bottom_right_corner_resizes_down_to_the_least_size() {
        let mut window = window(Some(Rect::new(40.0, 50.0, 200.0, 100.0)));
        let corner = Point::new(237.0, 147.0);
        let place = drag(&mut window, corner, Point::new(287.0, 187.0));
        assert_eq!(place, Rect::new(40.0, 50.0, 250.0, 140.0));
        let place = drag(&mut window, Point::new(287.0, 187.0), Point::new(0.0, 0.0));
        assert_eq!(place, Rect::new(40.0, 50.0, 120.0, 80.0));
    }

    #[test]
    fn test_the_left_edge_resizes_keeping_the_right_edge() {
        let mut window = window(Some(Rect::new(40.0, 50.0, 200.0, 100.0)));
        let place = drag(
            &mut window,
            Point::new(42.0, 100.0),
            Point::new(12.0, 100.0),
        );
        assert_eq!(place, Rect::new(10.0, 50.0, 230.0, 100.0));
    }

    #[test]
    fn test_an_edge_shows_a_resize_pointer_and_the_body_the_arrow() {
        let mut window = window(Some(Rect::new(40.0, 50.0, 200.0, 100.0)));
        window.send(&Input::PointerMoved(Point::new(237.0, 147.0)));
        assert_eq!(window.window().cursor(), Some(CursorIcon::NwseResize));
        window.send(&Input::PointerMoved(Point::new(140.0, 120.0)));
        assert_eq!(window.window().cursor(), Some(CursorIcon::Default));
    }

    #[test]
    fn test_the_close_button_is_named_by_the_theme_and_a_click_closes() {
        let mut window = window(Some(Rect::new(40.0, 50.0, 200.0, 100.0)));
        let close = Theme::dark().strings.close.to_string();
        window.click(Role::Button, &close);
        assert_eq!(window.app().closed, 1);
        assert_eq!(
            window.app().place,
            Some(Rect::new(40.0, 50.0, 200.0, 100.0))
        );
    }
}
