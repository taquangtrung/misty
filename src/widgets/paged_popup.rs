//! [`PagedPopup`]: a fixed popup listing entries, each a lead (a key, a
//! mark) and what it stands for, a page at a time, under headings
//! ([`PagedEntry::heading`]) where the app groups them. It is the size of a
//! picker and placed as one is, near the top of the window over a dimmed
//! backdrop, with every popup's header (its title and a close button). It
//! is read rather than searched, but the app may narrow it to the entries
//! matching a filter ([`PagedPopup::set_filter`]) it reads from the keys.
//!
//! The entries fill the body in columns, top to bottom then left to
//! right. When they take more than a page, the footer names the page shown
//! and has a button to the next and to the one before; Page Down and Page
//! Up, the wheel, and [`PagedPopup::next_page`] and
//! [`PagedPopup::previous_page`] turn the pages too. The app's own words go
//! at the footer's left ([`PagedPopup::set_footer`]).
//!
//! A click on an entry answers [`PagedPopupResponse::Activated`] with its
//! index among all the entries; a click on the close button or outside the
//! box answers [`PagedPopupResponse::Closed`]. Keys other than the page
//! keys are left to the app, which decides what closes the popup.

use accesskit::{Action, Node, Role as AccessRole};

use super::super::app::access::AccessAction;
use super::super::app::context::EventCx;
use super::super::app::control::MeasureCx;
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::widget::{Response, Widget};
use super::super::base::geometry::{Point, Rect};
use super::super::base::key::{KeyCode, Mods};
use super::super::base::look::{Interaction, Role};
use super::super::base::strings::{self, Strings};
use super::super::base::styled::{StyledText, TextColor};
use super::super::base::theme::{Theme, ThemeToken};
use super::super::input::event::{Input, PointerButton, WheelDelta};
use super::super::render::icon::{Icon, logical};
use super::super::render::layout::{Extent, Length, TextUnit};
use super::checkbox::{LABEL_GAP_SPACES, MARK_SHARE, draw_check_box};
use super::label::{draw_styled_label, styled_label_width};
use super::popup::{Popup, draw_backdrop};
use super::popup_frame::{
    FrameHeader, PopupFrame, WINDOW_POPUP_ROWS, WINDOW_POPUP_WIDTH_SPACES, draw_frame_header,
    frame_header_height, frame_title,
};

// ========================================================================
// Constants
// ========================================================================

/// How many rows of entries a page has unless told otherwise
/// ([`PagedPopup::with_rows`]): as many as a picker's query and rows take.
const BODY_ROWS: usize = WINDOW_POPUP_ROWS + 2;

/// The space inside the body's left and right edges, in [`label_space`]
/// units.
const PAD_SPACES: f32 = 1.0;

/// The space between an entry's lead and its title, and between two
/// columns, in [`label_space`] units.
const LEAD_GAP_SPACES: f32 = 1.0;
const COLUMN_GAP_SPACES: f32 = 3.0;

/// The widest an entry's title is measured at for the columns' width, in
/// [`label_space`] units; a longer one is cut with an ellipsis.
const MAX_TITLE_SPACES: f32 = 32.0;

/// The most columns a page has, however short its entries.
const MAX_COLUMNS: usize = 6;

/// The size of a page button's chevron and the thickness of its strokes,
/// in logical pixels.
const CHEVRON: f32 = 8.0;
const CHEVRON_STROKE: f32 = 1.0;

/// The thickness of the line over the footer, in logical pixels.
const FOOTER_LINE: f32 = 1.0;

/// The children screen readers know the close button and the page buttons
/// as, past every entry's (an entry's is its index among all the entries).
const CLOSE_NODE: u64 = 1 << 32;
const NEXT_NODE: u64 = CLOSE_NODE + 1;
const PREVIOUS_NODE: u64 = CLOSE_NODE + 2;

// ========================================================================
// Data Structures
// ========================================================================

/// A popup of entries shown a page at a time. The app owns it, tells it
/// what to list, and draws it while it is open.
#[derive(Clone, Debug, Default)]
pub struct PagedPopup {
    /// Where its parts were drawn last, or `None` before it is drawn.
    drawn: Option<DrawnPages>,
    /// What it lists.
    entries: Vec<PagedEntry>,
    /// What the entries shown match, or empty for all of them.
    filter: String,
    /// The app's words at the footer's left.
    footer: String,
    /// The part under the pointer, lit.
    hovered: Option<Part>,
    /// The page shown, from 0.
    page: usize,
    /// How many entries a page held when it was last drawn; 0 before.
    per_page: usize,
    /// The theme's words, as the last frame was drawn in, for screen
    /// readers.
    strings: Strings,
    /// How many rows of entries a page has, as the app asked; `None` for
    /// [`BODY_ROWS`].
    rows: Option<usize>,
    /// The entries the filter lets through, by their index among all the
    /// entries, in order: what the pages are cut from.
    shown: Vec<usize>,
    /// The header's title.
    title: String,
    /// How wide it is, as the app asked; `None` for a picker's width.
    width: Option<Extent>,
    /// Its shares of the window across and down, or `None` for a picker's
    /// natural size.
    window_share: Option<(f32, f32)>,
}

/// One entry of a [`PagedPopup`]: a lead, such as a key, and what it
/// stands for.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PagedEntry {
    /// Whether the option it toggles is on, for an entry with a check box;
    /// `None` for one without.
    checked: Option<bool>,
    /// Whether it heads the entries after it, up to the next heading,
    /// rather than standing for something: read, never clicked.
    heading: bool,
    /// What it starts with, in the accent color: a key, a mark.
    lead: String,
    /// What it stands for.
    title: String,
}

/// What became of an input offered to a [`PagedPopup`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum PagedPopupResponse {
    /// The entry at this index, among all the entries, was clicked.
    Activated(usize),
    /// The close button, or a place outside the box, was clicked.
    Closed,
    /// The input was the popup's: a page turned, the pointer moved over it.
    Handled,
    /// The input was not the popup's.
    Ignored,
}

/// A part of the popup that answers the pointer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Part {
    /// The header's close button.
    Close,
    /// The entry at this index among all the entries.
    Entry(usize),
    /// The button to the next page.
    Next,
    /// The button to the page before.
    Previous,
}

/// Where the popup's parts were drawn.
#[derive(Clone, Debug, Default, PartialEq)]
struct DrawnPages {
    /// The close button, if the header has one.
    close: Option<Rect>,
    /// Each entry of the page shown, by its index among all the entries.
    entries: Vec<(usize, Rect)>,
    /// Each heading of the page shown, by its index among all the entries.
    headings: Vec<(usize, Rect)>,
    /// The page buttons, while there is more than one page.
    next: Option<Rect>,
    previous: Option<Rect>,
    /// The whole box.
    rect: Rect,
}

/// How the pages' entries are laid out.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PageGrid {
    /// How many columns a page has.
    columns: usize,
    /// How many rows a column has.
    rows: usize,
}

/// How wide one shown entry draws, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct EntrySize {
    /// Its lead's width; `None` for a heading, which has none.
    lead: Option<f32>,
    /// The width after its lead: a check box and the title, or a heading's
    /// title; cut to [`MAX_TITLE_SPACES`].
    rest: f32,
}

/// One column of a page, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PageColumn {
    /// The width of its widest lead, where its titles start.
    lead: f32,
    /// Its width, its share of the room left over included.
    width: f32,
    /// Its left edge.
    x: f32,
}

/// The spaces a page is laid out with, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Gaps {
    /// Between two columns.
    column: f32,
    /// Between an entry's lead and its title.
    lead: f32,
}

// ========================================================================
// PagedPopup Implementations
// ========================================================================

impl PagedPopup {
    /// An empty popup on its first page.
    pub fn new() -> Self {
        Self::default()
    }

    /// This popup with `rows` rows of entries a page (one at least), rather
    /// than as many as a picker's query and rows take.
    pub fn with_rows(self, rows: usize) -> Self {
        Self {
            rows: Some(rows.max(1)),
            ..self
        }
    }

    /// This popup `width` wide, rather than a picker's 72 text units, short
    /// of the window. [`Extent::Fraction`] is a share of the window;
    /// [`Extent::Auto`] spans it. A share of the window
    /// ([`PagedPopup::with_window_share`]) takes the place of both.
    pub fn with_width(self, width: Extent) -> Self {
        Self {
            width: Some(width),
            ..self
        }
    }

    /// This popup taking `width` and `height` (0.1 to 1) of the window,
    /// in its middle, as a picker given the same shares does
    /// ([`Picker::with_window_share`](super::Picker::with_window_share)),
    /// whatever it lists. Without one, a page of a few entries takes only
    /// the rows they need.
    pub fn with_window_share(self, width: f32, height: f32) -> Self {
        Self {
            window_share: Some((width.clamp(0.1, 1.0), height.clamp(0.1, 1.0))),
            ..self
        }
    }

    /// Lists `entries` under the header `title`, back on the first page
    /// when the entries changed.
    pub fn set_entries(&mut self, title: impl Into<String>, entries: Vec<PagedEntry>) {
        self.title = title.into();
        if self.entries != entries {
            self.entries = entries;
            self.refilter();
        }
    }

    /// Shows only the entries whose lead or title holds `filter`, ignoring
    /// case, each under its heading; every entry for an empty one. Back on
    /// the first page when the filter changed.
    pub fn set_filter(&mut self, filter: impl Into<String>) {
        let filter = filter.into();
        if self.filter != filter {
            self.filter = filter;
            self.refilter();
        }
    }

    /// What the entries shown match, or empty for all of them.
    pub fn filter(&self) -> &str {
        &self.filter
    }

    /// Shows `footer` at the footer's left: what the keys do, say.
    pub fn set_footer(&mut self, footer: impl Into<String>) {
        self.footer = footer.into();
    }

    /// The page shown, from 0.
    pub fn page(&self) -> usize {
        self.page
    }

    /// How many pages the entries took when the popup was last drawn: 1
    /// before it was.
    pub fn page_count(&self) -> usize {
        match self.per_page {
            0 => 1,
            per_page => self.shown.len().div_ceil(per_page).max(1),
        }
    }

    /// Shows the next page; whether there was one.
    pub fn next_page(&mut self) -> bool {
        let next = self.page + 1 < self.page_count();
        if next {
            self.page += 1;
            self.hovered = None;
        }
        next
    }

    /// Shows the page before; whether there was one.
    pub fn previous_page(&mut self) -> bool {
        let previous = self.page > 0;
        if previous {
            self.page -= 1;
            self.hovered = None;
        }
        previous
    }

    /// The whole box and each entry of the page shown, by its index among
    /// all the entries, as last drawn: for tests of widgets drawn as one.
    #[cfg(test)]
    pub(crate) fn drawn(&self) -> Option<(Rect, Vec<(usize, Rect)>)> {
        let drawn = self.drawn.as_ref()?;
        Some((drawn.rect, drawn.entries.clone()))
    }

    /// Describes the popup as last drawn to screen readers as `id`: a
    /// dialog named by its title, holding the page's entries (each its
    /// index among all the entries, a child of `id`), each read as its key
    /// and title and clickable, then its close and page buttons. Nothing
    /// before the first frame.
    pub fn access(&self, frame: &mut Frame, id: FocusId) {
        let Some(drawn) = &self.drawn else {
            return;
        };
        let mut dialog = Node::new(AccessRole::Dialog);
        dialog.set_label(self.title.as_str());
        frame.enter_access(id, drawn.rect, dialog);
        for (index, rect) in &drawn.headings {
            let mut node = Node::new(AccessRole::Heading);
            node.set_label(self.entries[*index].title.as_str());
            frame.access(id.child(*index as u64), *rect, node);
        }
        for (index, rect) in &drawn.entries {
            let entry = &self.entries[*index];
            let mut node = Node::new(AccessRole::ListItem);
            node.set_label(format!("{} {}", entry.lead, entry.title));
            if let Some(checked) = entry.checked {
                node.set_toggled(checked.into());
            }
            node.add_action(Action::Click);
            frame.access(id.child(*index as u64), *rect, node);
        }
        let buttons = [
            (drawn.close, CLOSE_NODE, &self.strings.close),
            (drawn.previous, PREVIOUS_NODE, &self.strings.previous_page),
            (drawn.next, NEXT_NODE, &self.strings.next_page),
        ];
        for (rect, child, label) in buttons {
            if let Some(rect) = rect {
                let mut node = Node::new(AccessRole::Button);
                node.set_label(label.as_ref());
                node.add_action(Action::Click);
                frame.access(id.child(child), rect, node);
            }
        }
        frame.leave_access();
    }

    /// Does what a screen reader's `action` on the popup described as `id`
    /// asks: a click on an entry, the close button, or a page button, as a
    /// pointer's would. Ignored for other actions and nodes.
    pub fn access_action(&mut self, id: FocusId, action: AccessAction) -> PagedPopupResponse {
        let AccessAction::Click(target) = action else {
            return PagedPopupResponse::Ignored;
        };
        if target == id.child(CLOSE_NODE) {
            return PagedPopupResponse::Closed;
        }
        if target == id.child(NEXT_NODE) {
            self.next_page();
            return PagedPopupResponse::Handled;
        }
        if target == id.child(PREVIOUS_NODE) {
            self.previous_page();
            return PagedPopupResponse::Handled;
        }
        let shown = self.drawn.iter().flat_map(|drawn| &drawn.entries);
        match shown
            .map(|(index, _)| *index)
            .find(|index| id.child(*index as u64) == target)
        {
            Some(index) => PagedPopupResponse::Activated(index),
            None => PagedPopupResponse::Ignored,
        }
    }

    /// Works out which entries the filter lets through, back on the first
    /// page: those matching it, and the heading of each group with one.
    fn refilter(&mut self) {
        let needle = self.filter.to_lowercase();
        let matches = |entry: &PagedEntry| {
            needle.is_empty()
                || entry.lead.to_lowercase().contains(&needle)
                || entry.title.to_lowercase().contains(&needle)
        };
        let mut shown = Vec::new();
        let mut heading = None;
        for (index, entry) in self.entries.iter().enumerate() {
            if entry.heading {
                heading = Some(index);
                if needle.is_empty() {
                    shown.push(index);
                }
                continue;
            }
            if !matches(entry) {
                continue;
            }
            if !needle.is_empty() {
                shown.extend(heading.take());
            }
            shown.push(index);
        }
        self.shown = shown;
        self.page = 0;
        self.hovered = None;
    }

    /// The part of the popup at `point`, as last drawn.
    fn part_at(&self, point: Point) -> Option<Part> {
        let drawn = self.drawn.as_ref()?;
        let on = |rect: Option<Rect>| rect.is_some_and(|rect| rect.contains(point));
        if on(drawn.close) {
            return Some(Part::Close);
        }
        if on(drawn.next) {
            return Some(Part::Next);
        }
        if on(drawn.previous) {
            return Some(Part::Previous);
        }
        drawn
            .entries
            .iter()
            .find(|(_, rect)| rect.contains(point))
            .map(|(index, _)| Part::Entry(*index))
    }

    /// Turns a page for a step of the wheel or a page key: on toward the
    /// end for `forward`; whether it turned.
    fn turn(&mut self, forward: bool) -> bool {
        match forward {
            true => self.next_page(),
            false => self.previous_page(),
        }
    }

    /// How wide each shown entry draws, measured in `frame` with `theme`.
    fn entry_sizes(&self, frame: &Frame, theme: &Theme) -> Vec<EntrySize> {
        let cx = MeasureCx::new(frame, theme);
        let most = MAX_TITLE_SPACES * cx.label_space;
        let check = match self.entries.iter().any(|entry| entry.checked.is_some()) {
            true => check_width(&cx),
            false => 0.0,
        };
        self.shown
            .iter()
            .map(|&at| {
                let entry = &self.entries[at];
                match entry.heading {
                    true => EntrySize {
                        lead: None,
                        rest: styled_label_width(frame, theme, &entry.heading_text()).min(most),
                    },
                    false => EntrySize {
                        lead: Some(styled_label_width(frame, theme, &entry.lead_text()).ceil()),
                        rest: check
                            + styled_label_width(frame, theme, &entry.title_text()).min(most),
                    },
                }
            })
            .collect()
    }

    /// How the entries of `sizes` are laid out in `width`, `rows` to a
    /// column at most: as many columns as fit every page whole, each as wide
    /// as its own entries, up to [`MAX_COLUMNS`], and never one left empty.
    /// Where the box may `shrink`, entries that fit one page take only the
    /// rows they need.
    fn grid(sizes: &[EntrySize], width: f32, rows: usize, gaps: Gaps, shrink: bool) -> PageGrid {
        let rows = rows.max(1);
        (1..=MAX_COLUMNS)
            .rev()
            .map(|columns| {
                let needed = sizes.len().div_ceil(columns).max(1);
                let rows = match shrink {
                    true => needed.min(rows),
                    false => rows,
                };
                PageGrid { columns, rows }
            })
            .find(|grid| {
                let filled = sizes.len().div_ceil(grid.rows).max(1);
                grid.columns == 1
                    || (grid.columns <= filled && fits(sizes, grid.columns, grid.rows, width, gaps))
            })
            .unwrap_or(PageGrid { columns: 1, rows })
    }

    /// Draws the footer along `line`: the app's words at the left, and
    /// while there is more than one page, the page named between buttons
    /// to the one before and the next at the right. Where the buttons went.
    fn draw_footer(
        &self,
        frame: &mut Frame,
        line: Rect,
        theme: &Theme,
    ) -> (Option<Rect>, Option<Rect>) {
        let scale_factor = frame.scale_factor();
        let quiet = TextColor::Token(ThemeToken::Muted);
        let footer = StyledText::plain(self.footer.as_str(), quiet).with_ellipsis();
        let pages = self.page_count();
        let mut right = line.x + line.width;
        let mut buttons = (None, None);
        if pages > 1 {
            let side = line.height;
            let next = Rect::new(right - side, line.y, side, side);
            let words = strings::fill(
                &theme.strings.page_of,
                &[&(self.page + 1).to_string(), &pages.to_string()],
            );
            let label = StyledText::plain(words, quiet);
            let width = styled_label_width(frame, theme, &label).ceil();
            let label_x = next.x - width;
            let previous = Rect::new(label_x - side, line.y, side, side);
            draw_styled_label(frame, theme, &label, Point::new(label_x, line.y), line);
            for (rect, icon, part, on) in [
                (previous, Icon::ChevronLeft, Part::Previous, self.page > 0),
                (next, Icon::ChevronRight, Part::Next, self.page + 1 < pages),
            ] {
                let state = Interaction {
                    disabled: !on,
                    hover: f32::from(u8::from(self.hovered == Some(part))),
                    ..Interaction::default()
                };
                frame.draw_look(rect, &theme.look(Role::Quiet, state, scale_factor));
                let color = match on {
                    true => theme.foreground,
                    false => theme.muted,
                };
                for stroke in icon.strokes(rect, CHEVRON, CHEVRON_STROKE, scale_factor) {
                    frame.fill_rect_over_text(stroke, color);
                }
            }
            right = previous.x;
            buttons = (Some(previous), Some(next));
        }
        let room = Rect::new(line.x, line.y, (right - line.x).max(0.0), line.height);
        draw_styled_label(frame, theme, &footer, Point::new(line.x, line.y), room);
        buttons
    }
}

impl Widget for PagedPopup {
    type Output = ();
    type Response = PagedPopupResponse;

    /// Answers the pointer while the popup is drawn: the part under it
    /// lit, a click on an entry, a page button, the close button, or
    /// outside the box; the wheel and Page Down and Page Up turn pages.
    fn handle(&mut self, input: &Input, cx: &mut EventCx<'_>) -> PagedPopupResponse {
        let Some(rect) = self.drawn.as_ref().map(|drawn| drawn.rect) else {
            return PagedPopupResponse::Ignored;
        };
        let response = match input {
            Input::Key(key) if key.mods == Mods::NONE => match key.code {
                KeyCode::PageDown => {
                    self.next_page();
                    PagedPopupResponse::Handled
                }
                KeyCode::PageUp => {
                    self.previous_page();
                    PagedPopupResponse::Handled
                }
                _ => PagedPopupResponse::Ignored,
            },
            Input::Wheel(wheel) if rect.contains(wheel.position) => {
                let down = match wheel.delta {
                    WheelDelta::Lines(delta) | WheelDelta::Pixels(delta) => delta.y,
                };
                if down != 0.0 {
                    self.turn(down < 0.0);
                }
                PagedPopupResponse::Handled
            }
            Input::PointerMoved(point) => {
                let hovered = self.part_at(*point);
                if hovered != self.hovered {
                    self.hovered = hovered;
                    cx.request_redraw();
                }
                match rect.contains(*point) {
                    true => PagedPopupResponse::Handled,
                    false => PagedPopupResponse::Ignored,
                }
            }
            Input::PointerLeft => {
                if self.hovered.take().is_some() {
                    cx.request_redraw();
                }
                PagedPopupResponse::Ignored
            }
            Input::PointerButton(button) if button.pressed => {
                match (button.button, self.part_at(button.position)) {
                    (PointerButton::Left, Some(Part::Close)) => PagedPopupResponse::Closed,
                    (PointerButton::Left, Some(Part::Entry(index))) => {
                        PagedPopupResponse::Activated(index)
                    }
                    (PointerButton::Left, Some(Part::Next)) => {
                        self.next_page();
                        PagedPopupResponse::Handled
                    }
                    (PointerButton::Left, Some(Part::Previous)) => {
                        self.previous_page();
                        PagedPopupResponse::Handled
                    }
                    _ if rect.contains(button.position) => PagedPopupResponse::Handled,
                    _ => PagedPopupResponse::Closed,
                }
            }
            _ => PagedPopupResponse::Ignored,
        };
        if response != PagedPopupResponse::Ignored {
            cx.request_redraw();
        }
        response
    }

    /// Draws the popup in `area`, the window, over a dimmed backdrop: the
    /// header, the page shown, and the footer.
    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) {
        if self.strings != theme.strings {
            self.strings = theme.strings.clone();
        }
        let scale_factor = frame.scale_factor();
        let cx = MeasureCx::new(frame, theme);
        let inset = Popup::inset(&theme.shape, scale_factor);
        let pad = (PAD_SPACES * cx.label_space).round();
        let row_pad = (f32::from(theme.shape.row_padding) * scale_factor as f32).round();
        let row_height = cx.label_line + 2.0 * row_pad;
        let header_height = frame_header_height(&cx);
        let footer_height = row_height + logical(FOOTER_LINE, scale_factor);
        let unit = TextUnit {
            across: cx.label_space,
            down: cx.label_line,
        };
        let asked = self
            .width
            .unwrap_or(Extent::Text(WINDOW_POPUP_WIDTH_SPACES));
        let width = match asked.length(true, unit, scale_factor) {
            Length::Fixed(pixels) => pixels,
            Length::Percent(share) => share * area.width,
            Length::Auto | Length::Flex(_) => area.width,
        };
        let rows = self.rows.unwrap_or(BODY_ROWS);
        let natural = (
            (width + 2.0 * (inset + pad)).ceil().min(area.width),
            (header_height + rows as f32 * row_height + footer_height + 2.0 * inset).ceil(),
        );
        let placing = PopupFrame {
            share: self.window_share,
            ..PopupFrame::default()
        };
        let fit = |size: (f32, f32)| {
            let placed = placing.placed(area, size);
            Rect::new(
                placed.x,
                placed.y,
                placed.width.min(area.width),
                placed.height.min(area.y + area.height - placed.y),
            )
        };
        // The body under the header and over the footer of the box `rect`.
        let body_of = |rect: Rect| {
            let parts = placing.parts(rect, &theme.shape, scale_factor, header_height);
            let content = parts.content;
            let top = parts.strip.y + parts.strip.height;
            let footer_top = content.y + content.height - row_height;
            let body = Rect::new(
                content.x + pad,
                top,
                (content.width - 2.0 * pad).max(0.0),
                (footer_top - logical(FOOTER_LINE, scale_factor) - top).max(0.0),
            );
            (parts, footer_top, body)
        };
        let mut rect = fit(placing.sized(area, natural));
        let gaps = Gaps {
            column: (COLUMN_GAP_SPACES * cx.label_space).round(),
            lead: (LEAD_GAP_SPACES * cx.label_space).round(),
        };
        let sizes = self.entry_sizes(frame, theme);
        let room = body_of(rect).2;
        let rows = (room.height / row_height).floor() as usize;
        // Entries that fit one page take only the rows they need, the box
        // shorter by the rest, so a few keys are not lost in a big box; a
        // window share keeps its size, as a picker does.
        let grid = Self::grid(&sizes, room.width, rows, gaps, self.window_share.is_none());
        if grid.rows < rows {
            let shorter = rect.height - (rows - grid.rows) as f32 * row_height;
            rect = fit((rect.width, shorter));
        }
        let (parts, footer_top, body) = body_of(rect);
        if placing.backdrop() {
            draw_backdrop(frame, area, theme);
        }
        let open = Popup::with_rect(rect).open(frame, theme);
        let title = frame_title(&self.title, theme);
        let mut header = FrameHeader::new(frame, theme, &title);
        header.close_lit = self.hovered == Some(Part::Close);
        let content = parts.content;
        self.per_page = grid.rows * grid.columns;
        self.page = self.page.min(self.page_count() - 1);
        let first = self.page * self.per_page;
        let last = (first + self.per_page).min(sizes.len());
        let columns = page_columns(&sizes[first..last], grid, body, gaps);
        let mut entries = Vec::new();
        let mut headings = Vec::new();
        let mut buttons = (None, None);
        frame.overlay(|frame| {
            draw_frame_header(frame, theme, &parts, &header);
            for (place, &at) in self
                .shown
                .iter()
                .skip(first)
                .take(self.per_page)
                .enumerate()
            {
                let entry = &self.entries[at];
                let (column, row) = (columns[place / grid.rows], place % grid.rows);
                let x = column.x;
                let y = body.y + row as f32 * row_height;
                let cell = Rect::new(x, y, column.width, row_height);
                if entry.heading {
                    headings.push((at, cell));
                    let text = entry.heading_text();
                    draw_styled_label(frame, theme, &text, Point::new(x, y + row_pad), cell);
                    continue;
                }
                entries.push((at, cell));
                let state = Interaction {
                    hover: f32::from(u8::from(self.hovered == Some(Part::Entry(at)))),
                    ..Interaction::default()
                };
                frame.draw_look(
                    theme.shape.highlight_band(cell, scale_factor),
                    &theme.look(Role::Item, state, scale_factor),
                );
                let text_y = y + row_pad;
                draw_styled_label(
                    frame,
                    theme,
                    &entry.lead_text(),
                    Point::new(x, text_y),
                    cell,
                );
                let mut title_x = x + column.lead + gaps.lead;
                if let Some(checked) = entry.checked {
                    let size = (cx.label_line * MARK_SHARE).round();
                    let mark_y = (text_y + (cx.label_line - size) / 2.0).round();
                    let mark = Rect::new(title_x.round(), mark_y, size, size);
                    draw_check_box(frame, mark, checked, theme.accent, theme.raised, theme);
                    title_x += check_width(&cx);
                }
                let room = Rect::new(title_x, y, (x + cell.width - title_x).max(0.0), row_height);
                draw_styled_label(
                    frame,
                    theme,
                    &entry.title_text(),
                    Point::new(title_x, text_y),
                    room,
                );
            }
            let line = logical(FOOTER_LINE, scale_factor);
            frame.fill_rect_over_text(
                Rect::new(content.x, footer_top - line, content.width, line),
                theme.border,
            );
            let footer = Rect::new(body.x, footer_top + row_pad, body.width, cx.label_line);
            buttons = self.draw_footer(frame, footer, theme);
        });
        frame.close_box(open);
        let (previous, next) = buttons;
        self.drawn = Some(DrawnPages {
            close: parts.close,
            entries,
            headings,
            next,
            previous,
            rect,
        });
    }
}

impl Response for PagedPopupResponse {
    fn is_ignored(&self) -> bool {
        matches!(self, Self::Ignored)
    }
}

// ========================================================================
// PagedEntry Implementations
// ========================================================================

impl PagedEntry {
    /// An entry led by `lead`, a key or a mark, standing for `title`.
    pub fn new(lead: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            checked: None,
            heading: false,
            lead: lead.into(),
            title: title.into(),
        }
    }

    /// A heading over the entries after it, up to the next heading: drawn
    /// quieter than they are, never clicked, and shown while the filter
    /// lets one of its entries through.
    pub fn heading(title: impl Into<String>) -> Self {
        Self {
            heading: true,
            ..Self::new("", title)
        }
    }

    /// This entry with a check box before its title, checked when
    /// `checked`: an option that is on or off.
    pub fn with_checked(self, checked: bool) -> Self {
        Self {
            checked: Some(checked),
            ..self
        }
    }

    /// The lead as drawn, in the accent color.
    fn lead_text(&self) -> StyledText {
        StyledText::plain(self.lead.as_str(), TextColor::Token(ThemeToken::Accent))
    }

    /// A heading's title as drawn, quieter than an entry's.
    fn heading_text(&self) -> StyledText {
        StyledText::plain(self.title.as_str(), TextColor::Token(ThemeToken::Muted)).with_ellipsis()
    }

    /// The title as drawn, cut with an ellipsis where it does not fit.
    fn title_text(&self) -> StyledText {
        StyledText::plain(
            self.title.as_str(),
            TextColor::Token(ThemeToken::Foreground),
        )
        .with_ellipsis()
    }
}

// ========================================================================
// Functions
// ========================================================================

/// How wide an entry's check box is with the gap after it, measured in
/// `cx`: the mark a label line's share tall, and a check box's gap.
fn check_width(cx: &MeasureCx) -> f32 {
    (cx.label_line * MARK_SHARE).round() + (LABEL_GAP_SPACES * cx.label_space).round()
}

/// How wide `column`'s entries need it, its widest lead and its whole
/// width: a lead, then the gap, then the rest, or a heading's title alone.
fn natural_column(column: &[EntrySize], gaps: Gaps) -> (f32, f32) {
    let lead = column
        .iter()
        .filter_map(|size| size.lead)
        .fold(0.0, f32::max);
    let width = column
        .iter()
        .map(|size| match size.lead {
            Some(_) => lead + gaps.lead + size.rest,
            None => size.rest,
        })
        .fold(0.0, f32::max);
    (lead, width)
}

/// Whether every page of `sizes`, `columns` of `rows` entries each, fits
/// `width` with each column as wide as its own entries.
fn fits(sizes: &[EntrySize], columns: usize, rows: usize, width: f32, gaps: Gaps) -> bool {
    sizes.chunks(columns * rows).all(|page| {
        let needs: f32 = page
            .chunks(rows)
            .map(|column| natural_column(column, gaps).1 + gaps.column)
            .sum();
        needs - gaps.column <= width
    })
}

/// The columns of `page` in `body`: each as wide as its entries, with an
/// even share of the room `grid`'s columns leave over, so a page's columns
/// line up with a full page's; none wider than `body`.
fn page_columns(page: &[EntrySize], grid: PageGrid, body: Rect, gaps: Gaps) -> Vec<PageColumn> {
    let natural: Vec<(f32, f32)> = page
        .chunks(grid.rows.max(1))
        .map(|column| natural_column(column, gaps))
        .collect();
    let used = natural
        .iter()
        .map(|(_, width)| width + gaps.column)
        .sum::<f32>()
        - gaps.column;
    let extra = ((body.width - used) / grid.columns as f32).max(0.0);
    let mut x = body.x;
    natural
        .into_iter()
        .map(|(lead, width)| {
            let column = PageColumn {
                lead,
                width: (width + extra).min(body.width).floor(),
                x,
            };
            x += column.width + gaps.column;
            column
        })
        .collect()
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::offscreen;
    use crate::input::event::ButtonInput;
    use crate::testing::{TestWindow, drawn_text};

    /// A popup of `count` entries, drawn in an 800 by 600 window.
    fn drawn(count: usize) -> (PagedPopup, Frame) {
        let mut popup = PagedPopup::new();
        let entries = (0..count)
            .map(|at| PagedEntry::new(format!("k{at}"), format!("Command {at}")))
            .collect();
        popup.set_entries("Keys", entries);
        let mut frame = offscreen::plain_frame(800, 600);
        let bounds = frame.bounds();
        popup.draw(&mut frame, bounds, &Theme::dark());
        (popup, frame)
    }

    fn press(point: Point) -> Input {
        Input::PointerButton(ButtonInput::press(PointerButton::Left, point))
    }

    #[test]
    fn test_entries_past_a_page_go_on_the_next_and_the_footer_names_the_page() {
        let (mut popup, frame) = drawn(200);
        let pages = popup.page_count();
        assert!(pages > 1, "200 entries take more than a page");
        let shown = drawn_text(&frame);
        assert!(shown.contains(&"Command 0".to_string()), "{shown:?}");
        assert!(
            !shown.contains(&"Command 199".to_string()),
            "the last on a later page"
        );
        assert!(shown.contains(&format!("Page 1 of {pages}")), "{shown:?}");
        while popup.next_page() {}
        assert_eq!(popup.page(), pages - 1);
        let mut frame = offscreen::plain_frame(800, 600);
        let bounds = frame.bounds();
        popup.draw(&mut frame, bounds, &Theme::dark());
        let shown = drawn_text(&frame);
        assert!(shown.contains(&"Command 199".to_string()), "{shown:?}");
        assert!(!popup.next_page(), "no page after the last");
    }

    #[test]
    fn test_a_page_that_holds_every_entry_has_no_page_buttons() {
        let (popup, frame) = drawn(3);
        assert_eq!(popup.page_count(), 1);
        assert!(
            popup
                .drawn
                .as_ref()
                .is_some_and(|drawn| drawn.next.is_none())
        );
        assert!(
            !drawn_text(&frame)
                .iter()
                .any(|text| text.starts_with("Page "))
        );
    }

    #[test]
    fn test_clicks_answer_with_the_entry_turn_pages_and_close_outside() {
        let (mut popup, _) = drawn(200);
        let mut window = TestWindow::new(800, 600);
        let drawn = popup.drawn.clone().expect("drawn");
        let (index, rect) = drawn.entries[1];
        let middle = |rect: Rect| Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
        assert_eq!(
            window.feed(&mut popup, &press(middle(rect))),
            PagedPopupResponse::Activated(index)
        );
        let next = drawn.next.expect("a next page button");
        assert_eq!(
            window.feed(&mut popup, &press(middle(next))),
            PagedPopupResponse::Handled
        );
        assert_eq!(popup.page(), 1);
        let page_up = Input::Key(crate::Key::new(KeyCode::PageUp, Mods::NONE));
        window.feed(&mut popup, &page_up);
        assert_eq!(popup.page(), 0, "Page Up turns back");
        let outside = Point::new(drawn.rect.x - 5.0, drawn.rect.y + drawn.rect.height + 5.0);
        assert_eq!(
            window.feed(&mut popup, &press(outside)),
            PagedPopupResponse::Closed
        );
    }

    #[test]
    fn test_a_window_share_sizes_it_as_a_picker_given_the_same() {
        let mut popup = PagedPopup::new().with_window_share(0.7, 0.6);
        let many = (0..300)
            .map(|at| PagedEntry::new(format!("k{at}"), "run"))
            .collect();
        popup.set_entries("Keys", many);
        let mut frame = offscreen::plain_frame(1000, 800);
        let bounds = frame.bounds();
        popup.draw(&mut frame, bounds, &Theme::dark());
        let rect = popup.drawn.as_ref().expect("drawn").rect;
        assert_eq!((rect.width, rect.height), (700.0, 480.0));
        assert_eq!((rect.x, rect.y), (150.0, 160.0), "in the middle");
    }

    #[test]
    fn test_the_app_sets_how_many_rows_a_page_has_and_how_wide_it_is() {
        let entries = |count: usize| {
            (0..count)
                .map(|at| PagedEntry::new(format!("k{at}"), "run"))
                .collect::<Vec<_>>()
        };
        let drawn_with = |popup: PagedPopup| {
            let mut popup = popup;
            popup.set_entries("Keys", entries(300));
            let mut frame = offscreen::plain_frame(1200, 800);
            let bounds = frame.bounds();
            popup.draw(&mut frame, bounds, &Theme::dark());
            let rect = popup.drawn.as_ref().expect("drawn").rect;
            (popup.per_page, rect.width)
        };
        let (per_page, width) = drawn_with(PagedPopup::new());
        let (fewer, _) = drawn_with(PagedPopup::new().with_rows(4));
        assert!(fewer < per_page && fewer > 0, "{fewer} under {per_page}");
        let (_, half) = drawn_with(PagedPopup::new().with_width(Extent::Fraction(0.5)));
        assert!(half > 600.0 && half < width.max(700.0) + 1.0, "{half}");
    }

    #[test]
    fn test_new_entries_go_back_to_the_first_page_and_the_same_ones_keep_it() {
        let (mut popup, _) = drawn(200);
        popup.next_page();
        let same = popup.entries.clone();
        popup.set_entries("Keys", same);
        assert_eq!(popup.page(), 1, "the same entries keep the page");
        popup.set_entries("Keys", vec![PagedEntry::new("a", "A")]);
        assert_eq!(popup.page(), 0);
    }

    /// A popup of two groups under headings, drawn in an 800 by 600 window
    /// after narrowing it to `filter`.
    fn grouped(filter: &str) -> (PagedPopup, Frame) {
        let mut popup = PagedPopup::new();
        popup.set_entries(
            "Keys",
            vec![
                PagedEntry::heading("Stage"),
                PagedEntry::new("s", "Stage the file"),
                PagedEntry::new("u", "Unstage the file"),
                PagedEntry::heading("Sync"),
                PagedEntry::new("P", "Push"),
                PagedEntry::new("F", "Pull"),
            ],
        );
        popup.set_filter(filter);
        let mut frame = offscreen::plain_frame(800, 600);
        let bounds = frame.bounds();
        popup.draw(&mut frame, bounds, &Theme::dark());
        (popup, frame)
    }

    #[test]
    fn test_headings_are_drawn_over_their_entries_and_never_clicked() {
        let (mut popup, frame) = grouped("");
        let shown = drawn_text(&frame);
        for words in ["Stage", "Stage the file", "Sync", "Pull"] {
            assert!(shown.contains(&words.to_string()), "{words}: {shown:?}");
        }
        let drawn = popup.drawn.clone().expect("drawn");
        let clickable: Vec<_> = drawn.entries.iter().map(|(index, _)| *index).collect();
        assert_eq!(clickable, [1, 2, 4, 5], "the headings are not entries");
        let (_, heading) = drawn.headings[0];
        let mut window = TestWindow::new(800, 600);
        let at = Point::new(heading.x + 2.0, heading.y + heading.height / 2.0);
        assert_eq!(
            popup.handle(&press(at), &mut window.cx()),
            PagedPopupResponse::Handled
        );
    }

    #[test]
    fn test_a_filter_keeps_the_matching_entries_under_their_headings() {
        let (mut popup, frame) = grouped("PU");
        let shown = drawn_text(&frame);
        for words in ["Sync", "Push", "Pull"] {
            assert!(shown.contains(&words.to_string()), "{words}: {shown:?}");
        }
        for words in ["Stage", "Unstage the file"] {
            assert!(!shown.contains(&words.to_string()), "{words}: {shown:?}");
        }
        let (_, entries) = popup.drawn().expect("drawn");
        let push = entries[0];
        assert_eq!(push.0, 4, "an entry keeps its index among all of them");
        let mut window = TestWindow::new(800, 600);
        let at = Point::new(push.1.x + 2.0, push.1.y + push.1.height / 2.0);
        assert_eq!(
            popup.handle(&press(at), &mut window.cx()),
            PagedPopupResponse::Activated(4)
        );
        popup.set_filter("s");
        assert_eq!(popup.filter(), "s");
        let mut frame = offscreen::plain_frame(800, 600);
        let bounds = frame.bounds();
        popup.draw(&mut frame, bounds, &Theme::dark());
        let shown = drawn_text(&frame);
        assert!(
            shown.contains(&"Stage the file".to_string()),
            "a lead matches too"
        );
        assert!(shown.contains(&"Push".to_string()), "{shown:?}");
        assert!(!shown.contains(&"Pull".to_string()), "{shown:?}");
    }

    #[test]
    fn test_screen_readers_hear_the_page_s_entries_and_click_through_them() {
        let (mut popup, mut frame) = drawn(200);
        let id = FocusId::new("keys");
        popup.access(&mut frame, id);
        let text = crate::testing::ui_text(&frame, "t");
        assert!(
            text.contains("Keys") && text.contains("k1 Command 1"),
            "{text}"
        );
        assert!(text.contains("Next Page"), "{text}");
        assert!(!text.contains("Command 199"), "a later page is not read");
        let next = AccessAction::Click(id.child(NEXT_NODE));
        assert_eq!(popup.access_action(id, next), PagedPopupResponse::Handled);
        assert_eq!(popup.page(), 1);
        let entry = popup.drawn.as_ref().expect("drawn").entries[0].0;
        let click = AccessAction::Click(id.child(entry as u64));
        assert_eq!(
            popup.access_action(id, click),
            PagedPopupResponse::Activated(entry)
        );
        let close = AccessAction::Click(id.child(CLOSE_NODE));
        assert_eq!(popup.access_action(id, close), PagedPopupResponse::Closed);
    }

    #[test]
    fn test_a_few_entries_take_a_shorter_box_as_wide_as_a_full_one() {
        let rect_of = |count: usize| {
            let mut popup = PagedPopup::new();
            let entries = (0..count)
                .map(|at| PagedEntry::new(format!("k{at}"), "run"))
                .collect();
            popup.set_entries("Keys", entries);
            let mut frame = offscreen::plain_frame(1000, 800);
            let bounds = frame.bounds();
            popup.draw(&mut frame, bounds, &Theme::dark());
            popup.drawn.as_ref().expect("drawn").rect
        };
        let (few, full) = (rect_of(3), rect_of(300));
        assert_eq!(few.width, full.width);
        assert!(few.height < full.height / 2.0, "{few:?} against {full:?}");
    }

    #[test]
    fn test_a_window_share_keeps_its_size_whatever_it_lists() {
        let rect_of = |count: usize| {
            let mut popup = PagedPopup::new().with_window_share(0.7, 0.6);
            let entries = (0..count)
                .map(|at| PagedEntry::new(format!("k{at}"), "run"))
                .collect();
            popup.set_entries("Keys", entries);
            let mut frame = offscreen::plain_frame(1000, 800);
            let bounds = frame.bounds();
            popup.draw(&mut frame, bounds, &Theme::dark());
            popup.drawn.as_ref().expect("drawn").rect
        };
        assert_eq!(rect_of(3), rect_of(300));
    }

    /// Spaces between columns and after a lead, in pixels.
    const GAPS: Gaps = Gaps {
        column: 20.0,
        lead: 10.0,
    };

    /// An entry `lead` then `rest` pixels wide.
    fn sized(lead: f32, rest: f32) -> EntrySize {
        EntrySize {
            lead: Some(lead),
            rest,
        }
    }

    #[test]
    fn test_short_entries_take_as_many_columns_as_fit_past_three() {
        // Each column is 100 wide: 4 and their 3 gaps take 460 of 470.
        let sizes = vec![sized(30.0, 60.0); 40];
        let grid = PagedPopup::grid(&sizes, 470.0, 10, GAPS, false);
        assert_eq!(
            grid,
            PageGrid {
                columns: 4,
                rows: 10
            }
        );
        let narrow = PagedPopup::grid(&sizes, 459.0, 10, GAPS, false);
        assert_eq!(narrow.columns, 3, "a fourth does not fit");
    }

    #[test]
    fn test_one_long_title_widens_only_its_own_column() {
        // Two columns of 2 rows; the second holds the long one.
        let mut sizes = vec![sized(30.0, 60.0); 4];
        sizes[3] = sized(30.0, 260.0);
        let grid = PagedPopup::grid(&sizes, 420.0, 2, GAPS, false);
        assert_eq!(grid.columns, 2, "100 + 20 + 300 fits 420 exactly");
        let body = Rect::new(0.0, 0.0, 420.0, 40.0);
        let columns = page_columns(&sizes, grid, body, GAPS);
        assert_eq!(columns[0].width, 100.0);
        assert_eq!((columns[1].x, columns[1].width), (120.0, 300.0));
    }

    #[test]
    fn test_every_page_must_fit_its_columns_not_just_the_first() {
        // The second page's entries are too wide for two columns.
        let mut sizes = vec![sized(30.0, 60.0); 4];
        sizes.extend(vec![sized(30.0, 200.0); 4]);
        let grid = PagedPopup::grid(&sizes, 300.0, 2, GAPS, false);
        assert_eq!(grid.columns, 1);
    }

    #[test]
    fn test_a_heading_needs_only_its_title_and_leads_line_up_per_column() {
        let heading = EntrySize {
            lead: None,
            rest: 50.0,
        };
        let sizes = [heading, sized(20.0, 40.0), sized(35.0, 40.0)];
        let (lead, width) = natural_column(&sizes, GAPS);
        assert_eq!(
            (lead, width),
            (35.0, 85.0),
            "titles start after the widest lead"
        );
    }

    #[test]
    fn test_a_few_entries_take_fewer_rows_only_where_the_box_may_shrink() {
        let sizes = vec![sized(30.0, 60.0); 6];
        let shrunk = PagedPopup::grid(&sizes, 470.0, 10, GAPS, true);
        assert_eq!(
            shrunk,
            PageGrid {
                columns: 3,
                rows: 2
            },
            "no empty fourth"
        );
        let kept = PagedPopup::grid(&sizes, 470.0, 10, GAPS, false);
        assert_eq!(kept.rows, 10);
    }
}
