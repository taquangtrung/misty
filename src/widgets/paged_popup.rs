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

/// The most columns a page has.
const MAX_COLUMNS: usize = 3;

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

/// How a page's entries are laid out.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PageGrid {
    /// How many columns a page has.
    columns: usize,
    /// The width of one column, in pixels.
    column_width: f32,
    /// How many rows a column has.
    rows: usize,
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

    /// How the entries are laid out in `body`, measured in `frame` with
    /// `theme`, each row `row_height` tall: as many columns of the widest
    /// entry as fit, up to three.
    fn grid(&self, frame: &Frame, theme: &Theme, body: Rect, row_height: f32) -> PageGrid {
        let cx = MeasureCx::new(frame, theme);
        let space = cx.label_space;
        let gap = (COLUMN_GAP_SPACES * space).round();
        let lead = self.lead_width(frame, theme);
        let title = self
            .entries
            .iter()
            .filter(|entry| !entry.heading)
            .map(|entry| styled_label_width(frame, theme, &entry.title_text()))
            .fold(0.0, f32::max)
            .min(MAX_TITLE_SPACES * space);
        let checks = self.entries.iter().any(|entry| entry.checked.is_some());
        let check = match checks {
            true => check_width(&cx),
            false => 0.0,
        };
        let natural = lead + (LEAD_GAP_SPACES * space).round() + check + title;
        let fit = ((body.width + gap) / (natural + gap).max(1.0)).floor() as usize;
        let columns = fit.clamp(1, MAX_COLUMNS);
        let column_width = ((body.width - (columns - 1) as f32 * gap) / columns as f32)
            .floor()
            .max(0.0);
        let rows = ((body.height / row_height).floor() as usize).max(1);
        PageGrid {
            columns,
            column_width,
            rows,
        }
    }

    /// How wide the widest lead is, in the label font.
    fn lead_width(&self, frame: &Frame, theme: &Theme) -> f32 {
        self.entries
            .iter()
            .filter(|entry| !entry.heading)
            .map(|entry| styled_label_width(frame, theme, &entry.lead_text()).ceil())
            .fold(0.0, f32::max)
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
        let mut grid = self.grid(frame, theme, body_of(rect).2, row_height);
        // Entries that fit one page take only the rows they need, the box
        // shorter by the rest, so a few keys are not lost in a big box; a
        // window share keeps its size, as a picker does.
        let needed = self.shown.len().div_ceil(grid.columns).max(1);
        if needed < grid.rows && self.window_share.is_none() {
            let shorter = rect.height - (grid.rows - needed) as f32 * row_height;
            rect = fit((rect.width, shorter));
            grid.rows = needed;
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
        let lead_width = self.lead_width(frame, theme);
        let lead_gap = (LEAD_GAP_SPACES * cx.label_space).round();
        let gap = (COLUMN_GAP_SPACES * cx.label_space).round();
        let first = self.page * self.per_page;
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
                let (column, row) = (place / grid.rows, place % grid.rows);
                let x = body.x + column as f32 * (grid.column_width + gap);
                let y = body.y + row as f32 * row_height;
                let cell = Rect::new(x, y, grid.column_width, row_height);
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
                let mut title_x = x + lead_width + lead_gap;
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
}
