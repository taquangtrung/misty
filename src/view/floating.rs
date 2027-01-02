//! [`floating`]: a box over the window holding any elements, which the
//! user moves by its header and resizes by its edges and corners: a print
//! dialog, an inspector. Made into an [`Overlay`] it is a modal dialog
//! that takes the keys its elements leave: Esc closes it
//! ([`Floating::on_close`]), Alt and an arrow move it a step, and
//! Alt+Shift and an arrow move its right or bottom edge a step. Made into
//! an [`Element`] it is a plain box, for a layer the app builds itself.
//!
//! It starts centered, [`Floating::size`] in size, and misty keeps where
//! the user takes it until it goes, held inside the area the window's tree
//! is drawn in and to [`Floating::min_size`]. [`Floating::on_place`]
//! reports each move, in logical pixels from the area's top left, for the
//! app to save, and [`Floating::place`] puts the panel where the app says.
//! [`Floating::pinned`] makes one that stays put.
//!
//! The body takes the room under the header; make it scroll
//! ([`Element::scroll`]) when it may not fit. [`Floating::on_close`] puts
//! a close button at the header's right. [`Floating::action`] adds buttons
//! to a footer under the body, at its right in the order added (the main
//! action last, as desktops place it), and [`Floating::footer`] puts the
//! app's own elements at its left.

use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;

use super::super::app::access::AccessAction;
use super::super::app::control::MeasureCx;
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::widget::Widget;
use super::super::base::cursor::CursorIcon;
use super::super::base::geometry::{Point, Rect};
use super::super::base::key::{Key, KeyCode, Mods};
use super::super::base::theme::{POPUP_TITLE_INSET_X, Theme, ThemeToken};
use super::super::render::layout::Align;
use super::super::widgets::close_button::CloseButtonResponse;
use super::super::widgets::popup_frame::{FrameHeaderBar, FrameHeaderProps, frame_header_height};
use super::controls::{Callback, call};
use super::element::{Element, Kind, Overlay, column, overlay, row};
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

/// The room above and below the footer, and between its parts, in logical
/// pixels.
const FOOTER_PAD_Y: f32 = 8.0;
const FOOTER_GAP: f32 = 8.0;

/// How far Alt and an arrow move a panel, or Alt+Shift and an arrow its
/// edge, in logical pixels.
const KEY_STEP: f32 = 16.0;

// ========================================================================
// Data Structures
// ========================================================================

/// A box over the window that the user moves and resizes, made by
/// [`floating`].
pub struct Floating<'a, A> {
    /// The buttons at its footer's right, in order.
    actions: Vec<Element<'a, A>>,
    /// What it holds under its header.
    body: Element<'a, A>,
    /// The app's elements at its footer's left, if any.
    footer: Option<Element<'a, A>>,
    /// The app's element in its header in place of the title, if any.
    header: Option<Element<'a, A>>,
    /// Whether a line sets its header off from its body.
    header_line: bool,
    /// What its close button's tooltip says, if anything.
    close_tip: Option<&'a str>,
    /// The name the app gave it, if any.
    id: Option<Cow<'a, str>>,
    /// What its close button runs, if it has one.
    on_close: Option<Callback<A, ()>>,
    /// Where it is, and how it is moved and resized.
    placing: Placing<A>,
    /// What its header says.
    title: &'a str,
}

/// Where a panel is, and how it is moved and resized.
struct Placing<A> {
    /// What misty keeps of it between rebuilds.
    kept: PlaceSlot,
    /// The smallest it is resized to, in logical pixels.
    min_size: (f32, f32),
    /// What a move or a resize runs, with the new place.
    on_place: Option<Callback<A, Rect>>,
    /// Whether the app keeps the user from moving and resizing it.
    pinned: bool,
    /// Where the app put it, if it did.
    place: Option<Rect>,
    /// Its share (0 to 1) of the area across and down until it is moved,
    /// in place of `size`, if the app said.
    share: Option<(f32, f32)>,
    /// Its size until it is moved.
    size: (f32, f32),
}

/// What a panel's callbacks and the store share of where the user took it.
pub(crate) type PlaceSlot = Rc<Cell<KeptPlace>>;

/// What misty keeps of a panel between rebuilds.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct KeptPlace {
    /// How far the handle held by the drag under way is from the panel's
    /// top left, in logical pixels.
    grip: Option<Point>,
    /// Where the user took the panel, in logical pixels, unless the app
    /// places it.
    place: Option<Rect>,
}

/// A panel's header as an element: every popup's header
/// ([`FrameHeaderBar`]), its title, its line, and its close button.
struct Header<'a, A> {
    /// What its close button's tooltip says, if anything.
    close_tip: Option<&'a str>,
    /// Whether it holds the close button alone, the app's element beside
    /// it taking the rest of the header.
    compact: bool,
    /// Whether a line sets it off from the body.
    line: bool,
    /// What its close button runs, if it has one.
    on_close: Option<Callback<A, ()>>,
    /// What it says.
    title: &'a str,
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

impl<'a, A> Floating<'a, A> {
    /// The panel at `place`, in logical pixels from the area's top left,
    /// whatever misty keeps: the last [`Floating::on_place`] the app
    /// stored. Without [`Floating::on_place`] it stays there. `None`
    /// leaves the place to misty: centered until the user moves it.
    pub fn place(mut self, place: Option<Rect>) -> Self {
        self.placing.place = place;
        self
    }

    /// The panel fixed where it is: the user neither moves nor resizes
    /// it, and Alt and the arrows go on to the app.
    pub fn pinned(mut self) -> Self {
        self.placing.pinned = true;
        self
    }

    /// The panel named `name`, as [`Element::id`] names an element: two
    /// panels shown in turn over one element each keep their own place.
    pub fn id(self, name: impl Into<Cow<'a, str>>) -> Self {
        Self {
            id: Some(name.into()),
            ..self
        }
    }

    /// The panel `width` by `height` logical pixels while it has no
    /// place. Without one it is 480 by 360.
    pub fn size(mut self, width: f32, height: f32) -> Self {
        self.placing.size = (width, height);
        self
    }

    /// The panel a `width` and `height` share (0 to 1) of the area while
    /// it has no place, growing and shrinking with the window, in place
    /// of [`Floating::size`]: a popup over the whole window.
    pub fn share(mut self, width: f32, height: f32) -> Self {
        self.placing.share = Some((width.clamp(0.0, 1.0), height.clamp(0.0, 1.0)));
        self
    }

    /// The panel resized no smaller than `width` by `height` logical
    /// pixels. Without one, 160 by 96.
    pub fn min_size(mut self, width: f32, height: f32) -> Self {
        self.placing.min_size = (width, height);
        self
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

    /// The panel with `button` at its footer's right, after those added
    /// before: add the main action last.
    pub fn action(mut self, button: impl Into<Element<'a, A>>) -> Self {
        self.actions.push(button.into());
        self
    }

    /// The panel with `element` across its header in place of the title,
    /// up to the close button: a strip of tabs. The header's color, a
    /// bar's ([`Theme::surface`]), and its line run under the element and
    /// the button alike, so an element that fills itself should fill with
    /// that color.
    pub fn header(self, element: impl Into<Element<'a, A>>) -> Self {
        Self {
            header: Some(element.into()),
            ..self
        }
    }

    /// The panel's close button saying `tip` under the pointer: what it
    /// does, and its key.
    pub fn close_tip(self, tip: &'a str) -> Self {
        Self {
            close_tip: Some(tip),
            ..self
        }
    }

    /// The panel with no line under its header: for a body that starts
    /// with a bordered field (a gallery's filter), whose border sets the
    /// header off already.
    pub fn without_header_line(self) -> Self {
        Self {
            header_line: false,
            ..self
        }
    }

    /// The panel with `element` at its footer's left, taking the room the
    /// actions leave: a field, a note.
    pub fn footer(self, element: impl Into<Element<'a, A>>) -> Self {
        Self {
            footer: Some(element.into()),
            ..self
        }
    }

    /// What runs on the app's state, with the panel's new place, on each
    /// move of the pointer dragging its header or an edge, and each key
    /// moving or resizing it: save it, and hand it to [`Floating::place`]
    /// to open the panel there again. Without one misty alone keeps it.
    pub fn on_place(mut self, apply: impl Fn(&mut A, Rect) + 'static) -> Self {
        self.placing.on_place = Some(Rc::new(apply));
        self
    }

    /// Where the panel's place is kept, for the store to carry over from
    /// one rebuild to the next.
    pub(crate) fn slot(&self) -> PlaceSlot {
        Rc::clone(&self.placing.kept)
    }
}

impl<'a, A: 'static> Floating<'a, A> {
    /// The elements that draw the panel in `area`, in logical pixels, once
    /// the store has put what it keeps in the panel's slot.
    pub(crate) fn build(self, area: Rect) -> Element<'a, A> {
        let Floating {
            actions,
            body,
            close_tip,
            footer,
            header: app_header,
            header_line,
            id: _,
            on_close,
            placing,
            title,
        } = self;
        placing.yield_to_app();
        let place = placing.placed(area);
        let (width, height) = place.map_or(placing.size, |place| (place.width, place.height));
        // Every popup's header, as a picker's heading is: its height, title,
        // line, and close button the frame's.
        let frame_header = Element::new(Kind::Control(Box::new(Header {
            close_tip,
            compact: app_header.is_some(),
            line: header_line,
            on_close,
            title,
        })));
        // The app's header beside the close button, both on one band, or
        // every popup's.
        let header = match app_header {
            // As tall as every popup's header, whatever the element
            // measures.
            Some(app_header) => tight_row([app_header.grow(1.0), frame_header])
                .align(Align::Stretch)
                .header_band(header_line),
            None => frame_header,
        };
        let movable = placing.is_movable();
        let edge = Extent::Px(EDGE);
        let header = match movable {
            true => grab(header, Handle::Header, &placing),
            false => header,
        };
        let footer = (footer.is_some() || !actions.is_empty()).then(|| {
            let start = footer.unwrap_or_else(|| column(Vec::new()));
            row([start.grow(1.0)].into_iter().chain(actions))
                .gap(Space::Px(FOOTER_GAP))
                .padding_px(POPUP_TITLE_INSET_X, FOOTER_PAD_Y)
        });
        let inside = [header]
            .into_iter()
            .chain([body.grow(1.0)])
            .chain(footer.into_iter().flat_map(|footer| [divider(), footer]));
        // Inside the box's line, as a popup's header and content are.
        let visible = column(inside)
            .inside_border()
            .background(ThemeToken::Raised)
            .border(ThemeToken::Border)
            .lifted();
        let boxed = match movable {
            // The edges it is resized by ring the box unseen, outside its
            // line, as a desktop window's do: the box looks as a fixed one.
            true => {
                let grip = |sides, part: Element<'a, A>| grab(part, Handle::Sides(sides), &placing);
                let across = |sides| grip(sides, column(Vec::new()).height(edge).grow(1.0));
                let down = |sides| grip(sides, column(Vec::new()).width(edge));
                let corner = |sides| grip(sides, column(Vec::new()).width(edge).height(edge));
                let top = tight_row([
                    corner(Sides::TOP_LEFT),
                    across(Sides::TOP),
                    corner(Sides::TOP_RIGHT),
                ]);
                let middle = tight_row([down(Sides::LEFT), visible.grow(1.0), down(Sides::RIGHT)])
                    .align(Align::Stretch);
                let bottom = tight_row([
                    corner(Sides::BOTTOM_LEFT),
                    across(Sides::BOTTOM),
                    corner(Sides::BOTTOM_RIGHT),
                ]);
                column([top, middle.grow(1.0), bottom])
            }
            false => visible,
        };
        let filler = || column(Vec::new()).grow(1.0);
        if let (None, Some((across, down))) = (place, placing.share) {
            let boxed = boxed
                .width(Extent::Fraction(across))
                .height(Extent::Fraction(1.0));
            let middle = tight_row([filler(), boxed, filler()]).height(Extent::Fraction(down));
            return column([filler(), middle, filler()]);
        }
        let boxed = boxed
            .width(Extent::Px(width))
            .height(Extent::Px(height))
            .shrink(0.0);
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

impl<'a, A: 'static> From<Floating<'a, A>> for Element<'a, A> {
    fn from(mut panel: Floating<'a, A>) -> Self {
        let id = panel.id.take();
        let element = Element::new(Kind::Floating(Box::new(panel)));
        match id {
            Some(id) => element.id(id),
            None => element,
        }
    }
}

impl<'a, A: 'static> From<Floating<'a, A>> for Overlay<'a, A> {
    fn from(panel: Floating<'a, A>) -> Self {
        let (on_close, placing) = (panel.on_close.clone(), panel.placing.clone());
        let on_key = move |key: Key, area: Rect, scale: f64| -> Option<Call<A>> {
            if key == Key::new(KeyCode::Esc, Mods::NONE) {
                let on_close = on_close.clone()?;
                return Some(Box::new(move |app: &mut A| on_close(app, ())));
            }
            if !placing.is_movable() {
                return None;
            }
            let area = logical_area(area, scale);
            let stepped = stepped(placing.current(area), key, area, placing.min_size)?;
            let placing = placing.clone();
            Some(Box::new(move |app: &mut A| placing.settle(app, stepped)))
        };
        let mut layer = overlay(Element::from(panel)).modal();
        layer.on_key = Some(Rc::new(on_key));
        layer
    }
}

// ========================================================================
// Close Implementations
// ========================================================================

impl<A: 'static> Spec<A> for Header<'_, A> {
    type Widget = FrameHeaderBar;

    const KIND: &'static str = "frame_header";

    fn create(&self) -> FrameHeaderBar {
        FrameHeaderBar::default()
    }

    fn props<'b>(&'b self, _name: Option<&'b str>) -> FrameHeaderProps<'b> {
        FrameHeaderProps {
            closable: self.on_close.is_some(),
            line: self.line,
            on_band: self.compact,
            title: self.title,
        }
    }

    fn call(&self, (): ()) -> Option<Call<A>> {
        call(self.on_close.as_ref(), ())
    }

    fn draw(
        &self,
        widget: &mut FrameHeaderBar,
        frame: &mut Frame,
        rect: Rect,
        theme: &Theme,
    ) -> Drawn {
        widget.draw(frame, rect, theme).into()
    }

    fn describe(&self, widget: &FrameHeaderBar, frame: &mut Frame, id: FocusId) {
        widget.access(frame, id);
    }

    fn tips(&self, widget: &FrameHeaderBar) -> Vec<(Rect, String)> {
        match (widget.close_at(), self.close_tip) {
            (Some(close), Some(tip)) => vec![(close, tip.to_owned())],
            _ => Vec::new(),
        }
    }

    /// Beside the app's header, as wide as it is tall: the close button
    /// and the room around it.
    fn natural_width(&self, frame: &Frame, theme: &Theme) -> Option<f32> {
        self.compact
            .then(|| frame_header_height(&MeasureCx::new(frame, theme)))
    }

    fn act(
        &self,
        widget: &mut FrameHeaderBar,
        id: FocusId,
        action: AccessAction,
    ) -> Option<CloseButtonResponse> {
        Some(widget.access_action(id, action))
    }
}

// ========================================================================
// Placing Implementations
// ========================================================================

impl<A> Placing<A> {
    /// Whether the user moves and resizes the panel: not one pinned, nor
    /// one the app places without hearing of moves.
    fn is_movable(&self) -> bool {
        !self.pinned && (self.place.is_none() || self.on_place.is_some())
    }

    /// Drops the place misty keeps while the app gives one, so the panel
    /// is centered again once the app gives none.
    fn yield_to_app(&self) {
        if self.place.is_some() {
            self.kept.set(KeptPlace {
                place: None,
                ..self.kept.get()
            });
        }
    }

    /// Where the app or the user put the panel, if either did. A kept
    /// place is held inside `area`, so a window made smaller does not
    /// leave the panel out of reach.
    fn placed(&self, area: Rect) -> Option<Rect> {
        self.place
            .or_else(|| self.kept.get().place.map(|place| held_inside(place, area)))
    }

    /// Where the panel is in `area`.
    fn current(&self, area: Rect) -> Rect {
        self.placed(area).unwrap_or_else(|| {
            let size = self.share.map_or(self.size, |(across, down)| {
                (area.width * across, area.height * down)
            });
            centered(area, size)
        })
    }

    /// Keeps `place` as where the user took the panel, and tells the app.
    fn settle(&self, app: &mut A, place: Rect) {
        self.kept.set(KeptPlace {
            place: Some(place),
            ..self.kept.get()
        });
        if let Some(on_place) = &self.on_place {
            on_place(app, place);
        }
    }

    /// Moves or resizes the panel as `drag` of `handle` says.
    fn follow(&self, app: &mut A, handle: Handle, drag: &PointerDrag) {
        let area = logical_area(drag.area, drag.scale);
        let current = self.current(area);
        let kept = self.kept.get();
        // A click leaves the panel as it is, centered if it was.
        if kept.grip.is_none() && drag.point == drag.start {
            return;
        }
        // Measured once a drag: the panel moves on before the handle is
        // drawn again.
        let grip = kept.grip.unwrap_or_else(|| {
            let scale = drag.scale as f32;
            Point::new(
                (drag.origin.x - drag.area.x) / scale - current.x,
                (drag.origin.y - drag.area.y) / scale - current.y,
            )
        });
        self.kept.set(KeptPlace {
            grip: (!drag.done).then_some(grip),
            ..kept
        });
        self.settle(
            app,
            dragged(current, handle, grip, drag, area, self.min_size),
        );
    }
}

/// By hand, since a derive would ask the app's state to be `Clone`.
impl<A> Clone for Placing<A> {
    fn clone(&self) -> Self {
        Self {
            kept: Rc::clone(&self.kept),
            on_place: self.on_place.clone(),
            ..*self
        }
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
/// 360 logical pixels, until the user moves or resizes it.
pub fn floating<'a, A>(title: &'a str, body: impl Into<Element<'a, A>>) -> Floating<'a, A> {
    Floating {
        body: body.into(),
        actions: Vec::new(),
        close_tip: None,
        footer: None,
        header: None,
        header_line: true,
        id: None,
        on_close: None,
        placing: Placing {
            kept: PlaceSlot::default(),
            min_size: DEFAULT_MIN_SIZE,
            on_place: None,
            pinned: false,
            place: None,
            share: None,
            size: DEFAULT_SIZE,
        },
        title,
    }
}

/// `part` of the panel `placing` places, dragged as `handle` says.
fn grab<'a, A: 'static>(
    part: Element<'a, A>,
    handle: Handle,
    placing: &Placing<A>,
) -> Element<'a, A> {
    let placing = placing.clone();
    let part = part.on_pointer_drag(move |app: &mut A, drag: PointerDrag| {
        placing.follow(app, handle, &drag);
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

/// `area`, in physical pixels at `scale`, in logical pixels at the origin.
pub(crate) fn logical_area(area: Rect, scale: f64) -> Rect {
    let scale = scale as f32;
    Rect::new(0.0, 0.0, area.width / scale, area.height / scale)
}

/// `place` moved to lie inside `area`, its size kept.
fn held_inside(place: Rect, area: Rect) -> Rect {
    Rect::new(
        hold(place.x, 0.0, area.width - place.width),
        hold(place.y, 0.0, area.height - place.height),
        place.width,
        place.height,
    )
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
/// far the panel moved since the handle was drawn; `grip` is how far the
/// handle is from the panel's top left.
fn dragged(
    current: Rect,
    handle: Handle,
    grip: Point,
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
            left = hold(to.x - grip.x, 0.0, area.width - current.width);
            top = hold(to.y - grip.y, 0.0, area.height - current.height);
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

/// Where `key` takes a panel at `current` inside `area`: Alt and an arrow
/// move it a step that way, Alt+Shift and an arrow move its right or
/// bottom edge a step, held inside the area and to `min_size`. `None` for
/// any other key.
fn stepped(
    current: Rect,
    key: Key,
    area: Rect,
    (min_width, min_height): (f32, f32),
) -> Option<Rect> {
    let (dx, dy) = match key.code {
        KeyCode::Down => (0.0, KEY_STEP),
        KeyCode::Left => (-KEY_STEP, 0.0),
        KeyCode::Right => (KEY_STEP, 0.0),
        KeyCode::Up => (0.0, -KEY_STEP),
        _ => return None,
    };
    let Rect {
        x,
        y,
        width,
        height,
    } = current;
    match key.mods {
        Mods::ALT => Some(Rect::new(
            hold(x + dx, 0.0, area.width - width),
            hold(y + dy, 0.0, area.height - height),
            width,
            height,
        )),
        mods if mods == Mods::ALT | Mods::SHIFT => Some(Rect::new(
            x,
            y,
            hold(width + dx, min_width, area.width - x),
            hold(height + dy, min_height, area.height - y),
        )),
        _ => None,
    }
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
    use std::cell::RefCell;

    use accesskit::Role;

    use super::*;
    use crate::base::theme::POPUP_TITLE_SCALE;
    use crate::testing::TreeWindow;
    use crate::view::element::text;
    use crate::view::{button, canvas};
    use crate::widgets::{TabStrip, TabStyle};
    use crate::{App, ButtonInput, Element, Input, PointerButton, WindowId};

    /// An app showing one panel over its window, its place its own.
    struct Probe {
        /// How many times its footer's button was pressed.
        applied: usize,
        /// How many times it was closed.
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
                .on_close(|probe: &mut Self| probe.closed += 1)
                .action(button("Apply").on_click(|probe: &mut Self| probe.applied += 1));
            column(Vec::new()).grow(1.0).overlay(panel)
        }

        fn theme(&self) -> &Theme {
            &self.theme
        }
    }

    /// A window 400 by 300 pixels showing the panel, `place` its place.
    fn window(place: Option<Rect>) -> TreeWindow<Probe> {
        let probe = Probe {
            applied: 0,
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

    thread_local! {
        /// How tall the app's header was drawn last.
        static HEADER_HEIGHT: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
    }

    /// An app showing a panel whose header is its own: a strip's words.
    struct Strip {
        /// How many times it was closed.
        closed: usize,
        /// The colors it is drawn in.
        theme: Theme,
    }

    impl App for Strip {
        fn view(&self, _window: WindowId) -> Element<'_, Self> {
            let header = canvas(|_: &mut Frame, room: Rect, _: &Theme| {
                HEADER_HEIGHT.with(|height| height.set(room.height));
            });
            let panel = floating("Unseen", text("body"))
                .header(
                    row([text("Tab one").into(), Element::from(header).grow(1.0)])
                        .align(Align::Stretch),
                )
                .close_tip("Hide (C-j)")
                .place(Some(Rect::new(40.0, 50.0, 200.0, 100.0)))
                .on_close(|strip: &mut Self| strip.closed += 1);
            column(Vec::new()).grow(1.0).overlay(panel)
        }

        fn theme(&self) -> &Theme {
            &self.theme
        }
    }

    thread_local! {
        /// Where the bare panel's body was drawn last.
        static BODY: Cell<Rect> = const { Cell::new(Rect::new(0.0, 0.0, 0.0, 0.0)) };
    }

    /// An app showing a panel it keeps no place for, as `dress` makes it.
    struct Bare {
        /// What it asks of the panel.
        dress: fn(Floating<'static, Self>) -> Floating<'static, Self>,
        /// Whether the panel shows.
        shown: bool,
        /// The colors it is drawn in.
        theme: Theme,
    }

    impl App for Bare {
        fn view(&self, _window: WindowId) -> Element<'_, Self> {
            let body = canvas(|_: &mut Frame, room: Rect, _: &Theme| {
                BODY.with(|body| body.set(room));
            });
            let panel = (self.dress)(floating("Panel", body).size(200.0, 100.0));
            let root = column(Vec::new()).grow(1.0);
            match self.shown {
                true => root.overlay(panel),
                false => root,
            }
        }

        fn theme(&self) -> &Theme {
            &self.theme
        }
    }

    /// A window 400 by 300 pixels showing a panel as `dress` makes it.
    fn bare(dress: fn(Floating<'static, Bare>) -> Floating<'static, Bare>) -> TreeWindow<Bare> {
        let bare = Bare {
            dress,
            shown: true,
            theme: Theme::dark(),
        };
        TreeWindow::new(bare, "t", 400, 300)
    }

    /// Where the bare panel's body was drawn last.
    fn body() -> Rect {
        BODY.with(Cell::get)
    }

    /// `rect` moved by `x` and `y` and grown by `width` and `height`.
    fn changed(rect: Rect, x: f32, y: f32, width: f32, height: f32) -> Rect {
        Rect::new(
            rect.x + x,
            rect.y + y,
            rect.width + width,
            rect.height + height,
        )
    }

    #[test]
    fn test_a_panel_the_app_keeps_no_place_for_moves_and_resizes() {
        let mut window = bare(|panel| panel);
        let start = body();
        // Centered, the panel spans 100..300 across and 100..200 down.
        window.drag(Point::new(150.0, 112.0), Point::new(90.0, 62.0));
        assert_eq!(body(), changed(start, -60.0, -50.0, 0.0, 0.0), "dragged");
        window.press("M-<right>");
        assert_eq!(body(), changed(start, -44.0, -50.0, 0.0, 0.0), "stepped");
        window.press("M-S-<down>");
        assert_eq!(body(), changed(start, -44.0, -50.0, 0.0, 16.0), "grown");
        // Its bottom right corner is now at 256, 166.
        window.drag(Point::new(253.0, 163.0), Point::new(273.0, 173.0));
        assert_eq!(body(), changed(start, -44.0, -50.0, 20.0, 26.0), "resized");
    }

    #[test]
    fn test_a_panel_sharing_the_area_keeps_its_size_when_moved() {
        // 320 by 240 at 40, 30.
        let mut window = bare(|panel| panel.share(0.8, 0.8));
        let start = body();
        window.drag(Point::new(150.0, 45.0), Point::new(160.0, 50.0));
        assert_eq!(body(), changed(start, 10.0, 5.0, 0.0, 0.0));
        let mut window = bare(|panel| panel.share(0.8, 0.8));
        window.press("M-<right>");
        assert_eq!(body(), changed(start, 16.0, 0.0, 0.0, 0.0));
    }

    #[test]
    fn test_a_click_on_the_header_leaves_a_panel_sharing_the_area() {
        let mut window = bare(|panel| panel.share(0.8, 0.8));
        let start = body();
        window.click_at(Point::new(150.0, 45.0), PointerButton::Left);
        window.resize(800, 300);
        assert_eq!(body(), changed(start, 40.0, 0.0, 320.0, 0.0));
    }

    #[test]
    fn test_a_pinned_panel_and_one_the_app_only_places_stay_put() {
        let pinned: fn(Floating<'static, Bare>) -> _ = |panel| panel.pinned().on_place(|_, _| {});
        let placed: fn(Floating<'static, Bare>) -> _ =
            |panel| panel.place(Some(Rect::new(100.0, 100.0, 200.0, 100.0)));
        for dress in [pinned, placed] {
            let mut window = bare(dress);
            let start = body();
            window.drag(Point::new(150.0, 112.0), Point::new(90.0, 62.0));
            window.drag(Point::new(299.0, 199.0), Point::new(350.0, 250.0));
            window.press("M-<right>");
            assert_eq!(body(), start);
        }
    }

    #[test]
    fn test_a_moved_panel_closed_and_shown_again_is_centered() {
        let mut window = bare(|panel| panel);
        let start = body();
        window.press("M-<right>");
        assert_ne!(body(), start);
        window.update(|bare| bare.shown = false);
        window.update(|bare| bare.shown = true);
        assert_eq!(body(), start);
    }

    #[test]
    fn test_a_moved_panel_stays_in_a_window_made_smaller_and_returns() {
        let mut window = bare(|panel| panel);
        window.drag(Point::new(150.0, 112.0), Point::new(390.0, 290.0));
        let moved = body();
        // The panel spans 200..400 across and 200..300 down.
        window.resize(300, 220);
        assert_eq!(body(), changed(moved, -100.0, -80.0, 0.0, 0.0));
        window.resize(400, 300);
        assert_eq!(body(), moved);
        // A step goes on from where the panel shows, not from where it was.
        window.resize(300, 220);
        window.press("M-<left>");
        assert_eq!(body(), changed(moved, -116.0, -80.0, 0.0, 0.0));
    }

    #[test]
    fn test_a_panel_follows_every_move_of_a_drag_between_two_frames() {
        let mut window = bare(|panel| panel);
        let start = body();
        let from = Point::new(150.0, 112.0);
        window.send(&Input::PointerMoved(from));
        let press = ButtonInput::press(PointerButton::Left, from);
        window.send(&Input::PointerButton(press));
        for x in [140.0, 130.0, 120.0] {
            window.send_undrawn(&Input::PointerMoved(Point::new(x, 112.0)));
        }
        let release = ButtonInput::release(PointerButton::Left, Point::new(120.0, 112.0));
        window.send(&Input::PointerButton(release));
        assert_eq!(body(), changed(start, -30.0, 0.0, 0.0, 0.0));
    }

    #[test]
    fn test_a_panel_whose_place_the_app_takes_back_is_centered() {
        let mut window = window(None);
        let start = window.center(Role::Button, "Close");
        window.press("M-<right>");
        assert_ne!(window.center(Role::Button, "Close"), start);
        window.update(|probe| probe.place = None);
        assert_eq!(window.center(Role::Button, "Close"), start);
    }

    #[test]
    fn test_the_app_s_header_takes_the_title_s_place_beside_the_close_button() {
        let strip = Strip {
            closed: 0,
            theme: Theme::dark(),
        };
        let mut window = TreeWindow::new(strip, "t", 400, 300);
        let header = MeasureCx::new(window.frame(), &Theme::dark());
        assert_eq!(
            HEADER_HEIGHT.with(std::cell::Cell::get),
            frame_header_height(&header),
            "the app's header as tall as every popup's"
        );
        let drawn = window.drawn_text().join("\n");
        assert!(drawn.contains("Tab one"), "{drawn}");
        assert!(!drawn.contains("Unseen"), "no title: {drawn}");
        let close = window.center(Role::Button, "Close");
        assert!(close.x > 200.0, "at the header's right end: {close:?}");
        window.send(&Input::PointerMoved(close));
        window.advance(std::time::Duration::from_secs(1));
        let shown = window.ui_text();
        assert!(shown.contains("Tooltip \"Hide (C-j)\""), "{shown}");
        window.click(Role::Button, "Close");
        assert_eq!(window.app().closed, 1);
    }

    #[test]
    fn test_the_panel_floats_on_the_shadow_every_popup_casts() {
        let theme = Theme {
            shape: crate::Shape::MODERN,
            ..Theme::dark()
        };
        let background = theme.background;
        let probe = Probe {
            applied: 0,
            closed: 0,
            place: Some(Rect::new(40.0, 50.0, 200.0, 100.0)),
            theme,
        };
        let mut window = TreeWindow::new(probe, "t", 400, 300);
        let Some(shot) = window.render() else {
            return;
        };
        let below = shot.pixel(140.0, 153.0);
        assert!(
            below.r < background.r && below.g < background.g && below.b < background.b,
            "the shadow darkens below the panel: {below:?} against {background:?}"
        );
    }

    #[test]
    fn test_a_resizable_panel_s_edges_ring_its_box_unseen() {
        // Its box and line sit inside the edges, so nothing but the line
        // lies between the box's edge and what it holds.
        let theme = Theme::dark();
        let raised = theme.raised;
        let probe = Probe {
            applied: 0,
            closed: 0,
            place: Some(Rect::new(40.0, 50.0, 200.0, 100.0)),
            theme,
        };
        let mut window = TreeWindow::new(probe, "t", 400, 300);
        let Some(shot) = window.render() else {
            return;
        };
        let near = |rgb: crate::Rgb| {
            rgb.r.abs_diff(raised.r) < 4
                && rgb.g.abs_diff(raised.g) < 4
                && rgb.b.abs_diff(raised.b) < 4
        };
        assert!(!near(shot.pixel(42.0, 100.0)), "the edge is not the box");
        assert!(
            near(shot.pixel(50.0, 100.0)),
            "the box starts past the edge"
        );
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
        assert_eq!(window.cursor(), Some(CursorIcon::NwseResize));
        window.send(&Input::PointerMoved(Point::new(140.0, 120.0)));
        assert_eq!(window.cursor(), Some(CursorIcon::Default));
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

    #[test]
    fn test_esc_closes_a_panel_and_its_footer_button_runs() {
        let mut window = window(Some(Rect::new(40.0, 50.0, 200.0, 100.0)));
        window.click(Role::Button, "Apply");
        assert_eq!(window.app().applied, 1);
        window.press("<esc>");
        assert_eq!(window.app().closed, 1);
    }

    #[test]
    fn test_alt_arrows_move_a_panel_and_alt_shift_arrows_resize_it_inside_the_window() {
        let mut window = window(None);
        // Centered, the panel spans 100..300 across and 100..200 down.
        window.press("M-<right>");
        assert_eq!(
            window.app().place,
            Some(Rect::new(116.0, 100.0, 200.0, 100.0))
        );
        window.press("M-S-<down>");
        assert_eq!(
            window.app().place,
            Some(Rect::new(116.0, 100.0, 200.0, 116.0))
        );
        window.press("M-S-<left> M-S-<left> M-S-<left> M-S-<left> M-S-<left> M-S-<left>");
        assert_eq!(
            window.app().place,
            Some(Rect::new(116.0, 100.0, 120.0, 116.0)),
            "no narrower than the least width"
        );
        for _ in 0..20 {
            window.press("M-<up>");
        }
        assert_eq!(window.app().place.map(|place| place.y), Some(0.0));
    }

    #[test]
    fn test_the_header_title_is_foreground_emphasized_at_the_title_scale() {
        let window = window(None);
        let theme = Theme::dark();
        let frame = window.frame();
        let run = frame
            .overlay
            .text()
            .iter()
            .flat_map(|segment| &segment.runs)
            .find(|run| run.text == "Panel")
            .expect("the panel draws its title");
        assert_eq!(run.color, theme.foreground);
        assert!(run.face.bold);
        // A run at the base size carries none of its own.
        let base = frame.paragraph_font().size;
        let size = run.style.size.map_or(base, f32::from_bits);
        let expected = base * POPUP_TITLE_SCALE;
        assert!(
            (size - expected).abs() < 0.01,
            "got {size}, expected {expected}"
        );
    }

    /// An app showing a panel whose header and body fill all their room, or
    /// draw nothing.
    struct Banded {
        /// Whether the body fills its room.
        filled: bool,
        /// The strip across the header; an empty header without one.
        strip: Option<RefCell<TabStrip>>,
        /// The colors it is drawn in.
        theme: Theme,
    }

    impl App for Banded {
        fn view(&self, _window: WindowId) -> Element<'_, Self> {
            let header = canvas(|frame: &mut Frame, room: Rect, theme: &Theme| {
                if let Some(strip) = &self.strip {
                    let mut strip = strip.borrow_mut();
                    strip.set_height_ratio(Some(room.height / frame.cell_metrics().height));
                    strip.draw(frame, room, theme);
                }
            });
            let body = canvas(|frame: &mut Frame, room: Rect, theme: &Theme| {
                if self.filled {
                    frame.fill_rect(room, theme.accent);
                }
            });
            let panel = floating("", body)
                .header(header)
                .place(Some(BANDED))
                .on_close(|_: &mut Self| {});
            column(Vec::new()).grow(1.0).overlay(panel)
        }

        fn theme(&self) -> &Theme {
            &self.theme
        }
    }

    /// Where the panel of a [`Banded`] is, in logical pixels.
    const BANDED: Rect = Rect::new(20.0, 20.0, 160.0, 100.0);

    /// The scales a panel's joins are checked at, whole and not.
    const SCALES: [f64; 4] = [1.0, 1.25, 1.5, 2.0];

    /// A theme whose boxes have round corners.
    fn rounded() -> Theme {
        Theme {
            shape: crate::Shape::MODERN,
            ..Theme::dark()
        }
    }

    /// A strip of two tabs, the first in front.
    fn two_tabs() -> RefCell<TabStrip> {
        let mut strip = TabStrip::new().with_tab_style(TabStyle::Underlined);
        let front = strip.push("one");
        strip.push("two");
        strip.activate(front);
        RefCell::new(strip)
    }

    /// Regression: the close button's part of the header showed the panel's
    /// color beside a strip of tabs, past a gap in the header's line.
    #[test]
    fn test_the_app_s_header_and_the_close_button_share_one_color_and_one_line() {
        for (scale, with_strip) in SCALES.iter().flat_map(|&s| [(s, true), (s, false)]) {
            let theme = rounded();
            let banded = Banded {
                filled: false,
                strip: with_strip.then(two_tabs),
                theme: theme.clone(),
            };
            let mut window = TreeWindow::new(banded, "t", 400, 300);
            let Some(snapshot) = window.render_at(scale) else {
                return;
            };
            let case = format!("at scale {scale}, strip {with_strip}");
            let px = |logical: f32| (logical * scale as f32).round();
            let border = theme.shape.border(scale);
            let (left, right) = (px(BANDED.x), px(BANDED.x + BANDED.width));
            // The line is the first row of the border's color at the
            // header's right end, clear of the button and the round corner.
            let edge = right - border - 2.0;
            let line = (1..200)
                .map(|down| px(BANDED.y + 16.0) + down as f32)
                .find(|&y| snapshot.pixel(edge, y) == theme.border)
                .unwrap_or_else(|| panic!("no line {case}"));
            // From past the accent line under the tab in front to the box's
            // edge.
            let front = window.app().strip.as_ref().and_then(|strip| {
                let strip = strip.borrow();
                strip.active().and_then(|tab| strip.tab_rect(tab))
            });
            let start = front.map_or(left + border, |tab| tab.x + tab.width + 1.0);
            for x in start.ceil() as u32..(right - border) as u32 {
                snapshot.assert_pixel(x as f32, line, theme.border, &format!("the line {case}"));
            }
            // Just above the line, under the tabs' titles and the button.
            for x in (right - border - px(60.0)) as u32..(right - border) as u32 {
                let y = line - 1.0;
                snapshot.assert_pixel(x as f32, y, theme.surface, &format!("the bar {case}"));
            }
        }
    }

    /// Regression: a header or a body filling its room squared off the
    /// panel's round corners.
    #[test]
    fn test_what_fills_a_panel_leaves_its_round_corners() {
        for scale in SCALES {
            let theme = rounded();
            let mut full = TreeWindow::new(
                Banded {
                    filled: true,
                    strip: Some(two_tabs()),
                    theme: theme.clone(),
                },
                "t",
                400,
                300,
            );
            let empty = Banded {
                filled: false,
                strip: None,
                theme: theme.clone(),
            };
            let mut empty = TreeWindow::new(empty, "t", 400, 300);
            let (Some(full), Some(empty)) = (full.render_at(scale), empty.render_at(scale)) else {
                return;
            };
            let px = |logical: f32| (logical * scale as f32).round();
            let radius = f32::from(theme.shape.corner_radius) * scale as f32;
            let inner = radius - theme.shape.border(scale);
            let (left, right) = (px(BANDED.x), px(BANDED.x + BANDED.width));
            let (top, bottom) = (px(BANDED.y), px(BANDED.y + BANDED.height));
            let mut checked = 0;
            for down in 0..radius as u32 {
                for across in 0..radius as u32 {
                    let (across, down) = (across as f32, down as f32);
                    let from_center = (radius - across - 0.5).hypot(radius - down - 0.5);
                    // The border and what is outside it, clear of the
                    // pixels its inner edge shares with the fill.
                    if from_center < inner + 1.0 {
                        continue;
                    }
                    checked += 1;
                    for x in [left + across, right - 1.0 - across] {
                        for y in [top + down, bottom - 1.0 - down] {
                            let what = format!("the corner at scale {scale}");
                            full.assert_pixel(x, y, empty.pixel(x, y), &what);
                        }
                    }
                }
            }
            assert!(checked > 0, "some of the corner is outside its curve");
        }
    }
}
