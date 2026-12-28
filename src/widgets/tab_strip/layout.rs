//! Where the parts of a tab strip are, as plain geometry: which tabs fit,
//! each tab's body, icon, mark, and close button, the new-tab button, and what a point
//! hits. No drawing happens here, so the layout can be tested alone and the
//! drawing and the hit testing always agree.

use super::super::super::base::geometry::{Point, Rect};
use super::{Tab, TabBadge, TabClose, TabStripHit, TabStyle, TabWidth};
use crate::render::font::CellMetrics;

// ========================================================================
// Constants
// ========================================================================

/// The strip's height as a multiple of the cell height.
const STRIP_HEIGHT_RATIO: f32 = 2.0;

/// The width of the strip's buttons as a multiple of the cell height,
/// the same however tall the strip is, so a taller strip gives its tabs
/// more room above and below without widening them.
const BUTTON_RATIO: f32 = 1.6;

/// The close button's side as a share of a strip button's width.
const CLOSE_SHARE: f32 = 0.6;

/// The least room a tab makes for its title, in [`label_space`] units, so
/// a short title still gives a tab wide enough to aim at.
///
/// [`label_space`]: crate::widgets::label_space
const MIN_TITLE_SPACES: f32 = 6.0;

/// The most room a tab makes for its title, in [`label_space`] units; a
/// longer title ends in an ellipsis.
///
/// [`label_space`]: crate::widgets::label_space
const MAX_TITLE_SPACES: f32 = 20.0;

/// The space between a tab's icon or spinner and its title, in
/// [`label_space`] units.
///
/// [`label_space`]: crate::widgets::label_space
const LEAD_GAP_SPACES: f32 = 0.5;

/// The icon's side as a share of the cell height.
const ICON_SHARE: f32 = 0.75;

/// The pixels a rounded width may have lost, given back to the title's
/// room so a title the tab was sized for is never cut.
const ROUNDING_SLACK: f32 = 0.5;

/// The prev and next buttons when both overflow directions show.
const BOTH_STEP_BUTTONS: usize = 2;

/// How much of the narrowest tab shows at the right end of an overflowing strip
/// past which tabs are hidden, so the strip plainly goes on.
const PEEK_SHARE: f32 = 0.6;

/// Minimum width in logical pixels for the tab peeking at the right end of
/// an overflowing strip, so it stays legible even with a compact font.
const MIN_PEEK_WIDTH: f32 = 60.0;

// ========================================================================
// Data Structures
// ========================================================================

/// Where the parts of a tab strip are, in physical pixels. Only the tabs
/// that fit are laid out: the strip scrolls by whole tabs, starting at
/// `first` shown whole, with part of the tab after them showing where tabs
/// past the right end are hidden.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TabStripLayout {
    /// The whole strip.
    pub(crate) bar: Rect,
    /// The index of the first tab shown.
    pub(crate) first: usize,
    /// The largest `first` worth scrolling to: from it on, every remaining
    /// tab fits.
    pub(crate) last_first: usize,
    /// The new-tab button, just after the last tab shown (and any overflow
    /// navigation buttons), or `None` on a strip without one.
    pub(crate) new_tab: Option<Rect>,
    /// The next-tab button when tabs overflow, or `None` when all tabs fit.
    pub(crate) next_tab: Option<Rect>,
    /// The previous-tab button when tabs overflow, or `None` when all tabs fit.
    pub(crate) prev_tab: Option<Rect>,
    /// Physical pixels per logical pixel.
    pub(crate) scale_factor: f64,
    /// The tabs shown, left to right.
    pub(crate) slots: Vec<TabSlot>,
    /// The tab list button when tabs overflow, or `None` when all tabs fit
    /// or the strip goes without one.
    pub(crate) tab_list: Option<Rect>,
}

/// How a strip's tabs are drawn: where their close buttons show and how
/// wide they are.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct TabOptions {
    /// Which tabs show their close button.
    pub(crate) close: TabClose,
    /// The strip's height as a multiple of the cell height, or `None` for
    /// the default.
    pub(crate) height_ratio: Option<f32>,
    /// The fewest logical pixels wide any tab may be, or `0.0` for the
    /// title-based minimum alone.
    pub(crate) min_width: f32,
    /// Whether the strip goes without its new-tab button.
    pub(crate) no_new_tab: bool,
    /// When set, overflowing tabs compress down to at least this many logical
    /// pixels before the strip scrolls.
    pub(crate) shrink_min_width: Option<f32>,
    /// How the tabs that are not active are drawn.
    pub(crate) style: TabStyle,
    /// Whether the strip has a tab list button when its tabs overflow.
    pub(crate) tab_list: bool,
    /// How wide each tab is.
    pub(crate) width: TabWidth,
}

/// Where one shown tab is.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TabSlot {
    /// The whole tab, which activates it.
    pub(crate) body: Rect,
    /// The close button inside the tab, at its right.
    pub(crate) close: Rect,
    /// Where the spinner or a dot goes, at the tab's right: the close
    /// button's square, or one made for the spinner in a strip without
    /// close buttons; empty in a tab with neither.
    pub(crate) mark: Rect,
    /// The tab's index among all tabs.
    pub(crate) index: usize,
    /// Whether only part of the tab shows, at an end of an overflowing
    /// strip: `body` is the part shown, its start, while the title, icon,
    /// and close button keep their places in the whole tab, cut to `body`.
    pub(crate) peek: bool,
    /// Where the icon goes, a square before the title (the spinner's too,
    /// in a strip of icons alone), or `None` for a tab showing neither.
    pub(crate) lead: Option<Rect>,
    /// How wide the title may be drawn before it is cut, in pixels: the
    /// room the tab was sized for, less what cutting it to the strip took.
    pub(crate) title_room: f32,
    /// Where the title text starts.
    pub(crate) title_origin: Point,
}

/// What a tab shows beside its title, which its width makes room for.
#[derive(Clone, Copy, Debug, Default)]
struct Marks {
    /// Whether an icon (or, in a strip of icons alone, a spinner) goes
    /// before the title.
    lead: bool,
    /// Whether a spinner goes after the title in a strip without close
    /// buttons, which leaves no room there otherwise.
    trail: bool,
    /// The cells a badge's counts take past its square, after the title.
    extra_cells: f32,
}

/// The sizes every tab shares, in physical pixels.
#[derive(Clone, Copy, Debug)]
struct TabSizes {
    /// The width of the prev, next, and new-tab buttons.
    button: f32,
    /// The close button's side.
    close: f32,
    /// The side of the square a spinner takes after the title in a strip
    /// without close buttons.
    mark: f32,
    /// One cell's width, which a badge's count is drawn in.
    cell: f32,
    /// The icon's side.
    icon: f32,
    /// Whether each tab is a square showing only its icon.
    icon_only: bool,
    /// The strip's height.
    height: f32,
    /// The space left of the title and right of the close button.
    padding: f32,
    /// One unit of the space around the titles, in their font.
    space: f32,
    /// How far below the strip's top the title's line box starts.
    title_top: f32,
}

// ========================================================================
// TabStripLayout Implementations
// ========================================================================

/// How tall a strip is for cells of `metrics`, `height_ratio` of the
/// cell height, or the default.
pub(crate) fn strip_height(metrics: CellMetrics, height_ratio: Option<f32>) -> f32 {
    TabSizes::new(metrics, metrics.width, TabClose::default(), height_ratio).height
}

impl TabStripLayout {
    /// The layout of `tabs` along the top of `area` in cells of `metrics`,
    /// its gaps in [`label_space`](crate::widgets::label_space) units of
    /// `space` pixels, on a display scaled by `scale_factor`, drawn as
    /// `options` says,
    /// their titles `title_widths` wide (one for each tab, as labels in the
    /// label font, in pixels), scrolled to start at `first` or as close to
    /// it as still fills the strip, and scrolled further if needed to show
    /// the tab at index `reveal`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        area: Rect,
        metrics: CellMetrics,
        space: f32,
        scale_factor: f64,
        options: TabOptions,
        tabs: &[Tab],
        title_widths: &[f32],
        first: usize,
        reveal: Option<usize>,
    ) -> Self {
        let sizes = TabSizes {
            icon_only: options.width == TabWidth::Icon,
            ..TabSizes::new(metrics, space, options.close, options.height_ratio)
        };
        let bar = Rect::new(area.x, area.y, area.width, sizes.height.min(area.height));
        let button_width = sizes.button;
        let new_tab_width = if options.no_new_tab {
            0.0
        } else {
            button_width
        };
        let step_buttons = BOTH_STEP_BUTTONS as f32 * button_width;
        // The buttons after the tabs however far an overflowing strip is
        // scrolled: the tab list button and the new-tab button.
        let tab_list_width = if options.tab_list { button_width } else { 0.0 };
        let fixed_buttons = tab_list_width + new_tab_width;
        // Part of the next tab shows at the right end only where a whole tab
        // still fits before it. At the left end the previous-tab button says
        // tabs are hidden, so the first tab shown is shown whole.
        let narrowest = sizes.tab_width(0.0, Marks::default());
        let narrowest = match options.shrink_min_width {
            Some(floor) if floor > 0.0 => narrowest.min((floor * scale_factor as f32).round()),
            Some(_) | None => narrowest,
        };
        let min_peek = (MIN_PEEK_WIDTH * scale_factor as f32).round();
        let right_peek = (narrowest * PEEK_SHARE)
            .round()
            .max(min_peek.min(narrowest));
        let between = area.width - step_buttons - fixed_buttons - right_peek;
        let right_peek = if between >= narrowest {
            right_peek
        } else {
            0.0
        };
        let full_viewport = (area.width - new_tab_width).max(0.0);
        let full_widths = tab_widths(
            tabs,
            title_widths,
            sizes,
            options,
            scale_factor,
            full_viewport,
        );
        // Exact shares add up to the strip give or take a rounding error,
        // which must not count as overflowing it.
        let overflowing = last_first(&full_widths, full_viewport + ROUNDING_SLACK) > 0;
        let (first, last_first, viewport, widths, prev_tab, has_next) = match overflowing {
            false => (0, 0, full_viewport, full_widths, None, false),
            true => {
                let end_viewport = (area.width - button_width - fixed_buttons).max(0.0);
                let mid_viewport = (area.width - step_buttons - fixed_buttons).max(0.0);
                let widths = tab_widths(
                    tabs,
                    title_widths,
                    sizes,
                    options,
                    scale_factor,
                    mid_viewport,
                );
                // At the end no part of a tab shows; between, part of the next.
                let last_first = last_first(&widths, end_viewport + ROUNDING_SLACK);
                let first = scroll_to_reveal(
                    &widths,
                    mid_viewport - right_peek + ROUNDING_SLACK,
                    first.min(last_first),
                    reveal,
                );
                let has_prev = first > 0;
                let prev_w = if has_prev { button_width } else { 0.0 };
                let no_next_viewport = (area.width - prev_w - fixed_buttons).max(0.0);
                let tail: f32 = widths[first..].iter().sum();
                let has_next = first + 1 < tabs.len() && tail > no_next_viewport + ROUNDING_SLACK;
                let next_w = if has_next { button_width } else { 0.0 };
                let viewport = (area.width - prev_w - next_w - fixed_buttons).max(0.0);
                let prev_tab = has_prev.then(|| Rect::new(bar.x, bar.y, button_width, bar.height));
                (first, last_first, viewport, widths, prev_tab, has_next)
            }
        };
        let tabs_x = bar.x
            + if prev_tab.is_some() {
                button_width
            } else {
                0.0
            };
        let after = if has_next { right_peek } else { 0.0 };
        let room = viewport - after + ROUNDING_SLACK;
        let mut slots = Vec::new();
        // Where the next tab starts, unrounded; each tab's edges are rounded
        // from where they truly fall.
        let start = tabs_x;
        let mut x = start;
        let mut next = first;
        for (index, &width) in widths.iter().enumerate().skip(first) {
            let shown_width = match index == first {
                // The first tab is shown even when it is too wide, cut down
                // to the strip.
                true => width.min(viewport.max(0.0)),
                false if x - start + width <= room => width,
                false => break,
            };
            let (left, right) = (x.round(), (x + shown_width).round());
            let marks = sizes.marks(&tabs[index]);
            slots.push(sizes.slot(index, left, bar.y, right - left, marks));
            x += shown_width;
            next = index + 1;
        }
        // What room is left before the next-tab button shows part of the tab
        // after, never less than the part saved for it.
        if after > 0.0 && next < tabs.len() {
            let left = x.round();
            let end = (tabs_x + viewport).round();
            let shown = Rect::new(left, bar.y, (end - left).max(0.0), bar.height);
            slots.push(sizes.peek(
                next,
                left,
                bar.y,
                widths[next],
                sizes.marks(&tabs[next]),
                shown,
            ));
            x = tabs_x + viewport;
        }
        let right_x = x.min(tabs_x + viewport).round();
        let next_tab = has_next.then(|| Rect::new(right_x, bar.y, button_width, bar.height));
        let tab_list_x = right_x + if has_next { button_width } else { 0.0 };
        let tab_list = (overflowing && options.tab_list)
            .then(|| Rect::new(tab_list_x, bar.y, button_width, bar.height));
        let new_tab_x = tab_list_x + tab_list.map_or(0.0, |rect| rect.width);
        Self {
            bar,
            first,
            last_first,
            new_tab: (!options.no_new_tab)
                .then(|| Rect::new(new_tab_x, bar.y, button_width, bar.height)),
            next_tab,
            prev_tab,
            scale_factor,
            slots,
            tab_list,
        }
    }

    /// What `point` hits, with tab indices looked up in `tabs`, the tabs the
    /// layout was made from.
    pub(crate) fn hit(&self, point: Point, tabs: &[Tab]) -> Option<TabStripHit> {
        if !self.bar.contains(point) {
            return None;
        }
        if self.prev_tab.is_some_and(|rect| rect.contains(point)) {
            return Some(TabStripHit::PrevTab);
        }
        if self.next_tab.is_some_and(|rect| rect.contains(point)) {
            return Some(TabStripHit::NextTab);
        }
        if self.tab_list.is_some_and(|rect| rect.contains(point)) {
            return Some(TabStripHit::TabList);
        }
        if self.new_tab.is_some_and(|rect| rect.contains(point)) {
            return Some(TabStripHit::NewTab);
        }
        let slot = self.slots.iter().find(|slot| slot.body.contains(point))?;
        let tab = tabs.get(slot.index)?;
        // Part of a tab is there to be gone to, not closed.
        match tab.closable && !slot.peek && slot.close.contains(point) {
            true => Some(TabStripHit::Close(tab.id)),
            false => Some(TabStripHit::Tab(tab.id)),
        }
    }

    /// The gap among the tabs shown nearest `point` while it is over the
    /// strip: the index of the tab it comes before (one past the last tab
    /// shown for the gap after it) and its x. `None` off the strip or with
    /// no tab shown.
    pub(crate) fn gap_at(&self, point: Point) -> Option<(usize, f32)> {
        if !self.bar.contains(point) {
            return None;
        }
        let last = self.slots.last()?;
        let before = self
            .slots
            .iter()
            .find(|slot| point.x < slot.body.x + slot.body.width / 2.0);
        Some(match before {
            Some(slot) => (slot.index, slot.body.x),
            None => (last.index + 1, last.body.x + last.body.width),
        })
    }
}

// ========================================================================
// TabSizes Implementations
// ========================================================================

impl TabSizes {
    /// The sizes for cells of `metrics`, `height_ratio` of the cell height
    /// tall (or the default), making room for a close button unless
    /// `close` shows none.
    fn new(metrics: CellMetrics, space: f32, close: TabClose, height_ratio: Option<f32>) -> Self {
        let ratio = height_ratio.unwrap_or(STRIP_HEIGHT_RATIO);
        let height = (metrics.height * ratio).round();
        let button = (metrics.height * BUTTON_RATIO).round();
        let mark = (button * CLOSE_SHARE).round();
        let close = match close {
            TabClose::ActiveOrHovered | TabClose::Hovered => mark,
            TabClose::Never => 0.0,
        };
        Self {
            button,
            close,
            mark,
            cell: metrics.width,
            icon: (metrics.height * ICON_SHARE).round(),
            icon_only: false,
            height,
            padding: space.round(),
            space,
            title_top: ((height - metrics.height) / 2.0).round(),
        }
    }

    /// What `tab` shows beside its title in this strip: its spinner goes in
    /// the icon's place only in a strip of icons alone.
    fn marks(&self, tab: &Tab) -> Marks {
        match self.icon_only {
            true => Marks {
                lead: tab.busy || tab.icon.is_some(),
                trail: false,
                extra_cells: 0.0,
            },
            // Without a close button to share its square with, a busy,
            // waiting, or badged tab makes a square of its own.
            false => Marks {
                lead: tab.icon.is_some(),
                trail: self.close == 0.0 && (tab.busy || tab.attention || tab.badge.is_some()),
                extra_cells: tab.badge.as_ref().map_or(0.0, TabBadge::extra_cells),
            },
        }
    }

    /// The width of a tab whose title is `title` pixels wide, with `marks`
    /// beside it.
    fn tab_width(&self, title: f32, marks: Marks) -> f32 {
        if self.icon_only {
            return self.height;
        }
        let room = title.clamp(MIN_TITLE_SPACES * self.space, MAX_TITLE_SPACES * self.space);
        let lead = self.lead_width(marks);
        let extra = (marks.extra_cells * self.cell).ceil();
        (2.0 * self.padding + lead + room + self.trail_width(marks) + extra).round()
    }

    /// The width the icon takes before the title, its gap included.
    fn lead_width(&self, marks: Marks) -> f32 {
        match marks.lead {
            true => self.icon + (LEAD_GAP_SPACES * self.space).round(),
            false => 0.0,
        }
    }

    /// The side of the square after the title: the close button's, else
    /// the spinner's where `marks` has one there.
    fn trail_width(&self, marks: Marks) -> f32 {
        match marks.trail {
            true => self.mark,
            false => self.close,
        }
    }

    /// The slot of the tab at `index`, `width` wide from `x`, `y`, with
    /// `marks` beside its title.
    fn slot(&self, index: usize, x: f32, y: f32, width: f32, marks: Marks) -> TabSlot {
        if self.icon_only {
            return self.icon_slot(index, x, y, width, marks.lead);
        }
        let inset = (self.padding / 2.0).round();
        let close_x = x + width - inset - self.close;
        let close_y = y + ((self.height - self.close) / 2.0).round();
        let trail = self.trail_width(marks);
        let extra = (marks.extra_cells * self.cell).ceil();
        let mark = Rect::new(
            x + width - inset - trail - extra,
            y + ((self.height - trail) / 2.0).round(),
            trail + extra,
            trail,
        );
        let lead_width = self.lead_width(marks);
        let lead = marks.lead.then(|| {
            let icon_y = y + ((self.height - self.icon) / 2.0).round();
            Rect::new(x + self.padding, icon_y, self.icon, self.icon)
        });
        let title_x = x + self.padding + lead_width;
        // The half pixel gives back what rounding the tab's width took.
        let free = width - 2.0 * self.padding - lead_width - trail - extra + ROUNDING_SLACK;
        TabSlot {
            body: Rect::new(x, y, width, self.height),
            close: Rect::new(close_x, close_y, self.close, self.close),
            index,
            mark,
            lead,
            peek: false,
            title_room: free.max(0.0),
            title_origin: Point::new(title_x, y + self.title_top),
        }
    }

    /// The slot of the tab at `index`, a square `width` wide from `x`, `y`,
    /// its icon or spinner centered when `has_lead`, with no room for a
    /// title, a mark, or a close button.
    fn icon_slot(&self, index: usize, x: f32, y: f32, width: f32, has_lead: bool) -> TabSlot {
        let icon_x = x + ((width - self.icon) / 2.0).round();
        let icon_y = y + ((self.height - self.icon) / 2.0).round();
        let middle = Point::new(x + width / 2.0, y + self.title_top);
        TabSlot {
            body: Rect::new(x, y, width, self.height),
            close: Rect::new(middle.x, middle.y, 0.0, 0.0),
            index,
            mark: Rect::new(middle.x, middle.y, 0.0, 0.0),
            lead: has_lead.then(|| Rect::new(icon_x, icon_y, self.icon, self.icon)),
            peek: false,
            title_room: 0.0,
            title_origin: middle,
        }
    }

    /// The slot of the tab at `index`, laid out whole `width` wide from
    /// `x`, `y`, with `marks` beside its title, of which only `shown`
    /// shows.
    fn peek(&self, index: usize, x: f32, y: f32, width: f32, marks: Marks, shown: Rect) -> TabSlot {
        TabSlot {
            body: shown,
            peek: true,
            ..self.slot(index, x, y, width.round(), marks)
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Each tab's width across `viewport`: never less than its title needs or
/// `options.min_width`, nor more than the widest a tab is drawn; with
/// [`TabWidth::Equal`], the widest of those for every tab.
fn tab_widths(
    tabs: &[Tab],
    title_widths: &[f32],
    sizes: TabSizes,
    options: TabOptions,
    scale_factor: f64,
    viewport: f32,
) -> Vec<f32> {
    // Exact, not floored: the edges are rounded where they are placed, so as
    // the strip widens each edge moves a pixel at a time, where floored shares
    // held still and then jumped a pixel per tab before them.
    let share = match options.width {
        TabWidth::Fill if !tabs.is_empty() => viewport / tabs.len() as f32,
        TabWidth::Equal | TabWidth::Fill | TabWidth::Fit | TabWidth::Icon => 0.0,
    };
    // A square stays one, whatever the least width.
    let min_width = match options.width {
        TabWidth::Icon => 0.0,
        TabWidth::Equal | TabWidth::Fill | TabWidth::Fit => {
            (options.min_width * scale_factor as f32).round()
        }
    };
    let widths: Vec<f32> = tabs
        .iter()
        .zip(title_widths)
        .map(|(tab, &title)| {
            let marks = sizes.marks(tab);
            let fit = sizes.tab_width(title, marks).max(min_width);
            let widest = sizes.tab_width(f32::INFINITY, marks);
            fit.max(share.min(widest))
        })
        .collect();
    let widths = match options.width {
        TabWidth::Equal => {
            let widest = widths.iter().copied().fold(0.0, f32::max);
            vec![widest; widths.len()]
        }
        TabWidth::Fill | TabWidth::Fit | TabWidth::Icon => widths,
    };
    let Some(shrink_logical) = options.shrink_min_width else {
        return widths;
    };
    if widths.is_empty() || options.width == TabWidth::Icon {
        return widths;
    }
    let total: f32 = widths.iter().sum();
    if total <= viewport + ROUNDING_SLACK {
        return widths;
    }
    let floor = (shrink_logical * scale_factor as f32).round();
    match options.width {
        TabWidth::Equal => {
            let shrunk = (viewport / widths.len() as f32).max(floor).min(widths[0]);
            vec![shrunk; widths.len()]
        }
        TabWidth::Fill | TabWidth::Fit => {
            let scale = viewport / total;
            widths
                .into_iter()
                .map(|width| (width * scale).max(floor).min(width))
                .collect()
        }
        TabWidth::Icon => widths,
    }
}

/// The smallest index from which every tab of `widths` fits in `viewport`
/// pixels; the last tab's index when even it alone does not fit.
fn last_first(widths: &[f32], viewport: f32) -> usize {
    let mut total = 0.0;
    for (index, width) in widths.iter().enumerate().rev() {
        total += width;
        if total > viewport {
            return (index + 1).min(widths.len() - 1);
        }
    }
    0
}

/// `first`, moved as little as needed for the tab at `reveal` to fit in
/// `viewport` pixels along with the tabs before it from `first` on.
fn scroll_to_reveal(widths: &[f32], viewport: f32, first: usize, reveal: Option<usize>) -> usize {
    let Some(reveal) = reveal.filter(|&reveal| reveal < widths.len()) else {
        return first;
    };
    if reveal <= first {
        return reveal;
    }
    let mut first = first;
    while first < reveal && widths[first..=reveal].iter().sum::<f32>() > viewport {
        first += 1;
    }
    first
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::super::TabId;
    use super::*;
    use crate::base::text;

    /// The strip's height ratio the pixel figures below are worked out at.
    const RATIO: f32 = 1.6;

    /// A 32 pixel strip at [`RATIO`]: padding 10, close button 19 (rounded
    /// from 19.2), new-tab button 32 wide.
    const METRICS: CellMetrics = CellMetrics {
        baseline: 15.0,
        height: 20.0,
        width: 10.0,
    };

    /// The default options at [`RATIO`].
    fn options() -> TabOptions {
        TabOptions {
            tab_list: true,
            height_ratio: Some(RATIO),
            ..TabOptions::default()
        }
    }

    /// Tabs titled with `cells` characters each, ids 0 up.
    fn tabs(cells: &[usize]) -> Vec<Tab> {
        cells
            .iter()
            .enumerate()
            .map(|(index, &cells)| Tab::new(TabId(index as u64), "x".repeat(cells)))
            .collect()
    }

    /// The widths of `tabs`' titles on the cell grid of `metrics`.
    fn cell_widths(tabs: &[Tab], metrics: CellMetrics) -> Vec<f32> {
        tabs.iter()
            .map(|tab| text::width(&tab.title) as f32 * metrics.width)
            .collect()
    }

    fn layout(width: f32, tabs: &[Tab], first: usize, reveal: Option<usize>) -> TabStripLayout {
        TabStripLayout::new(
            Rect::new(0.0, 0.0, width, 600.0),
            METRICS,
            METRICS.width,
            1.0,
            options(),
            tabs,
            &cell_widths(tabs, METRICS),
            first,
            reveal,
        )
    }

    #[test]
    fn test_tab_width_follows_the_title_between_its_bounds() {
        let tabs = tabs(&[1, 10, 50]);
        let layout = layout(2000.0, &tabs, 0, None);
        let widths: Vec<f32> = layout.slots.iter().map(|slot| slot.body.width).collect();
        // Padding 2 * 10, close 19, title 6, 10, and 20 cells.
        assert_eq!(widths, [99.0, 139.0, 239.0]);
        let rooms: Vec<f32> = layout.slots.iter().map(|slot| slot.title_room).collect();
        assert_eq!(
            rooms,
            [60.5, 100.5, 200.5],
            "the room sized for, cut at 20 cells"
        );
        assert_eq!(
            layout.new_tab.expect("a new-tab button").x,
            99.0 + 139.0 + 239.0
        );
    }

    /// `tabs` laid out from 0 in a strip `width` wide, drawn as `options`
    /// says.
    fn layout_with(options: TabOptions, width: f32, tabs: &[Tab]) -> TabStripLayout {
        let area = Rect::new(0.0, 0.0, width, 600.0);
        let widths = cell_widths(tabs, METRICS);
        TabStripLayout::new(
            area,
            METRICS,
            METRICS.width,
            1.0,
            options,
            tabs,
            &widths,
            0,
            None,
        )
    }

    #[test]
    fn test_filling_tabs_share_the_strip_up_to_the_widest_a_tab_gets() {
        let fill = TabOptions {
            width: TabWidth::Fill,
            ..options()
        };
        let widths = |layout: TabStripLayout| -> Vec<f32> {
            layout.slots.iter().map(|slot| slot.body.width).collect()
        };
        // 432 less the 32 wide new-tab button leaves 400 to share.
        assert_eq!(
            widths(layout_with(fill, 432.0, &tabs(&[1, 1]))),
            [200.0, 200.0]
        );
        assert_eq!(
            widths(layout_with(fill, 432.0, &tabs(&[1]))),
            [239.0],
            "a lone tab stops at 20 cells of title"
        );
        assert_eq!(
            widths(layout_with(fill, 464.0, &tabs(&[1, 1, 1, 1, 1]))),
            [99.0, 99.0, 99.0, 71.0],
            "never narrower than its title needs; the remaining two scroll, part of the first showing"
        );
    }

    #[test]
    fn test_equal_tabs_all_take_the_widest_title_s_width_up_to_the_longest_a_title_gets() {
        let equal = TabOptions {
            width: TabWidth::Equal,
            ..options()
        };
        let widths = |tabs: &[Tab]| -> Vec<f32> {
            let layout = layout_with(equal, 2000.0, tabs);
            layout.slots.iter().map(|slot| slot.body.width).collect()
        };
        assert_eq!(widths(&tabs(&[1, 10, 6])), [139.0, 139.0, 139.0]);
        assert_eq!(widths(&tabs(&[1, 50])), [239.0, 239.0], "cut at 20 cells");
        let mut marked = tabs(&[10, 10]);
        marked[0].icon = Some("file".into());
        let layout = layout_with(equal, 2000.0, &marked);
        let [icon, plain] = [0, 1].map(|index| &layout.slots[index]);
        assert_eq!(icon.body.width, plain.body.width, "an icon widens them all");
        assert!(plain.title_room > icon.title_room);
    }

    #[test]
    fn test_filling_tabs_edges_move_a_pixel_at_a_time_as_the_strip_widens() {
        let fill = TabOptions {
            width: TabWidth::Fill,
            ..options()
        };
        let three = tabs(&[1, 1, 1]);
        let edges = |width: f32| -> Vec<f32> {
            let layout = layout_with(fill, width, &three);
            let mut edges: Vec<f32> = layout.slots.iter().map(|slot| slot.body.x).collect();
            edges.push(layout.new_tab.expect("a new-tab button").x);
            edges
        };
        let mut before = edges(400.0);
        for width in 401..=440 {
            let after = edges(width as f32);
            for (old, new) in before.iter().zip(&after) {
                assert!((new - old).abs() <= 1.0, "{width}: {before:?} to {after:?}");
            }
            assert_eq!(
                after[3],
                width as f32 - 32.0,
                "{width}: the tabs fill the strip"
            );
            before = after;
        }
    }

    #[test]
    fn test_tabs_without_close_buttons_make_no_room_and_their_corner_hits_the_tab() {
        let never = TabOptions {
            close: TabClose::Never,
            ..options()
        };
        let tabs = tabs(&[1]);
        let layout = layout_with(never, 800.0, &tabs);
        let slot = &layout.slots[0];
        assert_eq!(slot.body.width, 80.0, "padding 2 * 10 and 6 cells of title");
        let corner = Point::new(slot.body.x + slot.body.width - 6.0, 16.0);
        assert_eq!(layout.hit(corner, &tabs), Some(TabStripHit::Tab(TabId(0))));
        // A busy tab makes room after its title for the spinner, still no
        // close button to hit.
        let mut busy = tabs.clone();
        busy[0].busy = true;
        let layout = layout_with(never, 800.0, &busy);
        let slot = &layout.slots[0];
        assert_eq!(slot.body.width, 99.0, "and the spinner's 19");
        assert_eq!(slot.mark.width, 19.0);
        assert!(slot.title_origin.x + slot.title_room <= slot.mark.x);
        let corner = Point::new(slot.mark.x + 2.0, 16.0);
        assert_eq!(layout.hit(corner, &busy), Some(TabStripHit::Tab(TabId(0))));
    }

    #[test]
    fn test_icon_tabs_are_squares_with_the_icon_centered_and_no_room_for_a_title() {
        let icon = TabOptions {
            min_width: 150.0,
            width: TabWidth::Icon,
            ..options()
        };
        let mut tabs = tabs(&[1, 30]);
        for tab in &mut tabs {
            tab.icon = Some("folder".into());
        }
        let layout = layout_with(icon, 800.0, &tabs);
        let bodies: Vec<Rect> = layout.slots.iter().map(|slot| slot.body).collect();
        assert_eq!(
            bodies,
            [
                Rect::new(0.0, 0.0, 32.0, 32.0),
                Rect::new(32.0, 0.0, 32.0, 32.0)
            ],
            "squares as tall as the strip, whatever the title or least width"
        );
        let second = &layout.slots[1];
        // The 15 pixel icon (0.75 of 20) centered in the 32 pixel square.
        assert_eq!(second.lead, Some(Rect::new(41.0, 9.0, 15.0, 15.0)));
        assert_eq!(second.title_room, 0.0);
        let corner = Point::new(62.0, 2.0);
        assert_eq!(layout.hit(corner, &tabs), Some(TabStripHit::Tab(TabId(1))));
    }

    #[test]
    fn test_a_strip_without_a_new_tab_button_gives_its_room_to_the_tabs() {
        let fill = TabOptions {
            no_new_tab: true,
            width: TabWidth::Fill,
            ..options()
        };
        let tabs = tabs(&[1, 1]);
        let layout = layout_with(fill, 400.0, &tabs);
        assert_eq!(layout.new_tab, None);
        let last = layout.slots.last().expect("a tab");
        assert_eq!(
            last.body.x + last.body.width,
            400.0,
            "the tabs fill the strip"
        );
        let end = Point::new(398.0, 16.0);
        assert_eq!(layout.hit(end, &tabs), Some(TabStripHit::Tab(TabId(1))));
    }

    #[test]
    fn test_the_gap_under_a_point_is_the_nearer_edge_of_the_tab_under_it() {
        let tabs = tabs(&[1, 1, 1, 1]);
        // Four tabs 99 pixels wide, scrolled to the second: the prev button
        // (32), the second whole from 32, part of the third from 131, the
        // next and new-tab buttons.
        let layout = layout(334.0, &tabs, 1, None);
        let gap = |x: f32| layout.gap_at(Point::new(x, 10.0));
        assert_eq!(gap(40.0), Some((1, 32.0)), "the left half of the whole tab");
        assert_eq!(gap(121.0), Some((2, 131.0)), "its right half");
        assert_eq!(
            layout.gap_at(Point::new(10.0, 40.0)),
            None,
            "below the strip"
        );
    }

    #[test]
    fn test_a_wide_title_gets_two_cells_per_character() {
        let tabs = [Tab::new(TabId(0), "漢字テスト".to_owned())];
        let layout = layout(2000.0, &tabs, 0, None);
        assert_eq!(layout.slots[0].title_room, 100.5);
        assert_eq!(
            layout.slots[0].body.width, 139.0,
            "as wide as 10 narrow cells"
        );
    }

    #[test]
    fn test_a_fractional_cell_width_still_fits_the_whole_title() {
        let metrics = CellMetrics {
            width: 9.1,
            ..METRICS
        };
        let tabs = tabs(&[6, 7, 13]);
        let area = Rect::new(0.0, 0.0, 2000.0, 600.0);
        let widths = cell_widths(&tabs, metrics);
        let layout = TabStripLayout::new(
            area,
            metrics,
            metrics.width,
            1.0,
            options(),
            &tabs,
            &widths,
            0,
            None,
        );
        for (slot, width) in layout.slots.iter().zip(widths) {
            assert!(
                metrics.cols_in(slot.title_room) >= metrics.cols_in(width),
                "{slot:?}"
            );
            let title_end = slot.title_origin.x + slot.title_room;
            assert!(title_end <= slot.close.x, "{slot:?}");
        }
    }

    #[test]
    fn test_overflow_shows_part_of_the_hidden_tabs_and_pins_the_new_tab_button() {
        // Each tab is 139 wide; the first shown is whole after the prev
        // button, and what room is left shows of one hidden after.
        let tabs = tabs(&[10; 5]);
        let shown = |layout: &TabStripLayout| -> Vec<(usize, bool, Rect)> {
            let slots = layout.slots.iter();
            slots
                .map(|slot| (slot.index, slot.peek, slot.body))
                .collect()
        };
        let part = |x: f32, width: f32| Rect::new(x, 0.0, width, 32.0);
        let start = layout(457.0, &tabs, 0, None);
        assert_eq!(start.last_first, 3);
        assert_eq!(start.prev_tab, None);
        assert_eq!(
            shown(&start),
            [
                (0, false, part(0.0, 139.0)),
                (1, false, part(139.0, 139.0)),
                (2, true, part(278.0, 83.0)),
            ]
        );
        assert_eq!(start.next_tab, Some(part(361.0, 32.0)));
        assert_eq!(start.tab_list, Some(part(393.0, 32.0)));
        assert_eq!(start.new_tab, Some(part(425.0, 32.0)));

        let mid = layout(457.0, &tabs, 1, None);
        assert_eq!(mid.prev_tab, Some(part(0.0, 32.0)));
        assert_eq!(
            shown(&mid),
            [(1, false, part(32.0, 139.0)), (2, true, part(171.0, 190.0)),],
            "nothing of the tab hidden before"
        );
        assert_eq!(mid.next_tab, Some(part(361.0, 32.0)));

        let end = layout(457.0, &tabs, 3, None);
        assert_eq!(end.next_tab, None, "no next tabs hidden at the end");
        assert_eq!(
            shown(&end),
            [
                (3, false, part(32.0, 139.0)),
                (4, false, part(171.0, 139.0))
            ]
        );
        assert_eq!(end.tab_list, Some(part(310.0, 32.0)), "after the last tab");
        assert_eq!(end.new_tab, Some(part(342.0, 32.0)));
    }

    #[test]
    fn test_the_first_tab_shown_is_whole_and_part_of_the_next_is_gone_to_not_closed() {
        let tabs = tabs(&[10; 5]);
        let layout = layout(352.0, &tabs, 1, None);
        let first = &layout.slots[0];
        assert!(!first.peek, "scrolled, the tab at the left is shown whole");
        assert_eq!(first.index, 1);
        assert!(first.title_origin.x > first.body.x, "its start shows");
        let after = layout.slots.last().expect("the part after");
        let corner = Point::new(after.body.x + after.body.width - 2.0, 16.0);
        assert!(
            after.close.x > after.body.x + after.body.width,
            "its close is cut off"
        );
        assert_eq!(layout.hit(corner, &tabs), Some(TabStripHit::Tab(TabId(2))));
    }

    #[test]
    fn test_revealing_a_tab_scrolls_only_as_far_as_needed() {
        // At 597, two tabs show whole between part of a tab at each end.
        let tabs = tabs(&[10; 5]);
        let whole = |layout: &TabStripLayout| -> Vec<usize> {
            let slots = layout.slots.iter().filter(|slot| !slot.peek);
            slots.map(|slot| slot.index).collect()
        };
        let right = layout(597.0, &tabs, 0, Some(3));
        assert_eq!(
            whole(&right),
            [2, 3, 4],
            "scrolled to the end, all of it whole"
        );
        let left = layout(597.0, &tabs, 3, Some(1));
        assert_eq!(left.first, 1, "tab 1 becomes the first shown whole");
        assert_eq!(whole(&left), [1, 2]);
        let shown = layout(597.0, &tabs, 1, Some(2));
        assert_eq!(shown.first, 1, "a tab shown whole scrolls nothing");
    }

    #[test]
    fn test_a_wider_strip_scrolls_back_to_fill_itself() {
        let tabs = tabs(&[10; 5]);
        let layout = layout(1000.0, &tabs, 4, None);
        assert_eq!(layout.first, 0, "all five fit, so none is scrolled off");
        assert_eq!(layout.slots.len(), 5);
        assert_eq!(layout.prev_tab, None);
        assert_eq!(layout.next_tab, None);
        assert_eq!(layout.tab_list, None);
    }

    #[test]
    fn test_a_strip_narrower_than_one_tab_still_shows_it_cut_down() {
        let tabs = tabs(&[10, 10]);
        let layout = layout(196.0, &tabs, 0, Some(1));
        assert_eq!(layout.slots.len(), 1);
        let slot = &layout.slots[0];
        assert_eq!(slot.index, 1);
        assert_eq!(slot.body.width, 100.0);
        assert!(slot.close.x + slot.close.width <= slot.body.x + slot.body.width);
        assert!(slot.title_origin.x + slot.title_room <= slot.close.x);
    }

    #[test]
    fn test_compact_font_keeps_peek_at_least_min_peek_width() {
        let compact = CellMetrics {
            width: 6.0,
            height: 24.0,
            ..METRICS
        };
        let tabs = tabs(&[10; 5]);
        let widths = cell_widths(&tabs, compact);
        let layout = TabStripLayout::new(
            Rect::new(0.0, 0.0, 438.0, 400.0),
            compact,
            compact.width,
            1.0,
            options(),
            &tabs,
            &widths,
            1,
            None,
        );
        let after = layout.slots.last().expect("the part after");
        assert!(after.peek);
        assert!(after.body.width >= MIN_PEEK_WIDTH);
    }

    #[test]
    fn test_hits_tell_the_close_button_from_the_tab_and_the_new_tab_button() {
        let tabs = tabs(&[10, 10]);
        let layout = layout(800.0, &tabs, 0, None);
        let hit = |x: f32, y: f32| layout.hit(Point::new(x, y), &tabs);
        // The first tab's close button spans x 115 to 134, y 7 to 26.
        assert_eq!(hit(5.0, 16.0), Some(TabStripHit::Tab(TabId(0))));
        assert_eq!(hit(120.0, 16.0), Some(TabStripHit::Close(TabId(0))));
        assert_eq!(hit(120.0, 2.0), Some(TabStripHit::Tab(TabId(0))));
        assert_eq!(hit(140.0, 16.0), Some(TabStripHit::Tab(TabId(1))));
        assert_eq!(hit(280.0, 16.0), Some(TabStripHit::NewTab));
        assert_eq!(hit(500.0, 16.0), None, "empty strip past the button");
        assert_eq!(hit(5.0, 40.0), None, "below the strip");
    }

    #[test]
    fn test_an_icon_widens_the_tab_and_moves_its_title_right_and_a_spinner_goes_right() {
        let mut tabs = tabs(&[10, 10, 10]);
        tabs[1].icon = Some("file".into());
        tabs[2].icon = Some("file".into());
        tabs[2].busy = true;
        let layout = layout(2000.0, &tabs, 0, None);
        let [plain, icon, busy] = [0, 1, 2].map(|index| &layout.slots[index]);
        assert_eq!(plain.lead, None);
        assert_eq!(icon.body.width, plain.body.width + 20.0, "two cells more");
        assert_eq!(busy.body.width, icon.body.width, "the icon stays");
        assert!(busy.lead.is_some());
        assert_eq!(
            busy.mark, busy.close,
            "the spinner in the close button's place"
        );
        let lead = icon.lead.expect("an icon square");
        // The 15 pixel icon (0.75 of 20) sits after the padding, centered.
        assert_eq!(lead, Rect::new(icon.body.x + 10.0, 9.0, 15.0, 15.0));
        assert_eq!(icon.title_origin.x, icon.body.x + 30.0);
        assert_eq!(icon.title_room, plain.title_room);
    }

    #[test]
    fn test_no_tabs_leaves_only_the_new_tab_button() {
        let layout = layout(800.0, &[], 0, Some(0));
        assert!(layout.slots.is_empty());
        assert_eq!(layout.new_tab.expect("a new-tab button").x, 0.0);
        assert_eq!(layout.last_first, 0);
    }

    #[test]
    fn test_a_strip_without_a_tab_list_button_gives_its_room_to_the_tabs() {
        let tabs = tabs(&[10; 5]);
        let options = TabOptions {
            tab_list: false,
            ..options()
        };
        let without = layout_with(options, 425.0, &tabs);
        let with = layout(457.0, &tabs, 0, None);
        assert_eq!(without.tab_list, None);
        assert_eq!(without.slots, with.slots, "the room of one button less");
        assert_eq!(without.next_tab, with.next_tab);
        assert_eq!(
            without.new_tab, with.tab_list,
            "right after the next-tab button"
        );
    }

    #[test]
    fn test_overflow_adds_prev_and_next_buttons_that_hit_test() {
        let tabs = tabs(&[10; 5]);
        let layout = layout(428.0, &tabs, 1, None);
        let prev = layout.prev_tab.expect("prev button when first tab hidden");
        assert_eq!(prev.x, 0.0, "prev button sits at the leftmost edge");
        let next = layout.next_tab.expect("next button when overflowing");
        let center = |rect: Rect| Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
        assert_eq!(layout.hit(center(prev), &tabs), Some(TabStripHit::PrevTab));
        assert_eq!(layout.hit(center(next), &tabs), Some(TabStripHit::NextTab));
        let list = layout.tab_list.expect("a tab list button");
        assert_eq!(layout.hit(center(list), &tabs), Some(TabStripHit::TabList));
        assert_eq!(
            layout.hit(center(layout.new_tab.expect("a new-tab button")), &tabs),
            Some(TabStripHit::NewTab)
        );
    }

    #[test]
    fn test_min_width_keeps_short_tabs_at_least_that_wide() {
        let options = TabOptions {
            min_width: 150.0,
            ..options()
        };
        let tabs = tabs(&[1, 20]);
        let layout = layout_with(options, 800.0, &tabs);
        assert_eq!(layout.slots[0].body.width, 150.0);
        assert_eq!(layout.slots[1].body.width, 239.0);
    }

    #[test]
    fn test_shrink_min_width_compresses_equal_tabs_to_fit_before_scrolling() {
        let equal_shrink = TabOptions {
            min_width: 240.0,
            shrink_min_width: Some(80.0),
            width: TabWidth::Equal,
            ..options()
        };
        // 632 less the 32 wide new-tab button leaves 600 for 5 tabs -> 120 each,
        // even though each 20-cell title naturally wants 239.
        let tabs = tabs(&[20; 5]);
        let layout = layout_with(equal_shrink, 632.0, &tabs);
        assert_eq!(layout.prev_tab, None);
        assert_eq!(layout.next_tab, None);
        let widths: Vec<f32> = layout.slots.iter().map(|slot| slot.body.width).collect();
        assert_eq!(widths, [120.0; 5]);
    }

    #[test]
    fn test_shrink_min_width_stops_at_floor_and_scrolls_when_still_overflowing() {
        let equal_shrink = TabOptions {
            min_width: 240.0,
            shrink_min_width: Some(80.0),
            width: TabWidth::Equal,
            ..options()
        };
        // 632 less 32 new-tab leaves 600; 10 tabs at 80 px need 800, so they
        // hold at the 80 px floor and scroll.
        let tabs = tabs(&[20; 10]);
        let layout = layout_with(equal_shrink, 632.0, &tabs);
        assert!(layout.next_tab.is_some());
        let whole: Vec<f32> = layout
            .slots
            .iter()
            .filter(|slot| !slot.peek)
            .map(|slot| slot.body.width)
            .collect();
        assert!(!whole.is_empty());
        assert!(whole.iter().all(|&width| width == 80.0), "{whole:?}");
    }

    #[test]
    fn test_shrink_min_width_leaves_tabs_alone_when_they_already_fit() {
        let equal_shrink = TabOptions {
            min_width: 240.0,
            shrink_min_width: Some(80.0),
            width: TabWidth::Equal,
            ..options()
        };
        let tabs = tabs(&[10, 10]);
        let layout = layout_with(equal_shrink, 1000.0, &tabs);
        let widths: Vec<f32> = layout.slots.iter().map(|slot| slot.body.width).collect();
        assert_eq!(widths, [240.0, 240.0]);
    }

    #[test]
    fn test_a_height_ratio_makes_the_strip_and_its_tabs_taller() {
        assert_eq!(strip_height(METRICS, None), 40.0, "2 cells by default");
        assert_eq!(strip_height(METRICS, Some(2.5)), 50.0);
        let tall = TabOptions {
            height_ratio: Some(2.5),
            ..TabOptions::default()
        };
        let layout = layout_with(tall, 800.0, &tabs(&[3]));
        assert_eq!(
            layout.slots[0].body.height, 50.0,
            "the tab fills the taller strip"
        );
        let short = layout_with(options(), 800.0, &tabs(&[3]));
        assert_eq!(
            layout.slots[0].body.width, short.slots[0].body.width,
            "but stays as wide"
        );
        assert_eq!(layout.new_tab.map(|rect| rect.width), Some(32.0));
    }
}
