//! [`tile_grid`]: the app's tiles as a grid of cards, lent for one rebuild
//! rather than copied, as the [`TileGrid`](crate::widgets::TileGrid) widget
//! draws them. It is *controlled* as the list-like elements of
//! [`data`](super::data) are: its cursor comes from the app's state, and
//! the user moves it only through [`TileGridElement::on_cursor_move`],
//! which misty runs on the app's state once the tree is dropped. What only
//! the view knows (the scroll and its glide, a count typed toward a
//! motion, a busy tile's spinner) misty keeps under the element's id.
//!
//! It takes the height its column leaves, as a list does.

use std::ops::Range;
use std::rc::Rc;
use std::time::Instant;

use super::super::app::access::AccessAction;
use super::super::app::context::EventCx;
use super::super::app::control::{Control, MeasureCx};
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::widget::{Response, Widget};
use super::super::base::geometry::Rect;
use super::super::base::theme::Theme;
use super::super::input::event::Input;
use super::super::widgets::tile_grid::{TileGrid, TileGridResponse, TileSource};
use super::controls::{Callback, call};
use super::element::{Element, Kind};
use super::node::{Call, Drawn, Spec};

// ========================================================================
// Data Structures
// ========================================================================

/// A virtualized grid of tiles the app lends, as an element. Made by
/// [`tile_grid`].
pub struct TileGridElement<'a, A, S: ?Sized> {
    /// The tile the app's cursor is on.
    cursor: usize,
    /// The side of the icon each tile is laid out under, in logical
    /// pixels, if the app asked for icons in place of cards.
    icon_side: Option<f32>,
    /// How many lines under its title a tile's height holds, if the app
    /// said.
    lines: Option<usize>,
    /// The narrowest a tile is, in logical pixels, if the app said.
    min_tile_width: Option<f32>,
    /// What activating a tile runs.
    on_activate: Option<Callback<A, usize>>,
    /// What moving the cursor runs.
    on_cursor_move: Option<Callback<A, usize>>,
    /// What other tiles coming into sight runs.
    on_shown: Option<Callback<A, Range<usize>>>,
    /// The tiles.
    tiles: &'a S,
}

/// The props a tile grid gives its widget: how many tiles the app lends,
/// the app's cursor, and the tiles' shape.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TileProps {
    /// How many tiles there are.
    pub(crate) count: usize,
    /// The tile the app's cursor is on.
    pub(crate) cursor: usize,
    /// The side of the icon each tile is laid out under, if the app asked
    /// for icons in place of cards.
    pub(crate) icon_side: Option<f32>,
    /// How many lines under its title a tile's height holds, if the app
    /// said.
    pub(crate) lines: Option<usize>,
    /// The narrowest a tile is, in logical pixels, if the app said.
    pub(crate) min_tile_width: Option<f32>,
}

/// What a tile grid answered an input with: its own response, and where
/// its cursor moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TileAnswer {
    /// The tile the cursor moved to, if it moved.
    pub(crate) cursor: Option<usize>,
    /// The grid's response.
    pub(crate) response: TileGridResponse,
}

/// The widget kept for a [`TileGridElement`]: the grid.
pub(crate) struct TileBox {
    /// The grid.
    grid: TileGrid,
}

// ========================================================================
// TileGridElement Implementations
// ========================================================================

impl<A, S: TileSource + ?Sized> TileGridElement<'_, A, S> {
    /// What runs on the app's state with the tile the cursor moved to (a
    /// key, a click). Without it the cursor stays on the tile the app
    /// gave.
    pub fn on_cursor_move(self, apply: impl Fn(&mut A, usize) + 'static) -> Self {
        Self {
            on_cursor_move: Some(Rc::new(apply)),
            ..self
        }
    }

    /// What runs on the app's state with the tile the user activated
    /// (Enter, a double click): open it.
    pub fn on_activate(self, apply: impl Fn(&mut A, usize) + 'static) -> Self {
        Self {
            on_activate: Some(Rc::new(apply)),
            ..self
        }
    }

    /// What runs on the app's state when other tiles show than last
    /// reported (and once when it is first drawn): the tiles on screen, one
    /// partly in sight among them, for the app's own keys that go by what
    /// shows (a page). Reported once the frame that showed them is drawn,
    /// as a [`lazy_column`](super::lazy_column)'s rows are.
    pub fn on_shown(self, apply: impl Fn(&mut A, Range<usize>) + 'static) -> Self {
        Self {
            on_shown: Some(Rc::new(apply)),
            ..self
        }
    }

    /// This grid's tiles at least `width` logical pixels wide, as many to
    /// a row as fit. Without it, 220.
    pub fn min_tile_width(self, width: f32) -> Self {
        Self {
            min_tile_width: Some(width),
            ..self
        }
    }

    /// This grid's tiles laid out as a file manager lays out icons: each
    /// tile's icon `side` logical pixels square at its top, its title and
    /// lines centered under it, its state symbol on the icon's corner, and
    /// no card but under the pointer and at the cursor. Without it, cards.
    pub fn icon_view(self, side: f32) -> Self {
        Self {
            icon_side: Some(side),
            ..self
        }
    }

    /// This grid's tiles tall enough for `lines` lines under the title,
    /// whatever each tile has. Without it, 2.
    pub fn lines(self, lines: usize) -> Self {
        Self {
            lines: Some(lines),
            ..self
        }
    }

    /// The props this grid gives its widget.
    pub(crate) fn tile_props(&self) -> TileProps {
        TileProps {
            count: self.tiles.tile_count(),
            cursor: self.cursor,
            icon_side: self.icon_side,
            lines: self.lines,
            min_tile_width: self.min_tile_width,
        }
    }

    /// The call running what `answer` asks: the cursor's callback, then
    /// the activation's.
    pub(crate) fn answer_call(&self, answer: TileAnswer) -> Option<Call<A>>
    where
        A: 'static,
    {
        let moved = answer
            .cursor
            .and_then(|cursor| call(self.on_cursor_move.as_ref(), cursor));
        let activated = match answer.response {
            TileGridResponse::Activated(index) => call(self.on_activate.as_ref(), index),
            TileGridResponse::Handled | TileGridResponse::Ignored => None,
        };
        let calls: Vec<Call<A>> = moved.into_iter().chain(activated).collect();
        if calls.is_empty() {
            return None;
        }
        Some(Box::new(move |app: &mut A| {
            for call in calls {
                call(app);
            }
        }))
    }

    /// The tiles lent.
    pub(crate) fn tiles(&self) -> &S {
        self.tiles
    }
}

impl<A: 'static, S: TileSource + ?Sized> Spec<A> for TileGridElement<'_, A, S> {
    type Widget = TileBox;

    const KIND: &'static str = "tile grid";

    fn create(&self) -> TileBox {
        TileBox {
            grid: TileGrid::new(),
        }
    }

    fn props<'b>(&'b self, _name: Option<&'b str>) -> TileProps {
        self.tile_props()
    }

    fn call(&self, answer: TileAnswer) -> Option<Call<A>> {
        self.answer_call(answer)
    }

    fn draw(&self, widget: &mut TileBox, frame: &mut Frame, rect: Rect, theme: &Theme) -> Drawn {
        widget.grid.lend(self.tiles).draw(frame, rect, theme);
        rect.into()
    }

    fn describe(&self, widget: &TileBox, frame: &mut Frame, id: FocusId) {
        widget.grid.access(frame, id, self.tiles);
    }

    fn tips(&self, widget: &TileBox) -> Vec<(Rect, String)> {
        widget.grid.tips(self.tiles)
    }

    fn shown(&self, widget: &TileBox) -> Option<Range<usize>> {
        Some(widget.grid.visible())
    }

    fn act(&self, widget: &mut TileBox, id: FocusId, action: AccessAction) -> Option<TileAnswer> {
        Some(widget.act(id, action))
    }

    fn handle(&self, widget: &mut TileBox, input: &Input, cx: &mut EventCx<'_>) -> TileAnswer {
        widget.handle_lent(self.tiles, input, cx)
    }

    fn grows(&self) -> bool {
        true
    }

    fn scrolls_itself(&self) -> bool {
        true
    }
}

impl<'a, A: 'static, S: TileSource + ?Sized> From<TileGridElement<'a, A, S>> for Element<'a, A> {
    fn from(mut grid: TileGridElement<'a, A, S>) -> Self {
        let on_shown = grid.on_shown.take();
        let mut element = Element::new(Kind::Control(Box::new(grid)));
        if let Some(apply) = on_shown {
            element.extras().on_rows_shown = Some(apply);
        }
        element
    }
}

// ========================================================================
// TileProps and TileAnswer Implementations
// ========================================================================

impl TileProps {
    /// Brings `grid` to these props: the app's cursor, held to the tiles
    /// there are, and the tiles' shape.
    pub(crate) fn sync(&self, grid: &mut TileGrid) {
        let cursor = self.cursor.min(self.count.saturating_sub(1));
        if grid.cursor() != cursor && self.count > 0 {
            grid.set_cursor(cursor);
        }
        if let Some(width) = self.min_tile_width {
            grid.set_min_tile_width(width);
        }
        if let Some(lines) = self.lines {
            grid.set_lines(lines);
        }
        grid.set_icon_view(self.icon_side);
    }
}

impl TileAnswer {
    /// `response`, the cursor not moved.
    pub(crate) fn ignored() -> Self {
        Self {
            cursor: None,
            response: TileGridResponse::Ignored,
        }
    }

    /// This answer, when the cursor moved or a tile was activated.
    pub(crate) fn reports(self) -> Option<Self> {
        let activated = matches!(self.response, TileGridResponse::Activated(_));
        (self.cursor.is_some() || activated).then_some(self)
    }
}

impl Response for TileAnswer {
    fn is_ignored(&self) -> bool {
        self.response.is_ignored()
    }
}

// ========================================================================
// TileBox Implementations
// ========================================================================

impl TileBox {
    /// Hands `input` to the grid lent `tiles`, noting where its cursor
    /// moved.
    fn handle_lent<S: TileSource + ?Sized>(
        &mut self,
        tiles: &S,
        input: &Input,
        cx: &mut EventCx<'_>,
    ) -> TileAnswer {
        answer_of(&mut self.grid, |grid| grid.lend(tiles).handle(input, cx))
    }

    /// Does what a screen reader's `action` asks of the grid described as
    /// `id`.
    fn act(&mut self, id: FocusId, action: AccessAction) -> TileAnswer {
        answer_of(&mut self.grid, |grid| grid.access_action(id, action))
    }
}

impl Widget for TileBox {
    type Output = ();
    type Response = TileAnswer;

    /// Nothing: the [`TileGridElement`] hands its widget inputs lent the
    /// app's tiles.
    fn handle(&mut self, _input: &Input, _cx: &mut EventCx<'_>) -> TileAnswer {
        TileAnswer::ignored()
    }

    /// Nothing: the [`TileGridElement`] draws its widget lent the app's
    /// tiles.
    fn draw(&mut self, _frame: &mut Frame, _area: Rect, _theme: &Theme) {}

    /// Steps the glide and turns a busy tile's spinner.
    fn about_to_wait(&mut self, cx: &mut EventCx<'_>) -> Option<Instant> {
        self.grid.wake(cx)
    }
}

impl Control for TileBox {
    type Props<'a> = TileProps;
    type Value = TileAnswer;

    fn sync(&mut self, props: TileProps) {
        props.sync(&mut self.grid);
    }

    /// Nothing: a grid takes the height its column leaves.
    fn measure(&self, _width: f32, _cx: &MeasureCx) -> f32 {
        0.0
    }

    fn changed(&self, answer: TileAnswer) -> Option<TileAnswer> {
        answer.reports()
    }
}

// ========================================================================
// Functions
// ========================================================================

/// A grid of the app's `tiles` as cards, as many columns as the width
/// holds, its cursor on tile `cursor`, as the
/// [`TileGrid`](crate::widgets::TileGrid) widget draws it. The arrows move
/// over the tiles, Enter activates, and the rest are a list's keys.
pub fn tile_grid<'a, A, S: TileSource + ?Sized>(
    tiles: &'a S,
    cursor: usize,
) -> TileGridElement<'a, A, S> {
    TileGridElement {
        cursor,
        icon_side: None,
        lines: None,
        min_tile_width: None,
        on_activate: None,
        on_cursor_move: None,
        on_shown: None,
        tiles,
    }
}

/// What `grid` answers when `handle` hands it something: its response,
/// and its cursor if it moved.
pub(crate) fn answer_of(
    grid: &mut TileGrid,
    handle: impl FnOnce(&mut TileGrid) -> TileGridResponse,
) -> TileAnswer {
    let before = grid.cursor();
    let response = handle(grid);
    TileAnswer {
        cursor: (grid.cursor() != before).then(|| grid.cursor()),
        response,
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use accesskit::Role;

    use super::*;
    use crate::base::key::KeyScheme;
    use crate::platform::window_id::WindowId;
    use crate::testing::TreeWindow;
    use crate::view::app::App;
    use crate::view::element::{column, text};
    use crate::widgets::tile_grid::Tile;

    /// Workspaces named by their number.
    struct Workspaces(usize);

    impl TileSource for Workspaces {
        fn tile_count(&self) -> usize {
            self.0
        }

        fn tile(&self, index: usize) -> Tile {
            Tile::new(format!("workspace {index}")).with_line("idle")
        }
    }

    /// An app showing a grid of workspaces over a status line.
    struct Probe {
        /// The tile activated last.
        activated: Option<usize>,
        /// The grid's cursor.
        cursor: usize,
        /// The tiles on screen, as last reported.
        shown: Range<usize>,
        /// The colors it is drawn in.
        theme: Theme,
        /// The tiles.
        tiles: Workspaces,
    }

    impl App for Probe {
        fn view(&self, _window: WindowId) -> Element<'_, Self> {
            let grid = tile_grid(&self.tiles, self.cursor)
                .min_tile_width(150.0)
                .on_cursor_move(|probe: &mut Self, cursor| probe.cursor = cursor)
                .on_activate(|probe: &mut Self, index| probe.activated = Some(index))
                .on_shown(|probe: &mut Self, shown| probe.shown = shown);
            column([grid.into(), text("status").into()])
        }

        fn key_scheme(&self) -> KeyScheme {
            KeyScheme::VIM_AND_EMACS
        }

        fn theme(&self) -> &Theme {
            &self.theme
        }
    }

    /// A window 500 by 400 pixels, three tiles to a row, showing `count`
    /// workspaces.
    fn window(count: usize) -> TreeWindow<Probe> {
        let probe = Probe {
            activated: None,
            cursor: 0,
            shown: 0..0,
            theme: Theme::dark(),
            tiles: Workspaces(count),
        };
        TreeWindow::new(probe, "t", 500, 400)
    }

    #[test]
    fn test_a_tile_grid_moves_and_activates_through_the_apps_state() {
        let mut window = window(7);
        window.press("<right> <down> l");
        assert_eq!(window.app().cursor, 5, "a row of three down");
        window.press("j");
        assert_eq!(window.app().cursor, 6, "the short last row's tile");
        window.press("RET");
        assert_eq!(window.app().activated, Some(6));
        window.update(|probe| probe.cursor = 1);
        window.press("<down>");
        assert_eq!(window.app().cursor, 4, "from where the app put it");
    }

    #[test]
    fn test_a_tile_grid_reports_the_tiles_on_screen_as_they_change() {
        let mut window = window(300);
        window.about_to_wait();
        let first = window.app().shown.clone();
        assert_eq!(first.start, 0, "from the top");
        assert!(
            !first.is_empty() && first.end < 300,
            "some, not all: {first:?}"
        );
        window.press("G");
        // The glide to the end, then the frame drawn there reported.
        window.advance(Duration::from_secs(2));
        window.about_to_wait();
        let last = window.app().shown.clone();
        assert_eq!(last.end, 300, "down to the last tile: {last:?}");
        assert!(last.start > first.end, "other tiles: {last:?}");
    }

    #[test]
    fn test_a_click_moves_a_tile_grids_cursor_and_a_double_click_activates() {
        let mut window = window(7);
        window.click(Role::ListItem, "workspace 4, idle");
        assert_eq!(window.app().cursor, 4);
        assert_eq!(window.app().activated, None);
        window.click(Role::ListItem, "workspace 4, idle");
        assert_eq!(window.app().activated, Some(4));
    }

    #[test]
    fn test_a_tile_grid_takes_the_height_its_column_leaves_and_every_tile_is_named_and_lit() {
        let mut window = window(4);
        let tree = crate::testing::access_tree(window.frame(), "t");
        let (_, list) = tree
            .nodes
            .iter()
            .find(|(_, node)| node.role() == Role::List)
            .expect("the grid is described");
        let bounds = list.bounds().expect("the grid has bounds");
        let metrics = window.frame().cell_metrics();
        assert_eq!(
            (bounds.y0, bounds.y1),
            (0.0, f64::from(400.0 - metrics.height))
        );
        assert!(crate::testing::unnamed_controls(window.frame()).is_empty());
        assert_eq!(window.unlit_controls(), Vec::<String>::new());
    }
}
