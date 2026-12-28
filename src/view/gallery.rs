//! [`gallery`]: a modal popup of tiles to choose from, as a layer: a
//! [`floating`] panel over the window, a share of its size, holding a
//! [`tile_grid`](super::tile_grid::tile_grid) that fills it. Esc closes it
//! ([`Gallery::on_close`]).
//!
//! [`Gallery::query`] puts a field over the tiles that the user types
//! into: the gallery only reports the text ([`Gallery::on_query`]), and
//! the app shows the tiles it matches, as the gallery has no matcher of
//! its own. While the field has the keyboard, the arrow keys, Page Up,
//! Page Down, `Tab` / `Shift+Tab`, `C-n` / `C-p`, `M-h`/`M-j`/`M-k`/`M-l`,
//! and Enter move over the tiles and activate one, and the rest go to the
//! field. `C-f` and `C-b` move the field's caret first, and the tiles once
//! the caret is at the field's end or start. Without a field every key is
//! the grid's.

use std::rc::Rc;
use std::time::Instant;

use accesskit::{Node, Role};

use super::super::app::access::AccessAction;
use super::super::app::context::EventCx;
use super::super::app::control::{Control, MeasureCx};
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::widget::{Response, Widget};
use super::super::base::geometry::Rect;
use super::super::base::key::{Key, KeyCode, Mods};
use super::super::base::theme::{LabelFont, Theme};
use super::super::input::event::Input;
use super::super::widgets::list_keys::{FilterLayout, FilterNav, filter_nav};
use super::super::widgets::popup::Popup;
use super::super::widgets::text_field::{TextField, TextFieldProps};
use super::super::widgets::tile_grid::{TileGrid, TileGridResponse, TileSource};
use super::controls::{Callback, call};
use super::element::{Element, Kind, Overlay};
use super::floating::floating;
use super::node::{Call, Drawn, Spec};
use super::tile_grid::{TileAnswer, TileGridElement, TileProps, answer_of, tile_grid};

// ========================================================================
// Constants
// ========================================================================

/// The share of the window a gallery takes, across and down.
const SHARE: (f32, f32) = (0.7, 0.7);

/// The ids of the filter field's node and the grid's under the gallery's,
/// when it has a field.
const FIELD_NODE: u64 = 1;
const GRID_NODE: u64 = 2;

// ========================================================================
// Data Structures
// ========================================================================

/// A modal popup of tiles to choose from, as a layer. Made by [`gallery`],
/// shown with [`Element::overlay_if`](crate::Element::overlay_if).
pub struct Gallery<'a, A, S: ?Sized> {
    /// What it holds: the field and the tiles.
    body: GalleryBody<'a, A, S>,
    /// What closing it runs.
    on_close: Option<Callback<A, ()>>,
    /// What its header says.
    title: &'a str,
}

/// A gallery's field and tiles, as one control, so the keys the field
/// leaves reach the tiles.
struct GalleryBody<'a, A, S: ?Sized> {
    /// The tiles.
    grid: TileGridElement<'a, A, S>,
    /// What typing in the field runs.
    on_query: Option<Callback<A, String>>,
    /// What the field shows while empty.
    placeholder: &'a str,
    /// The field's text, or `None` for no field.
    query: Option<&'a str>,
    /// What the field is named by for screen readers without a
    /// placeholder: the gallery's title.
    title: &'a str,
}

/// The props a gallery's body gives its widget.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GalleryProps<'b> {
    /// What the field is named by for screen readers.
    label: &'b str,
    /// What the field shows while empty.
    placeholder: &'b str,
    /// The field's text, or `None` for no field.
    query: Option<&'b str>,
    /// The tiles' count, the app's cursor, and their shape.
    tiles: TileProps,
}

/// The widget kept for a gallery's body: its field and its grid.
pub(crate) struct GalleryBox {
    /// Where the body was last drawn, or `None` before the first frame.
    area: Option<Rect>,
    /// The filter field, while the gallery has one.
    field: Option<TextField>,
    /// Whether the body has the keyboard.
    focused: bool,
    /// The tiles.
    grid: TileGrid,
}

/// What a gallery's body answered an input with.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GalleryAnswer {
    /// The field's new text, if the user changed it.
    query: Option<String>,
    /// What the grid answered.
    tiles: TileAnswer,
    /// Whether the field or the grid used the input.
    used: bool,
}

// ========================================================================
// Gallery Implementations
// ========================================================================

impl<'a, A, S: TileSource + ?Sized> Gallery<'a, A, S> {
    /// What runs on the app's state with the tile the cursor moved to.
    /// Without it the cursor stays on the tile the app gave.
    pub fn on_cursor_move(mut self, apply: impl Fn(&mut A, usize) + 'static) -> Self {
        self.body.grid = self.body.grid.on_cursor_move(apply);
        self
    }

    /// What runs on the app's state with the tile the user activated
    /// (Enter, a double click): open it, and close the gallery by no
    /// longer showing it.
    pub fn on_activate(mut self, apply: impl Fn(&mut A, usize) + 'static) -> Self {
        self.body.grid = self.body.grid.on_activate(apply);
        self
    }

    /// What runs on the app's state when the user closes the gallery
    /// (Esc, the close button this puts at the header's right): stop
    /// showing it.
    pub fn on_close(self, apply: impl Fn(&mut A) + 'static) -> Self {
        Self {
            on_close: Some(Rc::new(move |app: &mut A, ()| apply(app))),
            ..self
        }
    }

    /// This gallery with a field over its tiles showing `query`, the
    /// app's text, which the user types into: store what
    /// [`Gallery::on_query`] reports and show the tiles it matches.
    pub fn query(mut self, query: &'a str) -> Self {
        self.body.query = Some(query);
        self
    }

    /// What runs on the app's state with the field's new text as the user
    /// edits it; nothing without [`Gallery::query`].
    pub fn on_query(mut self, apply: impl Fn(&mut A, String) + 'static) -> Self {
        self.body.on_query = Some(Rc::new(apply));
        self
    }

    /// This gallery's field showing `placeholder` while it is empty;
    /// nothing without [`Gallery::query`].
    pub fn placeholder(mut self, placeholder: &'a str) -> Self {
        self.body.placeholder = placeholder;
        self
    }

    /// This gallery's tiles at least `width` logical pixels wide. Without
    /// it, 220.
    pub fn min_tile_width(mut self, width: f32) -> Self {
        self.body.grid = self.body.grid.min_tile_width(width);
        self
    }

    /// This gallery's tiles tall enough for `lines` lines under the title.
    /// Without it, 2.
    pub fn lines(mut self, lines: usize) -> Self {
        self.body.grid = self.body.grid.lines(lines);
        self
    }
}

impl<'a, A: 'static, S: TileSource + ?Sized> From<Gallery<'a, A, S>> for Overlay<'a, A> {
    /// The gallery as a modal layer, centered, its body first to take the
    /// keyboard.
    fn from(gallery: Gallery<'a, A, S>) -> Self {
        let Gallery {
            body,
            on_close,
            title,
        } = gallery;
        // A filter field's border sets the header off, as a picker's does.
        let filtered = body.query.is_some();
        let body = Element::new(Kind::Control(Box::new(body))).order(-1);
        let panel = floating(title, body).share(SHARE.0, SHARE.1).pinned();
        let panel = match filtered {
            true => panel.without_header_line(),
            false => panel,
        };
        let panel = match on_close {
            Some(on_close) => panel.on_close(move |app: &mut A| on_close(app, ())),
            None => panel,
        };
        Overlay::from(panel)
    }
}

// ========================================================================
// GalleryBody Implementations
// ========================================================================

impl<A: 'static, S: TileSource + ?Sized> Spec<A> for GalleryBody<'_, A, S> {
    type Widget = GalleryBox;

    const KIND: &'static str = "gallery";

    fn create(&self) -> GalleryBox {
        GalleryBox {
            area: None,
            field: None,
            focused: false,
            grid: TileGrid::new(),
        }
    }

    fn props<'b>(&'b self, _name: Option<&'b str>) -> GalleryProps<'b> {
        GalleryProps {
            label: match self.placeholder.is_empty() {
                true => self.title,
                false => self.placeholder,
            },
            placeholder: self.placeholder,
            query: self.query,
            tiles: self.grid.tile_props(),
        }
    }

    fn call(&self, answer: GalleryAnswer) -> Option<Call<A>> {
        let typed = answer
            .query
            .and_then(|query| call(self.on_query.as_ref(), query));
        let calls: Vec<Call<A>> = typed
            .into_iter()
            .chain(self.grid.answer_call(answer.tiles))
            .collect();
        if calls.is_empty() {
            return None;
        }
        Some(Box::new(move |app: &mut A| {
            for call in calls {
                call(app);
            }
        }))
    }

    /// Draws the field across the top of `rect`, when there is one, and
    /// the tiles in the room under it.
    fn draw(&self, widget: &mut GalleryBox, frame: &mut Frame, rect: Rect, theme: &Theme) -> Drawn {
        let mut room = rect;
        widget.area = Some(rect);
        if let Some(field) = &mut widget.field {
            // Where every popup's search field goes (see
            // [`Popup::field_rect`]), in the line its text is set in.
            let proportional = frame.label_font(theme) == LabelFont::Proportional;
            field.set_proportional_font(proportional);
            let line = match proportional {
                true => frame.ui_line_height(),
                false => frame.cell_metrics().height,
            };
            let well = Popup::field_rect(rect, &theme.shape, frame.scale_factor(), line);
            field.draw(frame, well, theme);
            let top = well.y + well.height;
            room = Rect::new(
                rect.x,
                top,
                rect.width,
                (rect.y + rect.height - top).max(0.0),
            );
        }
        widget.grid.lend(self.grid.tiles()).draw(frame, room, theme);
        rect.into()
    }

    /// The grid as `id`; with a field, a group of the field, which the
    /// keyboard is in, and the grid.
    fn describe(&self, widget: &GalleryBox, frame: &mut Frame, id: FocusId) {
        let tiles = self.grid.tiles();
        let (Some(field), Some(area)) = (&widget.field, widget.area) else {
            widget.grid.describe(frame, id, tiles, true);
            return;
        };
        frame.enter_access(id, area, Node::new(Role::Group));
        let field_id = id.child(FIELD_NODE);
        field.access(frame, field_id);
        widget
            .grid
            .describe(frame, id.child(GRID_NODE), tiles, false);
        frame.leave_access();
        frame.access.set_inner_focus(id, field_id);
    }

    fn tips(&self, widget: &GalleryBox) -> Vec<(Rect, String)> {
        widget.grid.tips(self.grid.tiles())
    }

    fn caret(&self, widget: &GalleryBox) -> Option<Rect> {
        let field = widget.field.as_ref()?;
        widget.focused.then(|| field.cursor_area()).flatten()
    }

    fn act(
        &self,
        widget: &mut GalleryBox,
        id: FocusId,
        action: AccessAction,
    ) -> Option<GalleryAnswer> {
        let id = match widget.field {
            Some(_) => id.child(GRID_NODE),
            None => id,
        };
        let tiles = answer_of(&mut widget.grid, |grid| grid.access_action(id, action));
        Some(GalleryAnswer::of(tiles))
    }

    fn handle(
        &self,
        widget: &mut GalleryBox,
        input: &Input,
        cx: &mut EventCx<'_>,
    ) -> GalleryAnswer {
        widget.handle_lent(self.grid.tiles(), input, cx)
    }

    fn grows(&self) -> bool {
        true
    }

    fn scrolls_itself(&self) -> bool {
        true
    }

    /// No ring: the field shows the keyboard is in it, and the cursor's
    /// tile is outlined.
    fn draws_focus_ring(&self) -> bool {
        false
    }
}

// ========================================================================
// GalleryBox Implementations
// ========================================================================

impl GalleryBox {
    /// Hands `input` to the grid lent `tiles` and to the field: a key that
    /// steers the grid to the grid first, any other key to the field, and
    /// the pointer to both.
    fn handle_lent<S: TileSource + ?Sized>(
        &mut self,
        tiles: &S,
        input: &Input,
        cx: &mut EventCx<'_>,
    ) -> GalleryAnswer {
        let Self { field, grid, .. } = self;
        let mut to_grid =
            |cx: &mut EventCx<'_>| answer_of(grid, |grid| grid.lend(tiles).handle(input, cx));
        let Some(field) = field else {
            return GalleryAnswer::of(to_grid(cx));
        };
        let typing = matches!(input, Input::Key(_) | Input::Ime(_));
        if typing {
            if input.key().is_some_and(steps_caret_first) {
                let caret = field.caret();
                let typed = GalleryAnswer::typed(field, input, cx);
                if field.caret() != caret {
                    return typed;
                }
            }
            let Some(nav) = input
                .key()
                .and_then(|key| filter_nav(key, FilterLayout::Grid))
            else {
                return GalleryAnswer::typed(field, input, cx);
            };
            let answer = match nav {
                FilterNav::Forward(key) => {
                    let forwarded = Input::Key(key);
                    GalleryAnswer::of(answer_of(grid, |grid| {
                        grid.lend(tiles).handle(&forwarded, cx)
                    }))
                }
                FilterNav::Step(delta) => GalleryAnswer::of(answer_of(grid, |grid| {
                    let count = tiles.tile_count();
                    if count == 0 {
                        return TileGridResponse::Ignored;
                    }
                    let next = (grid.cursor() as isize + delta).rem_euclid(count as isize) as usize;
                    grid.set_cursor(next);
                    cx.request_redraw();
                    TileGridResponse::Handled
                })),
            };
            if answer.used {
                return answer;
            }
            return GalleryAnswer::typed(field, input, cx);
        }
        let answer = GalleryAnswer::of(to_grid(cx));
        let typed = GalleryAnswer::typed(field, input, cx);
        GalleryAnswer {
            query: typed.query,
            used: answer.used || typed.used,
            ..answer
        }
    }
}

impl Widget for GalleryBox {
    type Output = ();
    type Response = GalleryAnswer;

    /// Nothing: the gallery hands its widget inputs lent the app's tiles.
    fn handle(&mut self, _input: &Input, _cx: &mut EventCx<'_>) -> GalleryAnswer {
        GalleryAnswer::of(TileAnswer::ignored())
    }

    /// Nothing: the gallery draws its widget lent the app's tiles.
    fn draw(&mut self, _frame: &mut Frame, _area: Rect, _theme: &Theme) {}

    fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
        if let Some(field) = &mut self.field {
            field.set_focused(focused);
        }
    }

    fn is_focused(&self) -> bool {
        self.focused
    }

    /// Steps the grid's glide, turns a busy tile's spinner, and blinks the
    /// field's caret.
    fn about_to_wait(&mut self, cx: &mut EventCx<'_>) -> Option<Instant> {
        let grid = self.grid.wake(cx);
        let caret = self
            .field
            .as_mut()
            .and_then(|field| field.about_to_wait(cx));
        grid.into_iter().chain(caret).min()
    }
}

impl Control for GalleryBox {
    type Props<'a> = GalleryProps<'a>;
    type Value = GalleryAnswer;

    /// Takes the tiles' props, and makes, syncs, or drops the field as
    /// the app gives a query or none.
    fn sync(&mut self, props: GalleryProps<'_>) {
        props.tiles.sync(&mut self.grid);
        let Some(text) = props.query else {
            self.field = None;
            return;
        };
        let focused = self.focused;
        let field = self.field.get_or_insert_with(|| {
            let mut field = TextField::new().with_frame();
            field.set_focused(focused);
            field
        });
        field.sync(TextFieldProps {
            label: Some(props.label),
            placeholder: props.placeholder,
            text,
        });
    }

    /// Nothing: a gallery's body takes the room under the panel's header.
    fn measure(&self, _width: f32, _cx: &MeasureCx) -> f32 {
        0.0
    }

    fn changed(&self, answer: GalleryAnswer) -> Option<GalleryAnswer> {
        (answer.query.is_some() || answer.tiles.reports().is_some()).then_some(answer)
    }
}

// ========================================================================
// GalleryAnswer Implementations
// ========================================================================

impl GalleryAnswer {
    /// What the grid answered, the field untouched.
    fn of(tiles: TileAnswer) -> Self {
        Self {
            query: None,
            used: !tiles.is_ignored(),
            tiles,
        }
    }

    /// What `field` answers when handed `input`, the grid untouched.
    fn typed(field: &mut TextField, input: &Input, cx: &mut EventCx<'_>) -> Self {
        let response = field.handle(input, cx);
        Self {
            query: field.changed(response),
            tiles: TileAnswer::ignored(),
            used: !response.is_ignored(),
        }
    }
}

impl Response for GalleryAnswer {
    fn is_ignored(&self) -> bool {
        !self.used
    }
}

// ========================================================================
// Functions
// ========================================================================

/// A gallery titled `title` of the app's `tiles`, its cursor on tile
/// `cursor`: a modal popup over the window, centered, seven tenths of its
/// width and height.
pub fn gallery<'a, A, S: TileSource + ?Sized>(
    title: &'a str,
    tiles: &'a S,
    cursor: usize,
) -> Gallery<'a, A, S> {
    Gallery {
        body: GalleryBody {
            grid: tile_grid(tiles, cursor),
            on_query: None,
            placeholder: "",
            query: None,
            title,
        },
        on_close: None,
        title,
    }
}

/// Whether `key` moves the filter field's caret before it steers the tiles:
/// `C-f` and `C-b` step the caret, and reach the tiles once it is at the
/// field's end or start.
fn steps_caret_first(key: Key) -> bool {
    key.mods == Mods::CTRL && matches!(key.code, KeyCode::Char('f' | 'b'))
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::base::key::KeyScheme;
    use crate::base::theme::ThemeToken;
    use crate::platform::window_id::WindowId;
    use crate::render::any_icon::AnyIcon;
    use crate::render::image::Svg;
    use crate::testing::TreeWindow;
    use crate::view::app::App;
    use crate::view::element::{column, text};
    use crate::widgets::tile_grid::Tile;

    /// The agent whose tile shows a state symbol.
    const BADGED: usize = 3;

    /// A symbol: a black square.
    const SQUARE: &[u8] =
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><rect width="8" height="8"/></svg>"#;

    /// Agents named by their number.
    struct Agents(usize);

    impl TileSource for Agents {
        fn tile_count(&self) -> usize {
            self.0
        }

        fn tile(&self, index: usize) -> Tile {
            let tile = Tile::new(format!("agent {index}")).with_line("working");
            match index == BADGED {
                true => {
                    let svg = Svg::parse(SQUARE).expect("a valid svg");
                    tile.with_badge_icon(AnyIcon::from(svg).tinted(ThemeToken::Warning), "Waiting")
                        .with_tooltip("~/work")
                }
                false => tile,
            }
        }
    }

    /// An app showing a gallery of agents over its window.
    struct Probe {
        /// The tile activated last.
        activated: Option<usize>,
        /// How many times the gallery was closed.
        closed: usize,
        /// The gallery's cursor.
        cursor: usize,
        /// The filter's text, or `None` for a gallery without one.
        query: Option<String>,
        /// The colors it is drawn in.
        theme: Theme,
        /// The tiles.
        tiles: Agents,
    }

    impl App for Probe {
        fn view(&self, _window: WindowId) -> Element<'_, Self> {
            let mut gallery = gallery("Agents", &self.tiles, self.cursor)
                .min_tile_width(150.0)
                .on_cursor_move(|probe: &mut Self, cursor| probe.cursor = cursor)
                .on_activate(|probe: &mut Self, index| probe.activated = Some(index))
                .on_close(|probe: &mut Self| probe.closed += 1);
            if let Some(query) = &self.query {
                gallery = gallery
                    .query(query)
                    .placeholder("Filter agents")
                    .on_query(|probe: &mut Self, query| probe.query = Some(query));
            }
            column([text("under").into()]).overlay(gallery)
        }

        fn key_scheme(&self) -> KeyScheme {
            KeyScheme::VIM_AND_EMACS
        }

        fn theme(&self) -> &Theme {
            &self.theme
        }
    }

    /// A window 800 by 600 pixels showing a gallery of 7 agents, with a
    /// filter field when `query` is given.
    fn window(query: Option<&str>) -> TreeWindow<Probe> {
        let probe = Probe {
            activated: None,
            closed: 0,
            cursor: 0,
            query: query.map(str::to_owned),
            theme: Theme::dark(),
            tiles: Agents(7),
        };
        TreeWindow::new(probe, "t", 800, 600)
    }

    #[test]
    fn test_a_filter_field_takes_the_place_of_the_line_under_the_header() {
        // A line across the whole panel inside its border: the one under
        // its header.
        let header_line = |window: &TreeWindow<Probe>| {
            let border = crate::base::color::Rgba::from(window.app().theme.border);
            let line = window.app().theme.shape.border(1.0);
            let frame = window.frame();
            let panel = frame
                .overlay
                .quads()
                .find(|quad| quad.border.is_some())
                .map(|quad| quad.rect)
                .expect("the panel");
            frame
                .overlay
                .quads()
                .any(|quad| quad.color == border && quad.rect.width == panel.width - 2.0 * line)
        };
        assert!(header_line(&window(None)), "without a field, the line");
        assert!(
            !header_line(&window(Some(""))),
            "the field's border instead"
        );
    }

    /// The boxes with a border `frame` drew, widest first: a popup's own
    /// box, then its search field's.
    fn bordered(frame: &Frame) -> Vec<Rect> {
        let mut boxes: Vec<Rect> = frame
            .draw
            .quads()
            .chain(frame.overlay.quads())
            .filter(|quad| quad.border.is_some())
            .map(|quad| quad.rect)
            .collect();
        boxes.sort_by(|a, b| b.width.total_cmp(&a.width));
        boxes
    }

    #[test]
    fn test_a_gallery_s_filter_sits_where_a_picker_s_query_does() {
        use crate::widgets::picker::{
            FixedSource, Picker, PickerMemory, PickerSession, QueryStyle, Row, RowKey,
        };
        let gallery = bordered(window(Some("")).frame());
        let rows = vec![Row::new(RowKey(0), "apple")];
        let source = FixedSource::new("t", "Things", rows, "Open", |_| None::<()>);
        let session: PickerSession<()> =
            PickerSession::synchronous(Box::new(source), PickerMemory::default());
        let mut pick = Picker::new(session).with_query_style(QueryStyle::Field);
        pick.about_to_wait(&mut crate::testing::TestWindow::new(800, 600).cx());
        let mut frame = crate::app::offscreen::plain_frame(800, 600);
        let bounds = frame.bounds();
        pick.draw(&mut frame, bounds, &Theme::dark());
        let picker = bordered(&frame);
        // Each a field inside a box: the same distance in from its top and
        // its side, as `Popup::field_rect` places every popup's.
        let inside = |boxes: &[Rect]| (boxes[1].y - boxes[0].y, boxes[1].x - boxes[0].x);
        assert_eq!(inside(&gallery), inside(&picker));
    }

    /// The bounds of the grid of tiles the window describes.
    fn grid_bounds(window: &TreeWindow<Probe>) -> accesskit::Rect {
        let tree = crate::testing::access_tree(window.frame(), "t");
        let (_, list) = tree
            .nodes
            .iter()
            .find(|(_, node)| node.role() == Role::List)
            .expect("the grid is described");
        list.bounds().expect("the grid has bounds")
    }

    #[test]
    fn test_a_gallery_takes_a_share_of_the_window_and_esc_closes_it() {
        let mut window = window(None);
        let bounds = grid_bounds(&window);
        let width = bounds.x1 - bounds.x0;
        assert!(
            (500.0..=560.0).contains(&width),
            "seven tenths of 800 less the panel's edges: {width}"
        );
        assert!(bounds.x0 > 100.0, "centered: {bounds:?}");
        window.press("<esc>");
        assert_eq!(window.app().closed, 1);
    }

    #[test]
    fn test_without_a_field_every_key_moves_over_the_tiles() {
        let mut window = window(None);
        window.press("<right> <down>");
        assert!(
            window.app().cursor > 1,
            "a row down: {}",
            window.app().cursor
        );
        window.press("<left> RET");
        assert_eq!(window.app().activated, Some(window.app().cursor));
        assert!(
            window
                .ui_text()
                .lines()
                .all(|line| !line.contains("TextInput"))
        );
    }

    #[test]
    fn test_typing_reports_the_query_and_navigation_keys_reach_the_tiles() {
        let mut window = window(Some(""));
        window.type_text("ag");
        assert_eq!(window.app().query.as_deref(), Some("ag"));
        assert_eq!(window.app().cursor, 0, "letters went to the field");
        window.press("<right>");
        assert_eq!(window.app().cursor, 1, "Right moves to the next column");
        window.press("<left>");
        assert_eq!(
            window.app().cursor,
            0,
            "Left moves back to the first column"
        );
        window.press("<down>");
        let row = window.app().cursor;
        assert!(row > 1, "a row down: {row}");
        window.press("C-p");
        assert_eq!(window.app().cursor, 0, "C-p moves up a row");
        window.press("C-n");
        assert_eq!(window.app().cursor, row, "C-n moves down a row");
        window.press("M-l");
        assert_eq!(window.app().cursor, row + 1, "M-l moves right");
        window.press("M-h");
        assert_eq!(window.app().cursor, row, "M-h moves left");
        window.press("<tab>");
        assert_eq!(window.app().cursor, row + 1, "Tab steps to the next tile");
        window.press("S-<tab>");
        assert_eq!(window.app().cursor, row, "Shift+Tab steps back");
        window.press("RET");
        assert_eq!(window.app().activated, Some(row));
        window.press("<esc>");
        assert_eq!(window.app().closed, 1, "Esc the field leaves closes");
    }

    #[test]
    fn test_c_f_and_c_b_move_the_fields_caret_before_the_tiles() {
        let mut window = window(Some(""));
        window.type_text("ag");
        window.press("C-b");
        assert_eq!(window.app().cursor, 0, "C-b moved the caret off the end");
        window.press("C-b");
        assert_eq!(window.app().cursor, 0, "C-b moved the caret to the start");
        window.press("C-f");
        assert_eq!(window.app().cursor, 0, "C-f moved the caret");
        window.press("C-f");
        assert_eq!(window.app().cursor, 0, "C-f moved the caret to the end");
        window.press("C-f");
        assert_eq!(
            window.app().cursor,
            1,
            "at the end, C-f moves to the next tile"
        );
        window.press("C-b");
        assert_eq!(window.app().cursor, 1, "C-b moves the caret first");
        window.press("C-b C-b");
        assert_eq!(
            window.app().cursor,
            0,
            "at the start, C-b moves back a tile"
        );
        assert_eq!(
            window.app().query.as_deref(),
            Some("ag"),
            "no key changed the text"
        );
    }

    #[test]
    fn test_a_state_symbols_name_is_spoken_and_opens_the_tiles_tooltip() {
        let mut window = window(None);
        let tile = window.center(Role::ListItem, "agent 3, Waiting, working");
        window.send(&Input::PointerMoved(tile));
        window.advance(Duration::from_secs(1));
        let ui = window.ui_text();
        assert!(ui.contains(r#"Tooltip "Waiting\n~/work""#), "{ui}");
    }

    #[test]
    fn test_a_screen_readers_click_on_a_tile_activates_it_with_or_without_a_field() {
        for query in [None, Some("")] {
            let mut window = window(query);
            let tile = window.find(Role::ListItem, "agent 2, working");
            window.act(AccessAction::Click(tile));
            assert_eq!(window.app().activated, Some(2), "{query:?}");
            assert_eq!(window.app().cursor, 2);
        }
    }

    #[test]
    fn test_every_control_of_a_gallery_is_named_and_lit() {
        for query in [None, Some("")] {
            let mut window = window(query);
            assert_eq!(
                crate::testing::unnamed_controls(window.frame()),
                Vec::<String>::new()
            );
            assert_eq!(window.unlit_controls(), Vec::<String>::new());
        }
    }
}
