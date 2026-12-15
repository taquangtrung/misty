//! [`treemap`]: weighted tiles in labelled groups, each tile's area its
//! share of the whole and its color a theme color at a strength: a market
//! by company size and day's change, a disk by folder size.

use std::borrow::Cow;
use std::rc::Rc;

use super::super::app::context::EventCx;
use super::super::app::frame::Frame;
use super::super::app::widget::{Response, Widget};
use super::super::base::box_style::{Border, BoxStyle};
use super::super::base::geometry::{Point, Rect};
use super::super::base::key::{KeyCode, Mods};
use super::super::base::theme::{Theme, ThemeToken};
use super::super::input::event::{Input, PointerButton};
use super::controls::Callback;
use super::custom::custom;
use super::element::Element;

// ========================================================================
// Constants
// ========================================================================

/// The gap left around each tile, in pixels, so neighbors of one color
/// still read apart.
const TILE_GAP: f32 = 1.0;

/// How thick the cursor's outline is, in pixels.
const CURSOR_WIDTH: f32 = 2.0;

/// How many label rows tall a group must be to show its label: the label
/// takes one and leaves the tiles at least another.
const GROUP_LABEL_ROWS: f32 = 2.0;

/// The space around a tile's text, in cell widths.
const TEXT_INSET_CELLS: f32 = 0.5;

/// The fewest pixels a tile's side may have and still be drawn.
const SMALLEST_SIDE: f32 = 2.0;

/// The presses in a row that activate a tile.
const DOUBLE_CLICK: u8 = 2;

// ========================================================================
// Data Structures
// ========================================================================

/// A group of tiles under a label, as large as its tiles together.
#[derive(Clone, Debug, PartialEq)]
pub struct TreeGroup<'a> {
    /// What its strip says, when it has the room.
    pub label: Cow<'a, str>,
    /// Its tiles, largest first for the squarest layout.
    pub tiles: Vec<TreeTile<'a>>,
}

/// A tile: its name, a line under it, how much room it takes, and its
/// color.
#[derive(Clone, Debug, PartialEq)]
pub struct TreeTile<'a> {
    /// The line under its name, when it has the room.
    pub detail: Cow<'a, str>,
    /// Its name.
    pub label: Cow<'a, str>,
    /// How much of `tone` it is drawn in, 0 for the surface and 1 for
    /// `tone` itself: how strongly its value reads.
    pub strength: f32,
    /// The color it leans toward.
    pub tone: ThemeToken,
    /// Its share of the room against the others'; a tile weighing nothing
    /// takes the room of one weighing 1, so it still shows.
    pub weight: f64,
}

/// A treemap, before it becomes an element. Made by [`treemap`].
pub struct Treemap<'a, A> {
    /// The tile the cursor is on, counted across the groups in order.
    cursor: Option<usize>,
    /// The groups.
    groups: &'a [TreeGroup<'a>],
    /// The name screen readers call it by.
    name: Option<&'a str>,
    /// What runs when a tile is activated.
    on_activate: Option<Callback<A, usize>>,
    /// What runs when the cursor moves to a tile.
    on_cursor_move: Option<Callback<A, usize>>,
}

/// The treemap as misty keeps it between rebuilds: what it shows and
/// where it was last drawn, for the pointer.
#[derive(Debug, Default)]
struct TreemapWidget {
    /// Where it was last drawn, in the window.
    area: Rect,
    /// The tile the cursor is on.
    cursor: Option<usize>,
    /// Whether it has the keyboard.
    focused: bool,
    /// The groups, as the app last gave them.
    groups: Vec<TreeGroup<'static>>,
    /// How tall a line of text was when it was last drawn.
    row: f32,
}

/// What an input did to the treemap.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TreemapResponse {
    /// A tile was activated.
    Activated(usize),
    /// The input was not the treemap's.
    Ignored,
    /// The cursor moved to a tile.
    Moved(usize),
    /// The input was taken, with nothing to report.
    Used,
}

/// Where a group and its tiles fall.
#[derive(Clone, Debug, PartialEq)]
struct GroupLayout {
    /// Where the group falls.
    area: Rect,
    /// Whether it has the room for its label.
    labelled: bool,
    /// Where each of its tiles falls.
    tiles: Vec<Rect>,
}

// ========================================================================
// Treemap Implementations
// ========================================================================

impl<'a, A: 'static> Treemap<'a, A> {
    /// Runs `apply` with the tile the user moves the cursor to, counted
    /// across the groups in order: by the arrows, Home, and End, or a
    /// press.
    pub fn on_cursor_move(mut self, apply: impl Fn(&mut A, usize) + 'static) -> Self {
        self.on_cursor_move = Some(Rc::new(apply));
        self
    }

    /// Runs `apply` with the tile the user activates: by Enter on the
    /// cursor's tile, or a double click.
    pub fn on_activate(mut self, apply: impl Fn(&mut A, usize) + 'static) -> Self {
        self.on_activate = Some(Rc::new(apply));
        self
    }

    /// Names the treemap for screen readers.
    pub fn name(mut self, name: &'a str) -> Self {
        self.name = Some(name);
        self
    }
}

impl<'a, A: 'static> From<Treemap<'a, A>> for Element<'a, A> {
    fn from(map: Treemap<'a, A>) -> Self {
        let Treemap {
            cursor,
            groups,
            name,
            on_activate,
            on_cursor_move,
        } = map;
        let mut element = custom(TreemapWidget::default)
            .sync(move |widget: &mut TreemapWidget| {
                if widget.groups.as_slice() != groups {
                    widget.groups = groups.iter().map(TreeGroup::to_owned_group).collect();
                }
                widget.cursor = cursor;
            })
            .on_response(
                |_: &TreemapWidget, response| match response {
                    TreemapResponse::Activated(_) | TreemapResponse::Moved(_) => Some(response),
                    TreemapResponse::Ignored | TreemapResponse::Used => None,
                },
                move |app: &mut A, response| match response {
                    TreemapResponse::Activated(at) => {
                        if let Some(activate) = &on_activate {
                            activate(app, at);
                        }
                    }
                    TreemapResponse::Moved(at) => {
                        if let Some(moved) = &on_cursor_move {
                            moved(app, at);
                        }
                    }
                    TreemapResponse::Ignored | TreemapResponse::Used => {}
                },
            );
        if let Some(name) = name {
            element = element.name(name);
        }
        element.into()
    }
}

// ========================================================================
// TreeGroup Implementations
// ========================================================================

impl TreeGroup<'_> {
    /// This group holding its own text, to keep past the app's rebuild.
    fn to_owned_group(&self) -> TreeGroup<'static> {
        let own = |text: &Cow<'_, str>| Cow::Owned(text.clone().into_owned());
        TreeGroup {
            label: own(&self.label),
            tiles: self
                .tiles
                .iter()
                .map(|tile| TreeTile {
                    detail: own(&tile.detail),
                    label: own(&tile.label),
                    strength: tile.strength,
                    tone: tile.tone,
                    weight: tile.weight,
                })
                .collect(),
        }
    }
}

// ========================================================================
// TreemapResponse Implementations
// ========================================================================

impl Response for TreemapResponse {
    fn is_ignored(&self) -> bool {
        *self == Self::Ignored
    }
}

// ========================================================================
// TreemapWidget Implementations
// ========================================================================

impl TreemapWidget {
    /// How many tiles it holds.
    fn count(&self) -> usize {
        self.groups.iter().map(|group| group.tiles.len()).sum()
    }

    /// Where its groups and tiles fall in the area it was last drawn in,
    /// from its top left.
    fn layout(&self) -> Vec<GroupLayout> {
        let weights: Vec<Vec<f64>> = self
            .groups
            .iter()
            .map(|group| group.tiles.iter().map(|tile| tile.weight).collect())
            .collect();
        lay_out(&weights, self.area.width, self.area.height, self.row)
    }

    /// What `code` does to the cursor, or `None` if it is not the
    /// treemap's key.
    fn on_key(&self, code: KeyCode) -> Option<TreemapResponse> {
        let count = self.count();
        if count == 0 {
            return None;
        }
        let at = self.cursor.unwrap_or(0).min(count - 1);
        let to = match code {
            KeyCode::Enter => return Some(TreemapResponse::Activated(at)),
            KeyCode::End => count - 1,
            KeyCode::Home => 0,
            KeyCode::Down | KeyCode::Right => (at + 1).min(count - 1),
            KeyCode::Left | KeyCode::Up => at.saturating_sub(1),
            _ => return None,
        };
        Some(TreemapResponse::Moved(to))
    }
}

impl Widget for TreemapWidget {
    type Output = ();
    type Response = TreemapResponse;

    fn handle(&mut self, input: &Input, cx: &mut EventCx<'_>) -> TreemapResponse {
        match input {
            Input::Key(key) if key.mods == Mods::NONE && self.focused => {
                self.on_key(key.code).unwrap_or(TreemapResponse::Ignored)
            }
            Input::PointerButton(press)
                if press.pressed
                    && press.button == PointerButton::Left
                    && self.area.contains(press.position) =>
            {
                let local = Point::new(
                    press.position.x - self.area.x,
                    press.position.y - self.area.y,
                );
                match tile_at(&self.layout(), local) {
                    Some(hit) if cx.click_count() >= DOUBLE_CLICK => {
                        TreemapResponse::Activated(hit)
                    }
                    Some(hit) => TreemapResponse::Moved(hit),
                    None => TreemapResponse::Used,
                }
            }
            _ => TreemapResponse::Ignored,
        }
    }

    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) {
        self.area = area;
        self.row = frame.cell_metrics().height;
        let layout = self.layout();
        paint(frame, area, theme, &self.groups, &layout, self.cursor);
    }

    fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
    }

    fn is_focused(&self) -> bool {
        self.focused
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The `groups` as a treemap filling its room, the cursor on the tile at
/// `cursor` (counted across the groups in order), if any: each group as
/// large as its tiles together, its label in a strip over them when it has
/// the room, each tile in a theme color at its strength with its name and
/// a line under it where they fit.
pub fn treemap<'a, A>(groups: &'a [TreeGroup<'a>], cursor: Option<usize>) -> Treemap<'a, A> {
    Treemap {
        cursor,
        groups,
        name: None,
        on_activate: None,
        on_cursor_move: None,
    }
}

/// Where the groups of `weights` fall in a `width` by `height` room, each
/// group labelled in a strip `row` tall when it has the room.
fn lay_out(weights: &[Vec<f64>], width: f32, height: f32, row: f32) -> Vec<GroupLayout> {
    let sized = |weight: &f64| if *weight > 0.0 { *weight } else { 1.0 };
    let totals: Vec<f64> = weights
        .iter()
        .map(|tiles| tiles.iter().map(sized).sum())
        .collect();
    squarify(&totals, Rect::new(0.0, 0.0, width, height))
        .into_iter()
        .zip(weights)
        .map(|(area, tiles)| {
            let labelled = area.height > row * GROUP_LABEL_ROWS;
            let inner = match labelled {
                true => Rect::new(area.x, area.y + row, area.width, area.height - row),
                false => area,
            };
            let sizes: Vec<f64> = tiles.iter().map(sized).collect();
            GroupLayout {
                area,
                labelled,
                tiles: squarify(&sizes, inner),
            }
        })
        .collect()
}

/// The tile under `point`, counted across the groups in order.
fn tile_at(layout: &[GroupLayout], point: Point) -> Option<usize> {
    layout
        .iter()
        .flat_map(|group| &group.tiles)
        .position(|tile| tile.contains(point) && is_drawn(*tile))
}

/// Whether `tile` is large enough to draw.
fn is_drawn(tile: Rect) -> bool {
    tile.width >= SMALLEST_SIDE && tile.height >= SMALLEST_SIDE
}

/// Draws `groups` as `layout` places them in `area`, the cursor on the
/// tile at `cursor`.
fn paint(
    frame: &mut Frame,
    area: Rect,
    theme: &Theme,
    groups: &[TreeGroup<'_>],
    layout: &[GroupLayout],
    cursor: Option<usize>,
) {
    let metrics = frame.cell_metrics();
    let inset = metrics.width * TEXT_INSET_CELLS;
    let surface = theme.color(ThemeToken::Surface);
    let moved = |rect: Rect| Rect::new(area.x + rect.x, area.y + rect.y, rect.width, rect.height);
    let fits =
        |text: &str, room: f32| text.chars().count() as f32 * metrics.width + 2.0 * inset <= room;
    let mut index = 0;
    for (group, placed) in groups.iter().zip(layout) {
        if placed.labelled && fits(&group.label, placed.area.width) {
            let strip = moved(placed.area);
            frame.draw_plain_text(
                &group.label,
                Point::new(strip.x + inset, strip.y),
                theme.color(ThemeToken::Muted),
            );
        }
        for (tile, rect) in group.tiles.iter().zip(&placed.tiles) {
            let at = index;
            index += 1;
            if !is_drawn(*rect) {
                continue;
            }
            let rect = moved(*rect);
            let inner = Rect::new(
                rect.x + TILE_GAP,
                rect.y + TILE_GAP,
                (rect.width - 2.0 * TILE_GAP).max(0.0),
                (rect.height - 2.0 * TILE_GAP).max(0.0),
            );
            let border = (cursor == Some(at)).then(|| Border {
                color: theme.color(ThemeToken::Cursor).into(),
                width: CURSOR_WIDTH,
            });
            let style = BoxStyle {
                border,
                corner_radius: 0.0,
                fill: surface.mix(theme.color(tile.tone), tile.strength).into(),
                shadow: None,
            };
            frame.draw_box(inner, &style);
            let lines = (inner.height / metrics.height).floor();
            let text = theme.color(ThemeToken::Foreground);
            if lines >= 1.0 && fits(&tile.label, inner.width) {
                frame.draw_plain_text(&tile.label, Point::new(inner.x + inset, inner.y), text);
                if lines >= 2.0 && fits(&tile.detail, inner.width) {
                    let below = Point::new(inner.x + inset, inner.y + metrics.height);
                    frame.draw_plain_text(&tile.detail, below, text);
                }
            }
        }
    }
}

/// `sizes` laid out in `room` as squarified rows, in order, each rect's
/// area its size's share of the room's.
fn squarify(sizes: &[f64], room: Rect) -> Vec<Rect> {
    let total: f64 = sizes.iter().sum();
    if sizes.is_empty() || room.width <= 0.0 || room.height <= 0.0 || total <= 0.0 {
        return vec![Rect::new(room.x, room.y, 0.0, 0.0); sizes.len()];
    }
    let scale = f64::from(room.width) * f64::from(room.height) / total;
    let areas: Vec<f64> = sizes.iter().map(|size| size * scale).collect();
    let mut out = Vec::with_capacity(areas.len());
    let (mut start, mut room) = (0, room);
    while start < areas.len() {
        let rest = &areas[start..];
        if rest.len() == 1 {
            out.push(room);
            break;
        }
        let across = room.width >= room.height;
        let side = f64::from(if across { room.height } else { room.width });
        let (mut taken, mut sum) = (1, rest[0]);
        let mut worst = worst_ratio(&rest[..1], sum, side);
        while taken < rest.len() {
            let next_sum = sum + rest[taken];
            let next_worst = worst_ratio(&rest[..=taken], next_sum, side);
            if next_worst > worst {
                break;
            }
            (taken, sum, worst) = (taken + 1, next_sum, next_worst);
        }
        let thick = (sum / side) as f32;
        let mut along = if across { room.y } else { room.x };
        for area in &rest[..taken] {
            let length = (side * area / sum) as f32;
            out.push(match across {
                true => Rect::new(room.x, along, thick, length),
                false => Rect::new(along, room.y, length, thick),
            });
            along += length;
        }
        room = match across {
            true => Rect::new(room.x + thick, room.y, room.width - thick, room.height),
            false => Rect::new(room.x, room.y + thick, room.width, room.height - thick),
        };
        start += taken;
    }
    out
}

/// The most elongated rect's ratio when `areas`, summing to `sum`, share a
/// row along a side `side` long.
fn worst_ratio(areas: &[f64], sum: f64, side: f64) -> f64 {
    if side <= 0.0 || sum <= 0.0 {
        return f64::INFINITY;
    }
    let thick = sum / side;
    areas
        .iter()
        .map(|area| side * area / sum)
        .filter(|length| *length > 0.0)
        .map(|length| (thick / length).max(length / thick))
        .fold(0.0, f64::max)
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::event::PointerButton;
    use crate::testing::{TreeWindow, access_tree};
    use crate::{App, WindowId};

    /// An app showing a treemap of two groups, recording what it reports.
    struct Probe {
        /// What the user activated.
        activated: Vec<usize>,
        /// The tile the cursor is on.
        cursor: Option<usize>,
        /// The groups shown.
        groups: Vec<TreeGroup<'static>>,
        /// The colors it is drawn in.
        theme: Theme,
    }

    impl App for Probe {
        fn view(&self, _window: WindowId) -> Element<'_, Self> {
            treemap(&self.groups, self.cursor)
                .on_cursor_move(|probe: &mut Probe, at| probe.cursor = Some(at))
                .on_activate(|probe: &mut Probe, at| probe.activated.push(at))
                .name("Market")
                .into()
        }

        fn theme(&self) -> &Theme {
            &self.theme
        }
    }

    /// A tile called `label` weighing `weight`.
    fn tile(label: &'static str, weight: f64) -> TreeTile<'static> {
        TreeTile {
            detail: Cow::Borrowed(""),
            label: Cow::Borrowed(label),
            strength: 0.5,
            tone: ThemeToken::Rise,
            weight,
        }
    }

    /// A window showing groups of three tiles and one.
    fn window() -> TreeWindow<Probe> {
        let groups = vec![
            TreeGroup {
                label: Cow::Borrowed("Banks"),
                tiles: vec![tile("A", 3.0), tile("B", 2.0), tile("C", 1.0)],
            },
            TreeGroup {
                label: Cow::Borrowed("Steel"),
                tiles: vec![tile("D", 1.0)],
            },
        ];
        let probe = Probe {
            activated: Vec::new(),
            cursor: None,
            groups,
            theme: Theme::dark(),
        };
        TreeWindow::new(probe, "t", 400, 300)
    }

    #[test]
    fn test_the_keys_walk_the_tiles_across_groups_and_enter_activates() {
        let mut window = window();
        window.press("<tab> <right> <right> <right> <right>");
        assert_eq!(
            window.app().cursor,
            Some(3),
            "into the second group, held at the last"
        );
        window.press("<home> <cr>");
        assert_eq!(
            (window.app().cursor, window.app().activated.clone()),
            (Some(0), vec![0])
        );
    }

    #[test]
    fn test_a_click_moves_the_cursor_to_the_tile_under_it_and_a_double_click_activates() {
        let mut window = window();
        let tree = access_tree(window.frame(), "t");
        let (_, node) = tree
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some("Market"))
            .expect("the treemap described");
        let bounds = node.bounds().expect("with bounds");
        // The largest tile fills the top left under its group's label.
        let point = Point::new(bounds.x0 as f32 + 5.0, bounds.y1 as f32 - 5.0);
        window.click_at(point, PointerButton::Left);
        let first = window.app().cursor.expect("a tile chosen");
        window.click_at(point, PointerButton::Left);
        assert_eq!(
            window.app().activated,
            [first],
            "the second press in a row activates"
        );
    }

    /// The area of `rect`.
    fn area(rect: &Rect) -> f32 {
        rect.width * rect.height
    }

    #[test]
    fn test_squarify_gives_each_size_its_share_and_fills_the_room() {
        let rects = squarify(
            &[6.0, 6.0, 4.0, 3.0, 2.0, 2.0, 1.0],
            Rect::new(0.0, 0.0, 6.0, 4.0),
        );
        let areas: Vec<f32> = rects.iter().map(area).collect();
        for (got, want) in areas.iter().zip([6.0, 6.0, 4.0, 3.0, 2.0, 2.0, 1.0]) {
            assert!((got - want).abs() < 1e-4, "{areas:?}");
        }
        let right = rects
            .iter()
            .map(|rect| rect.x + rect.width)
            .fold(0.0, f32::max);
        let bottom = rects
            .iter()
            .map(|rect| rect.y + rect.height)
            .fold(0.0, f32::max);
        assert!((right - 6.0).abs() < 1e-4 && (bottom - 4.0).abs() < 1e-4);
    }

    #[test]
    fn test_squarify_keeps_tiles_square_rather_than_slicing() {
        // Four equal sizes in a square room make a two by two grid, not
        // four strips.
        let rects = squarify(&[1.0; 4], Rect::new(0.0, 0.0, 4.0, 4.0));
        assert!(
            rects
                .iter()
                .all(|rect| (rect.width - 2.0).abs() < 1e-4 && (rect.height - 2.0).abs() < 1e-4)
        );
    }

    #[test]
    fn test_a_tall_enough_group_gives_its_label_a_row_above_its_tiles() {
        let layout = lay_out(&[vec![1.0], vec![0.0]], 100.0, 50.0, 10.0);
        assert!(layout[0].labelled);
        assert_eq!(
            layout[0].tiles[0].y, 10.0,
            "the tiles start under the label"
        );
        let total: f32 = layout.iter().map(|group| area(&group.area)).sum();
        assert!(
            (total - 5000.0).abs() < 1e-2,
            "a weightless tile still takes room"
        );
        assert_eq!(
            tile_at(&layout, Point::new(1.0, 1.0)),
            None,
            "the label strip holds no tile"
        );
        assert_eq!(tile_at(&layout, Point::new(1.0, 20.0)), Some(0));
    }
}
