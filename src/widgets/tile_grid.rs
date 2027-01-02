//! [`TileGrid`]: a virtualized grid of tiles, cards laid out in as many
//! columns as the width holds, for things to choose from at a glance:
//! agents, workspaces, projects. misty lays a tile out, the app says what
//! it shows ([`Tile`]): an icon at its top left, a title in the theme's
//! stressed weight, a badge at the title's right, a few muted lines under
//! it, and a short muted text at the title's end, such as where it is
//! ([`Tile::with_corner`]). A symbol badge, a state, sits in one cell at
//! the tile's top right, where a spinner turns in its place while the tile
//! is busy. Only the tiles in sight are drawn, and only they are asked of
//! the [`TileSource`].
//!
//! A heading can stand over a section, which starts on a fresh row
//! ([`TileSource::section_before`]), or over a group within one, which goes
//! on in the same row, its heading over its first tile
//! ([`TileSource::group_before`]).
//!
//! Tiles stretch to fill each row evenly, no narrower than
//! [`TileGrid::with_min_tile_width`]. Every tile is as tall as
//! [`TileGrid::with_lines`] lines under the title make it, so the rows
//! line up however many lines each tile has: a tile with fewer leaves
//! room, and one with more shows the first that fit.
//!
//! Keys, through the lent [`Widget::handle`](crate::Widget::handle), are
//! an [`IconGrid`](crate::widgets::IconGrid)'s: Up and Down (`k`, `j`,
//! `C-p`, `C-n`) and the paging, scrolling, and screen keys move over
//! rows keeping the cursor's column; Left and Right (`h`, `l`) move a tile
//! within the row, stopping at its ends; `C-f` and `C-b` step to the
//! next and previous tile, on across rows, stopping at the first and the
//! last, where a list pages with them; `0` and `$` go to the row's
//! first and last tile; `g g` and `G` (Home and End) go to the first and
//! last tile; a count repeats a motion; Enter activates the cursor's
//! tile. The pointer: a click moves the cursor, a double click activates,
//! the wheel scrolls. The tile under the pointer lights; the cursor's is
//! outlined in the accent color.
//!
//! The rows glide to a new scroll rather than jump; call the lent grid's
//! [`Widget::about_to_wait`] so each step is drawn, and so a busy tile's
//! spinner turns. While motion is reduced ([`Frame::reduced_motion`]) the
//! rows jump and the spinners stand still. With no tile busy and no glide
//! under way the grid asks for no frame.

use std::time::Instant;

use accesskit::{Action, Node, Role};

use super::super::app::access::AccessAction;
use super::super::app::context::EventCx;
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::widget::{Lent, Response, Widget};
use super::super::base::box_style::{Border, BoxStyle};
use super::super::base::clock;
use super::super::base::color::Rgba;
use super::super::base::geometry::{Point, Rect};
#[cfg(test)]
use super::super::base::key::KeyScheme;
use super::super::base::key::{Key, KeyCode, Mods};
use super::super::base::list::{ListState, scroll_to_show};
use super::super::base::look::{Interaction, Role as LookRole};
use super::super::base::spinner;
use super::super::base::styled::{Span, StyledText, TextColor, TextSize};
use super::super::base::theme::{LabelFont, SMALL_TEXT_SCALE, Theme, ThemeToken};
use super::super::input::click::is_double_click;
use super::super::input::event::{Input, PointerButton, WheelDelta};
use super::super::render::any_icon::AnyIcon;
use super::super::render::icon::logical;
use super::super::render::paragraph::TextAlign;
use super::glide::RowGlide;
use super::icon_grid::{GridAt, step_in_grid};
use super::list_keys::{CountedKey, ListKey, ListKeys, Motion, Read};
use super::row_content::{Badge, RowContent, RowFont, draw_content_in};

// ========================================================================
// Constants
// ========================================================================

/// The narrowest a tile is unless the app says, in logical pixels.
const DEFAULT_MIN_TILE_WIDTH: f32 = 220.0;

/// The side of a tile's state symbol as a share of its cell, the title's
/// line height, as a tab's or a status bar's icon is: drawn the whole
/// line high, an outline symbol's strokes grow heavier than its
/// neighbours'.
const STATE_ICON_SHARE: f32 = 0.75;

/// The Ctrl letters that step to the next and the previous tile, which a
/// list pages with.
const NEXT_TILE: char = 'f';
const PREVIOUS_TILE: char = 'b';

/// The lines under a tile's title that its height holds unless the app
/// says.
const DEFAULT_LINES: usize = 2;

/// The room between a tile's edge and what it shows, in logical pixels.
const TILE_PADDING: f32 = 10.0;

/// The room between two tiles, and around them all, in logical pixels.
pub(crate) const TILE_GAP: f32 = 8.0;

/// The room between a tile's title and the lines under it, in logical
/// pixels.
const LINE_GAP: f32 = 4.0;

/// Extra room above a later section's heading, in logical pixels.
const SECTION_TOP_GAP: f32 = 8.0;

/// Room between a section heading and its first row of tiles, in logical
/// pixels.
const SECTION_LABEL_GAP: f32 = 4.0;

/// The thickness of the cursor's outline, in logical pixels: thin, as
/// every active border is.
const STROKE: f32 = 1.0;

/// The rows one notch of a mouse wheel scrolls.
const WHEEL_ROWS: f32 = 1.0;

/// The color of a tile's plain title.
const TITLE_COLOR: TextColor = TextColor::Token(ThemeToken::Foreground);

/// The color of a tile's plain lines.
const LINE_COLOR: TextColor = TextColor::Token(ThemeToken::Muted);

// ========================================================================
// Data Structures
// ========================================================================

/// A grid of tiles with a cursor. It keeps the cursor, the scroll, the
/// pointer state between events, and the layout of the last frame it drew.
/// Its cursor is read and set through its own methods
/// ([`TileGrid::set_cursor`]), which know the grid's columns.
#[derive(Clone, Debug)]
pub struct TileGrid {
    /// Whether a tile drawn in the last frame is busy.
    busy: bool,
    /// Whether one click activates a tile, not only a double click.
    click_activates: bool,
    /// How many tiles there were at the last frame.
    count: usize,
    /// The index of the tile at the cursor.
    cursor: usize,
    /// The scroll as drawn, in rows, gliding to `scroll`.
    glide: RowGlide,
    /// The count and prefix typed toward a motion.
    keys: ListKeys,
    /// When and where the last press on a tile was, for double clicks.
    last_press: Option<(Instant, Point)>,
    /// Where the tiles were in the last frame, or `None` before it.
    layout: Option<TileLayout>,
    /// How many lines under its title a tile's height holds.
    lines: usize,
    /// The narrowest a tile is, in logical pixels.
    min_tile_width: f32,
    /// Where the pointer is, or `None` when it is outside the window.
    pointer: Option<Point>,
    /// Whether the next frame scrolls the cursor into sight.
    reveal: bool,
    /// The top row to show, which the drawn scroll glides to.
    scroll: usize,
    /// Wheel movement in pixels not yet turned into a whole row of scroll.
    scroll_rest: f32,
    /// When the busy tiles' spinners started turning, or `None` while no
    /// tile shown is busy.
    spinner_epoch: Option<Instant>,
}

/// What one tile of a [`TileGrid`] shows, given by its [`TileSource`].
///
/// ```
/// use misty::ThemeToken;
/// use misty::widgets::Tile;
///
/// let tile = Tile::new("notes")
///     .with_line("Fixing the status bar")
///     .with_line("~/projects/notes")
///     .with_badge("waiting", ThemeToken::Warning)
///     .with_busy(true);
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Tile {
    /// The mark at the title line's right, such as a state's symbol.
    pub badge: Option<TileBadge>,
    /// Whether it is at work: a spinner turns at its top right.
    pub busy: bool,
    /// Whether its spinner turns at the calm pace
    /// ([`Tile::with_calm_spinner`]).
    pub calm: bool,
    /// A short muted text at the title line's end, such as where it is
    /// (`1:2`) ([`Tile::with_corner`]).
    pub corner: Option<String>,
    /// The theme color the spinner turns in: the busy color, unless work
    /// of another kind asks for its own ([`Tile::with_spinner`]).
    pub spinner: ThemeToken,
    /// The icon at its top left, before the title.
    pub icon: Option<AnyIcon>,
    /// The lines under the title, each on one line, cut with an ellipsis.
    pub lines: Vec<RowContent>,
    /// The title, on one line in the theme's stressed weight, cut with an
    /// ellipsis.
    pub title: StyledText,
    /// What the pointer resting on it shows, if anything.
    pub tooltip: Option<String>,
}

/// What became of a key or event offered to a [`TileGrid`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum TileGridResponse {
    /// This tile was activated (Enter, a double click): open it.
    Activated(usize),
    /// The grid used the key or event.
    Handled,
    /// Not the grid's.
    Ignored,
}

/// One heading placed in content space above its section's or its group's
/// tiles.
#[derive(Clone, Debug, PartialEq)]
struct SectionHeading {
    /// The column it starts over: 0 for a section's, which spans the row,
    /// and a group's first tile's for a group's.
    column: usize,
    /// What the heading says.
    label: String,
    /// Top edge in content coordinates (relative to `area.y + gap`).
    y: f32,
}

/// Where one tile sits in the grid's rows, columns, and content space.
#[derive(Clone, Copy, Debug, PartialEq)]
struct TilePlacement {
    /// Column index within its row (`0..columns`).
    column: usize,
    /// Visual tile row index (`0..row_ys.len()`).
    row: usize,
    /// Top edge in content coordinates (relative to `area.y + gap`).
    y: f32,
}

/// Where a grid's tiles were drawn.
#[derive(Clone, Debug, PartialEq)]
struct TileLayout {
    /// The whole grid.
    area: Rect,
    /// How many tiles a row holds.
    columns: usize,
    /// The room between two tiles, and around them all.
    gap: f32,
    /// Height of one section heading line.
    heading_height: f32,
    /// Section headings in drawing order; empty for an unsectioned grid.
    headings: Vec<SectionHeading>,
    /// The row at the top edge as drawn, with the share of it scrolled
    /// out of sight.
    offset: f32,
    /// Per-tile placement for `0..count`; empty when `count == 0`.
    placements: Vec<TilePlacement>,
    /// Content-space top `y` of each tile row, in row order.
    row_ys: Vec<f32>,
    /// Physical pixels per logical pixel.
    scale_factor: f64,
    /// The height of a tile.
    tile_height: f32,
    /// The width of a tile.
    tile_width: f32,
}

/// The mark at a tile's title line's right, and the words it stands for.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct TileBadge {
    /// What is drawn: a symbol, a dot, or a short text.
    pub mark: Badge,
    /// What it says in words: what screen readers say, and the first line
    /// of the tooltip for a mark that is not text.
    pub name: String,
}

/// What a tile's state cell, at its top right, shows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum StateMark<'a> {
    /// The spinner, while the tile is busy.
    Spinner,
    /// Its symbol badge.
    Symbol(&'a AnyIcon),
}

/// How a tile is drawn besides what it shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct TileLook {
    /// Whether the cursor is on it.
    cursor: bool,
    /// Whether the pointer is over it.
    hovered: bool,
}

// ========================================================================
// Traits
// ========================================================================

/// The tiles of a [`TileGrid`], supplied by the app.
pub trait TileSource {
    /// How many tiles there are.
    fn tile_count(&self) -> usize;

    /// What tile `index` shows. Asked only for tiles in sight, and for
    /// what screen readers say.
    fn tile(&self, index: usize) -> Tile;

    /// Optional section heading drawn above tile `index`. Returning `Some`
    /// starts a new section on a fresh row beneath the heading.
    fn section_before(&self, _index: usize) -> Option<&str> {
        None
    }

    /// Optional heading over tile `index` and the tiles after it in its
    /// group, which goes on in the same row rather than breaking onto a
    /// fresh one: floating terminals after the docked ones. The row makes
    /// room above it for the heading, drawn from the tile's column. A
    /// section's heading wins over a group's on the same tile.
    fn group_before(&self, _index: usize) -> Option<&str> {
        None
    }
}

// ========================================================================
// Tile Implementations
// ========================================================================

impl Tile {
    /// A tile titled `title` in the foreground color, with nothing more.
    pub fn new(title: impl Into<String>) -> Self {
        Self::styled(StyledText::plain(title, TITLE_COLOR))
    }

    /// A tile titled by styled `title`, such as a name with the characters
    /// a filter matched highlighted.
    pub fn styled(title: StyledText) -> Self {
        Self {
            badge: None,
            busy: false,
            calm: false,
            corner: None,
            icon: None,
            lines: Vec::new(),
            spinner: ThemeToken::Busy,
            title,
            tooltip: None,
        }
    }

    /// This tile with `icon` at its top left.
    pub fn with_icon(self, icon: impl Into<AnyIcon>) -> Self {
        Self {
            icon: Some(icon.into()),
            ..self
        }
    }

    /// This tile with a muted line of `text` under the lines it has.
    pub fn with_line(self, text: impl Into<String>) -> Self {
        self.with_content_line(RowContent::styled(StyledText::plain(text, LINE_COLOR)))
    }

    /// This tile with `line`, in its own styles, under the lines it has.
    pub fn with_content_line(mut self, line: RowContent) -> Self {
        self.lines.push(line);
        self
    }

    /// This tile with `text` in the theme color `token` at its title
    /// line's right.
    pub fn with_badge(self, text: impl Into<String>, token: ThemeToken) -> Self {
        let name = text.into();
        let mark = Badge::Text(Span::new(name.as_str(), token.into()));
        Self {
            badge: Some(TileBadge { mark, name }),
            ..self
        }
    }

    /// This tile with the symbol `icon` at its title line's right, standing
    /// for `name`: screen readers say it, and the tooltip opens with it.
    pub fn with_badge_icon(self, icon: impl Into<AnyIcon>, name: impl Into<String>) -> Self {
        let mark = Badge::Icon(icon.into());
        Self {
            badge: Some(TileBadge {
                mark,
                name: name.into(),
            }),
            ..self
        }
    }

    /// This tile busy or not: a spinner turns at its top right while it
    /// is, in the cell of a symbol badge, whose name the tooltip and screen
    /// readers still say.
    pub fn with_busy(self, busy: bool) -> Self {
        Self { busy, ..self }
    }

    /// This tile busy, its spinner turning in `color` rather than the busy
    /// color, for work of another kind than its own.
    pub fn with_spinner(self, color: ThemeToken) -> Self {
        Self {
            busy: true,
            spinner: color,
            ..self
        }
    }

    /// This tile waiting on work it left running in the background: its
    /// spinner in `color`, turning at half the busy pace
    /// ([`Frame::draw_calm_spinner`](crate::Frame::draw_calm_spinner)).
    pub fn with_calm_spinner(self, color: ThemeToken) -> Self {
        Self {
            calm: true,
            ..self.with_spinner(color)
        }
    }

    /// This tile with `text` muted at its title line's end, before the
    /// state cell.
    pub fn with_corner(self, text: impl Into<String>) -> Self {
        Self {
            corner: Some(text.into()),
            ..self
        }
    }

    /// This tile showing `tooltip` while the pointer rests on it.
    pub fn with_tooltip(self, tooltip: impl Into<String>) -> Self {
        Self {
            tooltip: Some(tooltip.into()),
            ..self
        }
    }

    /// What the pointer resting on the tile shows: a symbol's or a dot's
    /// name, then its tooltip.
    fn tip(&self) -> Option<String> {
        let name = self
            .badge
            .as_ref()
            .filter(|badge| !matches!(badge.mark, Badge::Text(_)))
            .map(|badge| badge.name.clone());
        match (name, &self.tooltip) {
            (Some(name), Some(tooltip)) => Some(format!("{name}\n{tooltip}")),
            (name, tooltip) => name.or_else(|| tooltip.clone()),
        }
    }

    /// What screen readers say of the tile: its title, its badge's name,
    /// then its lines.
    fn spoken(&self) -> String {
        let title: String = self
            .title
            .spans()
            .iter()
            .map(|span| span.text.as_str())
            .collect();
        let badge = self.badge.iter().map(|badge| badge.name.clone());
        let corner = self.corner.iter().cloned();
        let lines = self.lines.iter().map(RowContent::plain_text);
        std::iter::once(title)
            .chain(badge)
            .chain(corner)
            .chain(lines)
            .filter(|part| !part.trim().is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The title line as drawn: the icon, the title stressed as `theme`
    /// stresses words, then at its end a badge of words or a dot and the
    /// corner text; a symbol badge has its own cell ([`Tile::state_mark`]).
    fn title_line(&self, theme: &Theme) -> RowContent {
        let title = self
            .title
            .spans()
            .iter()
            .fold(StyledText::new(), |title, span| {
                title.with(span.clone().emphasized(theme.emphasis))
            });
        let mut line = RowContent::styled(title);
        if let Some(icon) = &self.icon {
            line = line.with_icon(icon.clone());
        }
        if let Some(badge) = &self.badge
            && !matches!(badge.mark, Badge::Icon(_))
        {
            line = line.with_badge(badge.mark.clone());
        }
        if let Some(corner) = &self.corner {
            line = line.with_badge(Badge::Text(Span::new(corner.as_str(), LINE_COLOR)));
        }
        line
    }

    /// What the cell at the tile's top right shows: the spinner while it is
    /// busy, else its symbol badge, if it has one.
    fn state_mark(&self) -> Option<StateMark<'_>> {
        if self.busy {
            return Some(StateMark::Spinner);
        }
        match &self.badge {
            Some(TileBadge {
                mark: Badge::Icon(symbol),
                ..
            }) => Some(StateMark::Symbol(symbol)),
            _ => None,
        }
    }
}

// ========================================================================
// TileGrid Implementations
// ========================================================================

impl TileGrid {
    /// This widget taking the Vim and Emacs keys, for misty's tests of
    /// them.
    #[cfg(test)]
    pub(crate) fn with_vim_and_emacs(mut self) -> Self {
        self.keys.set_scheme(KeyScheme::VIM_AND_EMACS);
        self
    }

    /// The grid lent `source`'s tiles, as a [`Widget`] to hand inputs and
    /// draw.
    pub fn lend<'a, S: TileSource + ?Sized>(&'a mut self, source: &'a S) -> Lent<'a, Self, &'a S> {
        Lent::new(self, source)
    }

    // --------------------------------------------------------------------
    // State
    // --------------------------------------------------------------------

    /// An empty grid.
    pub fn new() -> Self {
        Self {
            busy: false,
            click_activates: false,
            count: 0,
            cursor: 0,
            glide: RowGlide::default(),
            keys: ListKeys::default(),
            last_press: None,
            layout: None,
            lines: DEFAULT_LINES,
            min_tile_width: DEFAULT_MIN_TILE_WIDTH,
            pointer: None,
            reveal: false,
            scroll: 0,
            scroll_rest: 0.0,
            spinner_epoch: None,
        }
    }

    /// This grid's tiles at least `width` logical pixels wide, as many to
    /// a row as fit. Without it, 220.
    pub fn with_min_tile_width(mut self, width: f32) -> Self {
        self.set_min_tile_width(width);
        self
    }

    /// This grid's tiles tall enough for `lines` lines under the title.
    /// Without it, 2.
    pub fn with_lines(mut self, lines: usize) -> Self {
        self.set_lines(lines);
        self
    }

    /// This grid activating a tile on one click, as a list of places to
    /// go does, rather than moving the cursor there first.
    pub fn with_click_activates(mut self) -> Self {
        self.set_click_activates(true);
        self
    }

    /// Makes one click activate a tile, or only a double click.
    pub fn set_click_activates(&mut self, activates: bool) {
        self.click_activates = activates;
    }

    /// Makes the tiles at least `width` logical pixels wide from the next
    /// frame on.
    pub fn set_min_tile_width(&mut self, width: f32) {
        self.min_tile_width = width.max(1.0);
    }

    /// Makes the tiles tall enough for `lines` lines under the title from
    /// the next frame on.
    pub fn set_lines(&mut self, lines: usize) {
        if lines != self.lines {
            // Rows of another height: the drawn scroll means nothing now.
            self.glide.jump_next_frame();
        }
        self.lines = lines;
    }

    /// The index of the tile at the cursor.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Moves the cursor to tile `index` now (held to the tiles there are
    /// at the next frame) and scrolls it into sight then.
    pub fn set_cursor(&mut self, index: usize) {
        self.cursor = index;
        self.reveal = true;
    }

    // --------------------------------------------------------------------
    // Input
    // --------------------------------------------------------------------

    /// The count and prefix typed toward a motion, to show in a status bar
    /// or a [`KeyHint`](crate::widgets::KeyHint) popup.
    pub fn keys(&self) -> &ListKeys {
        &self.keys
    }

    /// The count and prefix typed toward a motion, to drop them with
    /// [`ListKeys::reset`] when the grid loses the keyboard.
    pub fn keys_mut(&mut self) -> &mut ListKeys {
        &mut self.keys
    }

    /// Reacts to `key`, as the module documentation lists. Hand it the
    /// keys of the window while the grid has the focus.
    pub(crate) fn handle_key(&mut self, key: Key) -> TileGridResponse {
        let counted = match self.keys.read(key) {
            Read::Consumed => return TileGridResponse::Handled,
            Read::Ignored => return TileGridResponse::Ignored,
            Read::Key(counted) => counted,
        };
        if let Some(forward) = tile_step(key) {
            return self.step_tiles(forward, counted.count.unwrap_or(1));
        }
        if counted.key == ListKey::Activate {
            return match self.count {
                0 => TileGridResponse::Ignored,
                _ => TileGridResponse::Activated(self.cursor),
            };
        }
        if let Some(layout) = self.layout.as_ref().filter(|l| !l.headings.is_empty()) {
            let Some((cursor, scroll)) =
                layout.step_sectioned(&mut self.keys, counted, self.cursor, self.scroll)
            else {
                return TileGridResponse::Ignored;
            };
            self.scroll = scroll;
            self.set_cursor(cursor);
            return TileGridResponse::Handled;
        }
        let at = GridAt {
            columns: self.layout.as_ref().map_or(1, |layout| layout.columns),
            count: self.count,
            cursor: self.cursor,
            scroll: self.scroll,
            visible_rows: self.layout.as_ref().map(TileLayout::visible_rows),
        };
        let Some(moved) = step_in_grid(&mut self.keys, counted, at) else {
            return TileGridResponse::Ignored;
        };
        self.scroll = moved.scroll;
        self.set_cursor(moved.cursor);
        TileGridResponse::Handled
    }

    /// Moves the cursor `times` tiles on, `forward` or back, across rows,
    /// held to the first and the last tile.
    fn step_tiles(&mut self, forward: bool, times: usize) -> TileGridResponse {
        let Some(last) = self.count.checked_sub(1) else {
            return TileGridResponse::Ignored;
        };
        let target = match forward {
            true => self.cursor.saturating_add(times).min(last),
            false => self.cursor.saturating_sub(times),
        };
        self.set_cursor(target);
        TileGridResponse::Handled
    }

    /// Reacts to pointer `input`, as the module documentation lists,
    /// asking for a redraw when the tile under the pointer changed.
    fn handle_pointer(&mut self, input: &Input, cx: &mut EventCx<'_>) -> TileGridResponse {
        if self.keys.reset_on(input, self.is_pointer_inside()) {
            cx.request_redraw();
        }
        let hovered = self.hovered();
        let response = match input {
            Input::PointerButton(button) if button.button == PointerButton::Left => {
                self.pointer = Some(button.position);
                match button.pressed {
                    true => self.press_at(button.position, clock::now()),
                    false => TileGridResponse::Ignored,
                }
            }
            Input::PointerLeft => {
                self.pointer = None;
                TileGridResponse::Ignored
            }
            Input::PointerMoved(point) => {
                self.pointer = Some(*point);
                TileGridResponse::Ignored
            }
            Input::Wheel(wheel) if self.is_pointer_inside() => {
                let rows = self.wheel_rows(wheel.delta);
                self.scroll = self
                    .scroll
                    .saturating_add_signed(rows)
                    .min(self.max_scroll());
                TileGridResponse::Handled
            }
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
            | Input::Key(_)
            | Input::PointerButton(_)
            | Input::Wheel(_) => TileGridResponse::Ignored,
        };
        if !matches!(response, TileGridResponse::Ignored) || self.hovered() != hovered {
            cx.request_redraw();
        }
        response
    }

    /// A left press at `point` at `now`: on a tile, moves the cursor there
    /// and activates it on a double click, or on any click where one
    /// activates; a press between tiles is left.
    fn press_at(&mut self, point: Point, now: Instant) -> TileGridResponse {
        let Some(layout) = self
            .layout
            .as_ref()
            .filter(|layout| layout.area.contains(point))
        else {
            return TileGridResponse::Ignored;
        };
        let Some(index) = layout.index_at(point) else {
            return TileGridResponse::Ignored;
        };
        let scale_factor = layout.scale_factor;
        if self.click_activates {
            self.last_press = None;
            self.cursor = index;
            return TileGridResponse::Activated(index);
        }
        if index == self.cursor && is_double_click(self.last_press, now, point, scale_factor) {
            self.last_press = None;
            return TileGridResponse::Activated(index);
        }
        self.last_press = Some((now, point));
        self.cursor = index;
        TileGridResponse::Handled
    }

    /// The whole rows the wheel's `delta` scrolls: [`WHEEL_ROWS`] a notch,
    /// or a row per row height of pixels, the rest kept for the next.
    fn wheel_rows(&mut self, delta: WheelDelta) -> isize {
        match delta {
            WheelDelta::Lines(lines) => (-lines.y * WHEEL_ROWS).round() as isize,
            WheelDelta::Pixels(pixels) => {
                let height = self
                    .layout
                    .as_ref()
                    .map_or(1.0, |layout| layout.pitch().max(1.0));
                self.scroll_rest -= pixels.y;
                let whole = (self.scroll_rest / height).trunc();
                self.scroll_rest -= whole * height;
                whole as isize
            }
        }
    }

    /// The last top row that still fills the grid.
    fn max_scroll(&self) -> usize {
        self.layout.as_ref().map_or(0, |layout| {
            layout.rows().saturating_sub(layout.visible_rows())
        })
    }

    /// Whether the pointer is over the grid as last drawn.
    fn is_pointer_inside(&self) -> bool {
        match (self.pointer, self.layout.as_ref()) {
            (Some(point), Some(layout)) => layout.area.contains(point),
            (None, _) | (_, None) => false,
        }
    }

    /// The tile under the pointer as last drawn, if any.
    fn hovered(&self) -> Option<usize> {
        let (point, layout) = (self.pointer?, self.layout.as_ref()?);
        layout
            .area
            .contains(point)
            .then(|| layout.index_at(point))
            .flatten()
    }

    /// Does what a screen reader's `action` asks of the grid described as
    /// `id`: a click on a tile in sight moves the cursor there and
    /// activates it.
    pub fn access_action(&mut self, id: FocusId, action: AccessAction) -> TileGridResponse {
        let AccessAction::Click(target) = action else {
            return TileGridResponse::Ignored;
        };
        match self
            .visible()
            .find(|&index| id.child(index as u64) == target)
        {
            Some(index) => {
                self.set_cursor(index);
                TileGridResponse::Activated(index)
            }
            None => TileGridResponse::Ignored,
        }
    }

    // --------------------------------------------------------------------
    // Motion
    // --------------------------------------------------------------------

    /// When the busy tiles' spinners next turn, counted from when they
    /// started: the grid is to be drawn again then. `None` while no tile
    /// drawn is busy.
    fn turn_spinners(&mut self, now: Instant) -> Option<Instant> {
        if !self.busy {
            self.spinner_epoch = None;
            return None;
        }
        let epoch = *self.spinner_epoch.get_or_insert(now);
        Some(spinner::next_turn(epoch, now))
    }

    /// Asks for the next frame of a glide under way, or of a busy tile's
    /// spinner while motion is not reduced, returning when it is due;
    /// `None` at rest. What the lent grid's [`Widget::about_to_wait`]
    /// does, for a holder of the grid without the app's tiles.
    pub(crate) fn wake(&mut self, cx: &mut EventCx<'_>) -> Option<Instant> {
        let glide = self.glide.about_to_wait(cx);
        let spin = match cx.reduced_motion() {
            true => {
                self.spinner_epoch = None;
                None
            }
            false => self.turn_spinners(clock::now()),
        };
        if let Some(next) = spin {
            cx.request_redraw_at(next);
        }
        glide.into_iter().chain(spin).min()
    }

    // --------------------------------------------------------------------
    // Drawing
    // --------------------------------------------------------------------

    /// Draws the tiles of `source` in sight in `area`, as the grid's
    /// [`Widget::draw`] does, its glide where it is at `now`.
    fn draw_at<S: TileSource + ?Sized>(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        source: &S,
        theme: &Theme,
        now: Instant,
    ) {
        let metrics = frame.cell_metrics();
        let scale_factor = frame.scale_factor();
        self.count = source.tile_count();
        self.cursor = self.cursor.min(self.count.saturating_sub(1));
        let padding = logical(TILE_PADDING, scale_factor);
        let lines = self.lines as f32;
        let line_gap = match self.lines {
            0 => 0.0,
            _ => logical(LINE_GAP, scale_factor),
        };
        let tile_height = 2.0 * padding + (1.0 + lines) * metrics.height + line_gap;
        let mut layout = TileLayout::new(
            area,
            logical(self.min_tile_width, scale_factor),
            logical(TILE_GAP, scale_factor),
            tile_height,
            metrics.height,
            scale_factor,
            source,
        );
        self.scroll = self
            .scroll
            .min(layout.rows().saturating_sub(layout.visible_rows()));
        if self.reveal {
            self.reveal = false;
            let row = layout.row_of(self.cursor);
            let visible = layout.visible_rows().max(1);
            self.scroll = scroll_to_show(self.scroll, row, visible);
        }
        self.glide.set_reduced_motion(frame.reduced_motion());
        layout.offset = self.glide.follow(self.scroll, layout.visible_rows(), now);
        self.layout = Some(layout);
        let hovered = self.hovered();
        let font = match frame.label_font(theme) {
            LabelFont::Cells => RowFont::Cells,
            LabelFont::Proportional => RowFont::Proportional,
        };
        let mut busy = false;
        let epoch = self.spinner_epoch.unwrap_or(now);
        let Some(layout) = self.layout.as_ref() else {
            return;
        };
        frame.clipped(area, |frame| {
            for heading in &layout.headings {
                let rect = layout.heading_rect(heading);
                if rect.y + rect.height >= area.y && rect.y <= area.y + area.height {
                    // A label's size, at the foot of its line, so it stays as
                    // near its tiles.
                    let drop = match font {
                        RowFont::Cells => 0.0,
                        RowFont::Proportional => {
                            ((1.0 - SMALL_TEXT_SCALE) * frame.cell_metrics().height).round()
                        }
                    };
                    let title = Span::new(heading.label.as_str(), TITLE_COLOR)
                        .emphasized(theme.emphasis)
                        .size(TextSize::Scale(SMALL_TEXT_SCALE));
                    let content = RowContent::styled(StyledText::from(title));
                    let at = Rect::new(rect.x, rect.y + drop, rect.width, rect.height);
                    draw_content_in(frame, &content, at, TextAlign::Start, theme, font);
                }
            }
            for index in layout.indices_in_sight() {
                let tile = source.tile(index);
                busy |= tile.busy;
                let look = TileLook {
                    cursor: index == self.cursor,
                    hovered: hovered == Some(index),
                };
                let rect = layout.tile_rect(index);
                draw_tile(frame, &tile, rect, look, self.lines, font, theme, epoch);
            }
        });
        self.busy = busy;
    }

    /// Where tile `index` was drawn in the last frame, in physical pixels,
    /// whether in sight or not; `None` before the first frame.
    pub fn tile_rect(&self, index: usize) -> Option<Rect> {
        self.layout.as_ref().map(|layout| layout.tile_rect(index))
    }

    /// The tiles drawn in the last frame, wholly or in part.
    pub(crate) fn visible(&self) -> std::ops::Range<usize> {
        self.layout
            .as_ref()
            .map_or(0..0, TileLayout::indices_in_sight)
    }

    /// Where the tiles in sight that have a tooltip were drawn, with it.
    pub(crate) fn tips(&self, source: &(impl TileSource + ?Sized)) -> Vec<(Rect, String)> {
        let Some(layout) = self.layout.as_ref() else {
            return Vec::new();
        };
        self.visible()
            .filter_map(|index| {
                let tooltip = source.tile(index).tip()?;
                Some((layout.tile_rect(index).intersection(&layout.area)?, tooltip))
            })
            .collect()
    }

    /// Describes the grid as last drawn to screen readers as `id`: a list
    /// of the tiles in sight (tile `index` is the `index`th child of `id`),
    /// each named by its title and lines and clicked to activate it; the
    /// cursor's tile is marked selected and has the focus while the grid
    /// does. Nothing before the first frame.
    pub fn access(&self, frame: &mut Frame, id: FocusId, source: &(impl TileSource + ?Sized)) {
        self.describe(frame, id, source, true);
    }

    /// [`TileGrid::access`], the cursor's tile given the focus inside the
    /// grid only when `focus_cursor`, for a holder whose keyboard is
    /// elsewhere (a filter field over the grid).
    pub(crate) fn describe(
        &self,
        frame: &mut Frame,
        id: FocusId,
        source: &(impl TileSource + ?Sized),
        focus_cursor: bool,
    ) {
        let Some(layout) = self.layout.as_ref() else {
            return;
        };
        frame.enter_access(id, layout.area, Node::new(Role::List));
        let in_sight = layout.indices_in_sight();
        for index in in_sight.clone() {
            let mut node = Node::new(Role::ListItem);
            node.set_label(source.tile(index).spoken());
            node.set_selected(index == self.cursor);
            node.add_action(Action::Click);
            frame.access(id.child(index as u64), layout.tile_rect(index), node);
        }
        frame.leave_access();
        if focus_cursor && in_sight.contains(&self.cursor) {
            frame
                .access
                .set_inner_focus(id, id.child(self.cursor as u64));
        }
    }
}

impl<S: TileSource + ?Sized> Widget for Lent<'_, TileGrid, &S> {
    type Output = ();
    type Response = TileGridResponse;

    /// Reacts to `input`, as the module documentation lists: keys while
    /// the grid has the keyboard, and the pointer. Asks for a redraw
    /// whenever what is drawn changed.
    fn handle(&mut self, input: &Input, cx: &mut EventCx<'_>) -> TileGridResponse {
        self.widget.keys.set_scheme(cx.key_scheme());
        let response = match input {
            Input::Key(key) => self.widget.handle_key(*key),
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
            | Input::Wheel(_) => return self.widget.handle_pointer(input, cx),
        };
        if !matches!(response, TileGridResponse::Ignored) {
            cx.request_redraw();
        }
        response
    }

    /// Draws the tiles in sight in `area` in `theme`'s colors: each a
    /// rounded card on the control color, lit under the pointer, the
    /// cursor's outlined in the accent color.
    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) {
        let source = self.model;
        self.widget
            .draw_at(frame, area, source, theme, clock::now());
    }

    /// Asks for the next frame of a glide still under way, or of a busy
    /// tile's spinner, returning when it is due; `None` at rest.
    fn about_to_wait(&mut self, cx: &mut EventCx<'_>) -> Option<Instant> {
        self.widget.wake(cx)
    }
}

impl Response for TileGridResponse {
    fn is_ignored(&self) -> bool {
        matches!(self, Self::Ignored)
    }
}

impl Default for TileGrid {
    fn default() -> Self {
        Self::new()
    }
}

// ========================================================================
// TileLayout Implementations
// ========================================================================

impl TileLayout {
    /// Tiles `tile_height` tall in `area`, as many to a row as fit at
    /// least `min_width` wide with `gap` between them and around them all,
    /// stretched to fill the row; at least one to a row. Optional section
    /// headings from `source` break onto fresh rows above their tiles; a
    /// group's heading sits over its first tile, in a band the row makes
    /// room for above it.
    fn new<S: TileSource + ?Sized>(
        area: Rect,
        min_width: f32,
        gap: f32,
        tile_height: f32,
        heading_height: f32,
        scale_factor: f64,
        source: &S,
    ) -> Self {
        let room = (area.width - gap).max(0.0);
        let columns = ((room / (min_width + gap)).floor() as usize).max(1);
        let count = source.tile_count();
        let section_top_gap = logical(SECTION_TOP_GAP, scale_factor);
        let section_label_gap = logical(SECTION_LABEL_GAP, scale_factor);
        let mut headings = Vec::new();
        let mut placements = Vec::with_capacity(count);
        let mut row_ys = Vec::new();
        let band = heading_height + section_label_gap;
        let mut y = 0.0;
        let mut column = 0;
        // Whether the row about to start already has a band above it.
        let mut banded = false;
        for index in 0..count {
            if let Some(label) = source.section_before(index) {
                if column > 0 {
                    y += tile_height + gap;
                    column = 0;
                }
                if index > 0 {
                    y += section_top_gap;
                }
                headings.push(SectionHeading {
                    column: 0,
                    label: label.to_string(),
                    y,
                });
                y += band;
                banded = true;
            }
            if column == 0 {
                if !banded && starts_group_in_row(source, index, columns) {
                    y += band;
                }
                banded = false;
                row_ys.push(y);
            }
            let group = source
                .group_before(index)
                .filter(|_| source.section_before(index).is_none());
            if let Some(label) = group {
                headings.push(SectionHeading {
                    column,
                    label: label.to_string(),
                    y: y - band,
                });
            }
            let row = row_ys.len().saturating_sub(1);
            placements.push(TilePlacement { column, row, y });
            column += 1;
            if column >= columns {
                y += tile_height + gap;
                column = 0;
            }
        }
        Self {
            area,
            columns,
            gap,
            heading_height,
            headings,
            offset: 0.0,
            placements,
            row_ys,
            scale_factor,
            tile_height,
            tile_width: (room / columns as f32 - gap).max(0.0),
        }
    }

    /// The height of a row of tiles with the gap under it.
    fn pitch(&self) -> f32 {
        self.tile_height + self.gap
    }

    /// How many visual tile rows the grid contains.
    fn rows(&self) -> usize {
        self.row_ys.len()
    }

    /// The visual row holding tile `index`.
    fn row_of(&self, index: usize) -> usize {
        self.placements
            .get(index)
            .map_or(index / self.columns, |place| place.row)
    }

    /// How many whole rows fit in the grid.
    fn visible_rows(&self) -> usize {
        ((self.area.height - self.gap).max(0.0) / self.pitch().max(1.0)).floor() as usize
    }

    /// Content-space vertical scroll offset corresponding to `self.offset`.
    fn scroll_y(&self) -> f32 {
        if self.row_ys.is_empty() || self.offset <= 0.0 {
            return 0.0;
        }
        let base = (self.offset.floor() as usize).min(self.row_ys.len().saturating_sub(1));
        let frac = self.offset - base as f32;
        let y0 = self.row_ys[base];
        if frac <= 0.0 {
            return y0;
        }
        let y1 = self
            .row_ys
            .get(base + 1)
            .copied()
            .unwrap_or(y0 + self.pitch());
        y0 + (y1 - y0) * frac
    }

    /// The tiles at least partly in sight.
    fn indices_in_sight(&self) -> std::ops::Range<usize> {
        let top = self.area.y;
        let bottom = self.area.y + self.area.height;
        let start = self
            .placements
            .iter()
            .position(|place| self.rect_of(*place).y + self.tile_height >= top);
        let Some(start) = start else {
            return 0..0;
        };
        let end = self.placements[start..]
            .iter()
            .position(|place| self.rect_of(*place).y > bottom)
            .map_or(self.placements.len(), |offset| start + offset);
        start..end
    }

    /// Where `place` is on screen.
    fn rect_of(&self, place: TilePlacement) -> Rect {
        Rect::new(
            (self.area.x + self.gap + place.column as f32 * (self.tile_width + self.gap)).round(),
            (self.area.y + self.gap + place.y - self.scroll_y()).round(),
            self.tile_width.round(),
            self.tile_height,
        )
    }

    /// Where `heading` is on screen: from its column to the row's end.
    fn heading_rect(&self, heading: &SectionHeading) -> Rect {
        let indent = heading.column as f32 * (self.tile_width + self.gap);
        Rect::new(
            (self.area.x + self.gap + indent).round(),
            (self.area.y + self.gap + heading.y - self.scroll_y()).round(),
            (self.area.width - 2.0 * self.gap - indent).max(0.0).round(),
            self.heading_height,
        )
    }

    /// Where tile `index` is on screen.
    fn tile_rect(&self, index: usize) -> Rect {
        if let Some(place) = self.placements.get(index) {
            return self.rect_of(*place);
        }
        let row = (index / self.columns) as f32 - self.offset;
        let column = (index % self.columns) as f32;
        Rect::new(
            (self.area.x + self.gap + column * (self.tile_width + self.gap)).round(),
            (self.area.y + self.gap + row * self.pitch()).round(),
            self.tile_width.round(),
            self.tile_height,
        )
    }

    /// The tile holding `point`, or `None` between tiles, over a section
    /// heading, or past the last tile.
    fn index_at(&self, point: Point) -> Option<usize> {
        self.indices_in_sight()
            .find(|&index| self.tile_rect(index).contains(point))
    }

    /// Steps cursor and scroll across a sectioned grid for `counted`.
    fn step_sectioned(
        &self,
        keys: &mut ListKeys,
        counted: CountedKey,
        cursor: usize,
        mut scroll: usize,
    ) -> Option<(usize, usize)> {
        let count = self.placements.len();
        if count == 0 {
            return None;
        }
        let cur = self.placements[cursor.min(count - 1)];
        let times = counted.count.unwrap_or(1);
        let target = match counted.key {
            ListKey::Activate | ListKey::Extend(_) | ListKey::Toggle => return None,
            ListKey::Left => {
                let row_start = self
                    .placements
                    .iter()
                    .position(|place| place.row == cur.row)
                    .unwrap_or(cursor);
                cursor.saturating_sub(times).max(row_start)
            }
            ListKey::Right => {
                let row_end = self
                    .placements
                    .iter()
                    .rposition(|place| place.row == cur.row)
                    .unwrap_or(cursor);
                cursor.saturating_add(times).min(row_end)
            }
            ListKey::LineStart => self
                .placements
                .iter()
                .position(|place| place.row == cur.row)
                .unwrap_or(cursor),
            ListKey::LineEnd => self
                .placements
                .iter()
                .rposition(|place| place.row == cur.row)
                .unwrap_or(cursor),
            ListKey::Move(Motion::First) if counted.count.is_none() => 0,
            ListKey::Move(Motion::Last) if counted.count.is_none() => count - 1,
            ListKey::Move(motion) => {
                let mut rows = ListState::new(self.rows());
                rows.set_margin(0);
                rows.set_visible(self.visible_rows().max(1));
                rows.scroll_by(isize::try_from(scroll).unwrap_or(isize::MAX));
                rows.set_cursor(cur.row);
                keys.move_cursor(&mut rows, motion, counted.count);
                scroll = rows.scroll();
                let target_row = rows.cursor();
                let target_col =
                    if counted.count.is_some() && matches!(motion, Motion::First | Motion::Last) {
                        0
                    } else {
                        cur.column
                    };
                self.placements
                    .iter()
                    .enumerate()
                    .filter(|(_, place)| place.row == target_row)
                    .take_while(|(_, place)| place.column <= target_col)
                    .last()
                    .map_or(cursor, |(index, _)| index)
            }
        };
        Some((target, scroll))
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Whether `key` steps to the next tile (`true`) or the previous one
/// (`false`), or `None` when it is no such key.
fn tile_step(key: Key) -> Option<bool> {
    if key.mods != Mods::CTRL {
        return None;
    }
    match key.code {
        KeyCode::Char(NEXT_TILE) => Some(true),
        KeyCode::Char(PREVIOUS_TILE) => Some(false),
        _ => None,
    }
}

/// Whether a group of `source` starts in the row that begins at tile
/// `start`, `columns` wide, before the next section breaks it.
fn starts_group_in_row<S: TileSource + ?Sized>(source: &S, start: usize, columns: usize) -> bool {
    let end = (start + columns).min(source.tile_count());
    (start..end)
        .take_while(|at| *at == start || source.section_before(*at).is_none())
        .any(|at| source.group_before(at).is_some() && source.section_before(at).is_none())
}

/// Draws `tile` in `rect` as `look` says, `lines` of its lines under the
/// title in `font`, a busy tile's spinner counted from `epoch`.
#[allow(clippy::too_many_arguments)]
fn draw_tile(
    frame: &mut Frame,
    tile: &Tile,
    rect: Rect,
    look: TileLook,
    lines: usize,
    font: RowFont,
    theme: &Theme,
    epoch: Instant,
) {
    let metrics = frame.cell_metrics();
    let scale_factor = frame.scale_factor();
    frame.draw_box(rect, &tile_style(theme, look, scale_factor));
    let padding = logical(TILE_PADDING, scale_factor);
    let inner = Rect::new(
        rect.x + padding,
        rect.y + padding,
        (rect.width - 2.0 * padding).max(0.0),
        (rect.height - 2.0 * padding).max(0.0),
    );
    let line = metrics.height;
    let mut title_width = inner.width;
    let cell = Rect::new(inner.x + inner.width - line, inner.y, line, line);
    match tile.state_mark() {
        Some(StateMark::Spinner) => {
            let color = theme.color(tile.spinner);
            match tile.calm {
                true => frame.draw_calm_spinner(epoch, cell, inner.y, color),
                false => frame.draw_spinner(epoch, cell, inner.y, color),
            }
        }
        Some(StateMark::Symbol(symbol)) => {
            let side = (line * STATE_ICON_SHARE).round();
            let inset = ((line - side) / 2.0).round();
            let square = Rect::new(cell.x + inset, cell.y + inset, side, side);
            frame.draw_icon(symbol, square, theme, theme.foreground);
        }
        None => {}
    }
    if tile.state_mark().is_some() {
        title_width = (title_width - line - (padding / 2.0).round()).max(0.0);
    }
    let title = Rect::new(inner.x, inner.y, title_width, line);
    draw_content_in(
        frame,
        &tile.title_line(theme),
        title,
        TextAlign::Start,
        theme,
        font,
    );
    let mut top = inner.y + line + logical(LINE_GAP, scale_factor);
    for content in tile.lines.iter().take(lines) {
        let rect = Rect::new(inner.x, top, inner.width, line);
        draw_content_in(frame, content, rect, TextAlign::Start, theme, font);
        top += line;
    }
}

/// The card a tile is drawn on as `look` says: the control color, tinted
/// toward the foreground under the pointer and lined in the border color, or
/// the selected row's color, lined in the accent, when the cursor is on it.
fn tile_style(theme: &Theme, look: TileLook, scale_factor: f64) -> BoxStyle {
    let state = Interaction {
        hover: f32::from(u8::from(look.hovered)),
        selected: look.cursor,
        ..Interaction::default()
    };
    // The cursor's tile is in the selection's colors, which dim while the
    // grid's view does not have the keyboard (see `Theme::unfocused`).
    let role = match look.cursor {
        true => LookRole::Item,
        false => LookRole::Control,
    };
    let fill = theme.look(role, state, scale_factor).over(theme.control);
    let style = theme.shape.flat_box(fill, theme.border, scale_factor);
    match look.cursor {
        true => BoxStyle {
            border: Some(Border {
                color: Rgba::from(theme.color(ThemeToken::SelectedBorder)),
                width: logical(STROKE, scale_factor),
            }),
            ..style
        },
        false => style,
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::access::find_node;
    use crate::app::offscreen;
    use crate::base::key::parse_key_sequence;
    use crate::testing::TestWindow;

    /// Projects numbered from 0, each `lines` lines long, those in `busy`
    /// at work.
    struct Projects {
        /// The busy tiles.
        busy: Vec<usize>,
        /// How many tiles there are.
        count: usize,
    }

    impl TileSource for Projects {
        fn tile_count(&self) -> usize {
            self.count
        }

        fn tile(&self, index: usize) -> Tile {
            Tile::new(format!("project {index}"))
                .with_line(format!("~/work/{index}"))
                .with_busy(self.busy.contains(&index))
                .with_tooltip(format!("Open project {index}"))
        }
    }

    /// `count` projects, none busy.
    fn projects(count: usize) -> Projects {
        Projects {
            busy: Vec::new(),
            count,
        }
    }

    /// `count` tiles 100 by 50 in 4 columns with a gap of 10, 3 rows in
    /// sight, scrolled down `offset` rows: a tile starts every 110 pixels
    /// each way, from 10.
    fn layout(count: usize, offset: f32) -> TileLayout {
        let area = Rect::new(0.0, 0.0, 450.0, 190.0);
        let mut layout = TileLayout::new(area, 100.0, 10.0, 50.0, 0.0, 1.0, &projects(count));
        layout.offset = offset;
        layout
    }

    /// A grid of `count` tiles laid out as [`layout`] at the top.
    fn grid(count: usize) -> TileGrid {
        let mut grid = TileGrid::new().with_vim_and_emacs();
        grid.layout = Some(layout(count, 0.0));
        grid.count = count;
        grid
    }

    /// The cursor after `keys` pressed on `grid`.
    fn press(grid: &mut TileGrid, keys: &str) -> usize {
        for key in parse_key_sequence(keys).expect("valid keys") {
            grid.handle_key(key);
        }
        grid.cursor()
    }

    /// `count` tiles under one section, a group starting at `group`.
    struct Grouped {
        count: usize,
        group: usize,
    }

    impl TileSource for Grouped {
        fn tile_count(&self) -> usize {
            self.count
        }

        fn tile(&self, index: usize) -> Tile {
            Tile::new(format!("tile {index}"))
        }

        fn section_before(&self, index: usize) -> Option<&str> {
            (index == 0).then_some("Terminals")
        }

        fn group_before(&self, index: usize) -> Option<&str> {
            (index == self.group).then_some("Floating")
        }
    }

    #[test]
    fn test_a_group_goes_on_in_its_row_under_a_heading_from_its_first_tile() {
        // 4 columns of 100 with a gap of 10, headings 20 tall: a band is 24.
        let area = Rect::new(0.0, 0.0, 450.0, 400.0);
        let laid = |group| {
            let source = Grouped { count: 6, group };
            TileLayout::new(area, 100.0, 10.0, 50.0, 20.0, 1.0, &source)
        };
        let under_the_section = laid(2);
        let headings: Vec<(usize, &str, f32)> = under_the_section
            .headings
            .iter()
            .map(|heading| (heading.column, heading.label.as_str(), heading.y))
            .collect();
        assert_eq!(
            headings,
            [(0, "Terminals", 0.0), (2, "Floating", 0.0)],
            "one band"
        );
        assert_eq!(
            under_the_section.tile_rect(2).y,
            under_the_section.tile_rect(1).y,
            "same row"
        );
        assert_eq!(
            under_the_section
                .heading_rect(&under_the_section.headings[1])
                .x,
            230.0
        );
        assert_eq!(
            under_the_section.tile_rect(4).y,
            10.0 + 24.0 + 60.0,
            "no band unasked"
        );

        let on_a_later_row = laid(5);
        let floating = &on_a_later_row.headings[1];
        assert_eq!((floating.column, floating.y), (1, 84.0));
        assert_eq!(
            on_a_later_row.tile_rect(4).y,
            10.0 + 84.0 + 24.0,
            "the row made room"
        );
    }

    #[test]
    fn test_columns_follow_the_width_and_tiles_stretch_to_fill_each_row() {
        let area = Rect::new(0.0, 0.0, 908.0, 400.0);
        let wide = TileLayout::new(area, 220.0, 8.0, 60.0, 0.0, 1.0, &projects(3));
        assert_eq!(wide.columns, 3, "four would be narrower than 220");
        assert_eq!(wide.tile_width, 292.0, "stretched past 220");
        let last = wide.tile_rect(2);
        assert_eq!(last.x + last.width, 900.0, "the row filled to the gap");
        let area = Rect::new(0.0, 0.0, 150.0, 400.0);
        let narrow = TileLayout::new(area, 220.0, 8.0, 60.0, 0.0, 1.0, &projects(2));
        assert_eq!(narrow.columns, 1, "too narrow for one still holds one");
        assert_eq!(narrow.tile_width, 134.0);
        assert_eq!(
            narrow.tile_rect(1).y,
            8.0 + 68.0,
            "the next tile a row down"
        );
    }

    #[test]
    fn test_keys_move_by_tiles_and_rows_over_an_uneven_last_row_and_stop_at_the_ends() {
        let mut grid = grid(10);
        assert_eq!(press(&mut grid, "j l"), 5);
        assert_eq!(press(&mut grid, "j"), 9, "a short last row: the last tile");
        assert_eq!(press(&mut grid, "j <down> l <right>"), 9, "the last tile");
        assert_eq!(
            press(&mut grid, "k <left> <left> <left> h"),
            4,
            "the row's start"
        );
        assert_eq!(press(&mut grid, "k k <up>"), 0, "the first row");
        assert_eq!(press(&mut grid, "G"), 9);
        assert_eq!(press(&mut grid, "g g"), 0);
        assert_eq!(press(&mut grid, "2 l"), 2, "a count repeats");
        assert_eq!(press(&mut grid, "2 j"), 10 - 1, "held to the last tile");
        assert_eq!(
            grid.handle_key(parse_key_sequence("<cr>").expect("a key")[0]),
            TileGridResponse::Activated(9)
        );
        assert_eq!(
            grid.handle_key(parse_key_sequence("<space>").expect("a key")[0]),
            TileGridResponse::Ignored,
            "no selection"
        );
    }

    #[test]
    fn test_c_f_and_c_b_step_a_tile_across_rows_and_stop_at_the_ends() {
        // Four tiles a row: the fourth steps on to the fifth, a new row.
        let mut tiles = grid(10);
        assert_eq!(press(&mut tiles, "C-f"), 1);
        assert_eq!(press(&mut tiles, "2 C-f"), 3);
        assert_eq!(press(&mut tiles, "C-f"), 4, "on to the next row");
        assert_eq!(press(&mut tiles, "C-b"), 3, "back to the row before");
        assert_eq!(press(&mut tiles, "G C-f"), 9, "held to the last");
        assert_eq!(press(&mut tiles, "g g C-b"), 0, "held to the first");
        assert_eq!(
            grid(0).handle_key(parse_key_sequence("C-f").expect("a key")[0]),
            TileGridResponse::Ignored
        );
    }

    #[test]
    fn test_enter_activates_nothing_in_an_empty_grid() {
        let mut grid = grid(0);
        assert_eq!(
            grid.handle_key(parse_key_sequence("<cr>").expect("a key")[0]),
            TileGridResponse::Ignored
        );
    }

    #[test]
    fn test_a_point_finds_its_tile_counting_the_scroll_and_a_gap_finds_none() {
        let layout = layout(50, 1.0);
        assert_eq!(layout.index_at(Point::new(130.0, 20.0)), Some(5), "row 1");
        assert_eq!(
            layout.index_at(Point::new(115.0, 20.0)),
            None,
            "between columns"
        );
        assert_eq!(
            layout.index_at(Point::new(130.0, 65.0)),
            None,
            "between rows"
        );
        assert_eq!(
            layout.index_at(Point::new(445.0, 20.0)),
            None,
            "past the columns"
        );
        assert_eq!(
            super::tests::layout(5, 1.0).index_at(Point::new(130.0, 20.0)),
            None,
            "past the last"
        );
    }

    #[test]
    fn test_a_click_moves_the_cursor_and_a_double_click_activates() {
        let mut grid = grid(10);
        let now = Instant::now();
        assert_eq!(
            grid.press_at(Point::new(130.0, 20.0), now),
            TileGridResponse::Handled
        );
        assert_eq!(grid.cursor(), 1);
        assert_eq!(
            grid.press_at(Point::new(130.0, 20.0), now),
            TileGridResponse::Activated(1)
        );
        assert_eq!(
            grid.press_at(Point::new(115.0, 20.0), now),
            TileGridResponse::Ignored,
            "a gap"
        );
        assert_eq!(grid.cursor(), 1);
    }

    #[test]
    fn test_where_a_click_activates_one_click_moves_the_cursor_and_activates() {
        let mut grid = grid(10).with_click_activates();
        let now = Instant::now();
        assert_eq!(
            grid.press_at(Point::new(130.0, 20.0), now),
            TileGridResponse::Activated(1)
        );
        assert_eq!(grid.cursor(), 1);
        assert_eq!(
            grid.press_at(Point::new(130.0, 20.0), now),
            TileGridResponse::Activated(1),
            "again, never read as a double click"
        );
        assert_eq!(
            grid.press_at(Point::new(115.0, 20.0), now),
            TileGridResponse::Ignored,
            "a gap"
        );
    }

    #[test]
    fn test_moving_the_cursor_out_of_sight_scrolls_to_it_and_tiles_are_described() {
        let id = FocusId::new("projects");
        let mut frame = offscreen::plain_frame(800, 600);
        frame.set_reduced_motion(true);
        let source = projects(500);
        let area = Rect::new(0.0, 0.0, 800.0, 600.0);
        let mut grid = TileGrid::new();
        grid.lend(&source).draw(&mut frame, area, &Theme::dark());
        grid.set_cursor(400);
        grid.lend(&source).draw(&mut frame, area, &Theme::dark());
        let layout = grid.layout.as_ref().expect("drawn");
        let (row, visible_rows) = (400 / layout.columns, layout.visible_rows());
        assert!(
            grid.scroll <= row && row < grid.scroll + visible_rows,
            "in sight"
        );
        grid.access(&mut frame, id, &source);
        let update = frame.access.tree_update("t");
        let tile = find_node(&update, id.child(400)).expect("described");
        assert_eq!(
            (tile.role(), tile.label()),
            (Role::ListItem, Some("project 400, ~/work/400"))
        );
    }

    #[test]
    fn test_a_busy_tile_keeps_the_grid_waking_and_none_lets_it_rest() {
        let mut frame = offscreen::plain_frame(800, 600);
        let area = Rect::new(0.0, 0.0, 800.0, 600.0);
        let mut window = TestWindow::new(800, 600);
        let mut grid = TileGrid::new();
        let idle = projects(6);
        grid.lend(&idle).draw(&mut frame, area, &Theme::dark());
        assert_eq!(grid.lend(&idle).about_to_wait(&mut window.cx()), None);
        let busy = Projects {
            busy: vec![3],
            count: 6,
        };
        grid.lend(&busy).draw(&mut frame, area, &Theme::dark());
        let now = Instant::now();
        let next = grid
            .lend(&busy)
            .about_to_wait(&mut window.cx())
            .expect("a spinner turns");
        assert!(next <= now + spinner::FRAME * 2, "its next turn");
        grid.lend(&idle).draw(&mut frame, area, &Theme::dark());
        assert_eq!(
            grid.lend(&idle).about_to_wait(&mut window.cx()),
            None,
            "at rest once nothing is at work"
        );
    }

    #[test]
    fn test_the_state_takes_one_cell_and_the_corner_ends_the_title() {
        let square = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><rect width="8" height="8"/></svg>"#;
        let svg = crate::render::image::Svg::parse(square).expect("a valid svg");
        let theme = Theme::dark();
        let bare = Tile::new("agent").with_line("editing");
        let working = bare
            .clone()
            .with_badge_icon(AnyIcon::from(svg).tinted(ThemeToken::Busy), "Working");
        assert_eq!(bare.state_mark(), None);
        let Some(Badge::Icon(icon)) = working.badge.as_ref().map(|badge| &badge.mark) else {
            panic!("a symbol badge");
        };
        assert_eq!(working.state_mark(), Some(StateMark::Symbol(icon)));
        let spinning = working.clone().with_busy(true);
        assert_eq!(
            spinning.state_mark(),
            Some(StateMark::Spinner),
            "one cell, not two"
        );
        assert_eq!(spinning.tip().as_deref(), Some("Working"), "still in words");
        assert_eq!(
            working.title_line(&theme),
            bare.title_line(&theme),
            "a symbol is never on the title line"
        );
        let words = bare.clone().with_badge("waiting", ThemeToken::Warning);
        assert_ne!(
            words.title_line(&theme),
            bare.title_line(&theme),
            "words stay"
        );
        let placed = bare.clone().with_corner("1:2");
        assert_ne!(
            placed.title_line(&theme),
            bare.title_line(&theme),
            "at the end"
        );
        assert_eq!(placed.spoken(), "agent, 1:2, editing", "and said");
    }

    #[test]
    fn test_every_tile_is_named_and_lights_under_the_pointer() {
        let source = projects(5);
        let mut state = (TestWindow::new(800, 400), TileGrid::new());
        let draw = |(window, grid): &mut (TestWindow, TileGrid)| {
            let mut frame = offscreen::plain_frame(800, 400);
            let area = frame.bounds();
            grid.lend(&source).draw(&mut frame, area, &Theme::dark());
            grid.access(&mut frame, FocusId::new("tiles"), &source);
            let _ = window;
            frame
        };
        let frame = draw(&mut state);
        assert!(crate::testing::unnamed_controls(&frame).is_empty());
        let unlit = crate::testing::unlit_controls(
            &mut state,
            |(window, grid), input| {
                grid.lend(&source).handle(input, &mut window.cx());
            },
            draw,
        );
        assert!(unlit.is_empty(), "unlit: {unlit:?}");
    }

    #[test]
    fn test_the_cursors_tile_dims_when_drawn_for_a_view_without_the_keyboard() {
        let source = projects(5);
        let mut grid = TileGrid::new();
        let undimmed = crate::testing::undimmed_selection(&Theme::dark(), |theme| {
            let mut frame = offscreen::plain_frame(800, 400);
            let area = frame.bounds();
            grid.lend(&source).draw(&mut frame, area, theme);
            frame
        });
        assert!(!undimmed, "the cursor's outline dims");
    }

    #[test]
    fn test_the_cursors_tile_is_filled_and_outlined_thin_and_dims_unfocused() {
        let theme = Theme::dark();
        let look = TileLook {
            cursor: true,
            hovered: false,
        };
        let style = tile_style(&theme, look, 2.0);
        assert_eq!(
            style.border,
            Some(Border {
                color: Rgba::from(theme.accent),
                width: 2.0
            }),
            "one logical pixel"
        );
        assert_eq!(style.fill, Rgba::from(theme.selected_row));
        let away = theme.unfocused();
        let unfocused = tile_style(&away, look, 2.0);
        assert_eq!(unfocused.fill, Rgba::from(away.selected_row));
        let color = unfocused.border.map(|border| border.color);
        assert_eq!(
            color,
            Some(Rgba::from(theme.border)),
            "the keys go elsewhere"
        );
    }
}
