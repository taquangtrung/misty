//! [`TabStrip`]: a row of tabs with titles, the active one marked, a close
//! button on the active and the hovered tab, and a new-tab button after the
//! last tab.
//!
//! The strip keeps the list of tabs (an id and a title each) and which one
//! is active; what a tab shows is the app's, looked up by its [`TabId`].
//! The app offers the strip each window event with
//! [`TabStrip::handle`](crate::Widget::handle) and acts on the [`TabStripResponse`]: a click
//! activates a tab at once, while closing and opening tabs are only asked
//! for, so the app can confirm, keep at least one tab, or fill a new one.
//!
//! A tab dragged along the strip moves to where it is dropped: a marker
//! shows the gap it would land in, and the strip answers
//! [`TabStripResponse::Moved`]; [`TabStrip::move_tab`] and
//! [`TabStrip::move_active`] move one from the keyboard.
//!
//! A tab dragged off the strip is the app's to place, as editor groups
//! do: while it moves the strip answers [`TabStripResponse::Dragging`],
//! and dropped elsewhere [`TabStripResponse::DroppedOutside`], each with a
//! [`TabDrag`] saying which tab and where the pointer is. Over another
//! strip, show where it would land with [`TabStrip::show_drop_marker`] and
//! move it there with [`TabStrip::drop_index`] and [`TabStrip::insert`];
//! over a pane, [`DropZone::at`](crate::widgets::DropZone::at) says which side it
//! would split (or the center, to join that pane's tabs) and
//! [`draw_drop_target`](crate::widgets::draw_drop_target) over its
//! [`DropZone::rect`](crate::widgets::DropZone::rect) shows it.
//!
//! A tab may show an icon ([`AnyIcon`]) before its title
//! ([`TabStrip::set_icon`]), a spinner in place of its close button while
//! its work is under way ([`TabStrip::set_busy`]; call
//! [`TabStrip::about_to_wait`] so it turns; in a strip of icons alone it
//! takes the icon's place), and a dot there while it holds unsaved changes ([`TabStrip::set_modified`]), or one in the accent
//! color while it waits on the user ([`TabStrip::set_attention`]), or a
//! symbol or a spinner of its own color, with a count in its corner, for a
//! state of the app's own ([`TabStrip::set_badge`]); the pointer over the
//! tab brings the close button back. A line through its title says what it
//! shows is gone ([`TabStrip::set_struck`]).
//!
//! A strip in a pane that does not have the focus, as one of several
//! editor groups, says so with [`TabStrip::set_focused`]: its active tab
//! loses the accent line, so the focused pane's tab is the one marked.
//! A window that has lost the focus says so with
//! [`TabStrip::set_window_active`]: the accent line dims, as an inactive
//! window's title bar does. An app drawing a border along the strip's top
//! can have the accent line take it over across the active tab, with
//! [`TabStrip::set_accent_overhang`], and leave out of the border the
//! stretch [`TabStrip::accent_rect`] reports. A strip of
//! [`TabStyle::Underlined`] tabs marks the active one along its bottom
//! instead, for a switcher over content it does not join.
//!
//! A strip without close buttons ([`TabClose::Never`]) still makes room
//! after a tab's title for its spinner, its badge, or its accent dot.
//!
//! Tabs never shrink below a legible width. When they do not all fit, the
//! strip scrolls by whole tabs (the wheel scrolls it, and activating a tab
//! brings it into view); a tab that would be cut by the edge is not drawn.
//! With [`TabStrip::with_tab_list_button`], a tab list button then shows
//! after the tabs, opening a [`Menu`] of all of them with the active one
//! marked, so any tab is two clicks away; an app's key opens it with
//! [`TabStrip::open_tab_list`]. While it is open it takes every input, keys
//! and presses outside the strip too, as an open menu does
//! ([`TabStrip::is_tab_list_open`]):
//! [`FocusTree::trap_popup`](crate::FocusTree::trap_popup) with
//! [`TabStrip::tab_list_rect`] sees to it.

mod layout;

use std::borrow::Cow;
use std::time::Instant;

use accesskit::{Action, HasPopup, Node, Role as AccessRole};

use super::super::app::access::AccessAction;
use super::super::app::context::EventCx;
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::widget::{Response, Widget};
use super::super::base::box_style::{Border, BoxStyle};
use super::super::base::color::{Rgb, Rgba};
use super::super::base::geometry::{Point, Rect};
use super::super::base::look::{Interaction, Role};
use super::super::base::spinner;
use super::super::base::strings::Strings;
use super::super::base::styled::{StyledText, TextColor};
use super::super::base::theme::{Theme, ThemeToken};
use super::super::input::event::{Input, PointerButton, WheelDelta};
use super::super::render::any_icon::AnyIcon;
use super::super::render::icon::{Icon, logical};
use super::super::widgets::drag::{Drag, DragResponse, Dropped};
use super::super::widgets::label::{draw_styled_label, label_space, styled_label_width};
use super::super::widgets::menu::{Menu, MenuEntry, MenuItem, MenuResponse};
use super::super::widgets::popup::PopupSide;

use super::super::render::font::{CellMetrics, Font};
use layout::{TabOptions, TabSlot, TabStripLayout, strip_height};

// ========================================================================
// Constants
// ========================================================================

/// How many cells of a tab shown in part fade into the strip at its cut
/// edge, and in how many bands.
const FADE_CELLS: f32 = 1.5;
const FADE_STEPS: usize = 8;

/// The thickness of the strip's bottom border, in
/// logical pixels.
const STROKE: f32 = 1.0;

/// The thickness of the accent line along the active tab's top, in logical
/// pixels.
const ACCENT_THICKNESS: f32 = 2.0;

/// How much of the background the accent line mixes in while the window
/// has lost the focus ([`TabStrip::set_window_active`]) or the strip's
/// pane is unfocused ([`TabStrip::set_focused`]).
const INACTIVE_ACCENT_SHARE: f32 = 0.5;

/// The width of the marker showing where a dragged tab would land, in
/// logical pixels.
const GAP_MARKER: f32 = 2.0;

/// How much of the background a filled tab ([`TabStyle::Filled`]) mixes
/// into the strip's color. Under the pointer the theme's hover light goes
/// over it, as over anything that can be pressed.
const PILL_SHARE: f32 = 0.5;

/// How much of the text color the line between two filled tabs mixes into
/// the strip's color.
const SEPARATOR_SHARE: f32 = 0.18;

/// How much of the background the active tab's side edges
/// ([`TabStrip::with_active_tab_edges`]) mix into the border color: a
/// little softer than the border, so the tab reads as joined to the pane
/// below rather than boxed.
const ACTIVE_EDGE_SHARE: f32 = 0.2;

/// The side of the dot marking a modified or waiting tab, as a share of
/// the close button's.
const MODIFIED_DOT_SHARE: f32 = 0.4;

/// The height of a badge's count as a share of the badge's square, and the
/// most it counts before saying `9+`.
const BADGE_COUNT_SHARE: f32 = 0.55;
const BADGE_COUNT_MAX: u32 = 9;

/// The share of its square a badge's symbol keeps when a count sits in
/// its corner, at the top left, out of the count's way.
const BADGE_ICON_SHARE: f32 = 0.75;

/// The share of its square a small badge's symbol keeps, centered in it
/// ([`TabBadge::small`]).
const BADGE_SMALL_SHARE: f32 = 0.6;

/// The cells a badge's square holds: a spinner and a little more.
const SQUARE_CELLS: f32 = 2.0;

/// The size of the counts after a spinner, as a share of the line's font:
/// small, so the spinner leads.
const ROW_COUNT_SHARE: f32 = 0.5;

/// Where a spinner's lowest dots end, as a share of its line's height down
/// from the line's top: the counts after it stand there, level with it. Its
/// frames spread a braille cell's four rows of dots over the line, and
/// light only the top three.
const SPINNER_BOTTOM_SHARE: f32 = 2.0 / 3.0;

/// How far below a spinner's lowest dots its counts' bottom sits, as a
/// share of the line's height: a little, so they read as set beside it.
const COUNT_DROP_SHARE: f32 = 0.1;

/// The child index of the new-tab button's accessibility node; each tab's
/// is its id's number, which never reaches it.
const NEW_TAB_NODE: u64 = u64::MAX;

/// The child index of the previous-tab button's accessibility node.
const PREV_TAB_NODE: u64 = u64::MAX - 1;

/// The child index of the next-tab button's accessibility node.
const NEXT_TAB_NODE: u64 = u64::MAX - 2;

/// The child index of the tab list button's accessibility node.
const TAB_LIST_NODE: u64 = u64::MAX - 3;

/// The child index, under the tab list button's node, of its menu's node.
const MENU_NODE: u64 = 0;

/// The child number of a tab's close button under the tab's own node.
const CLOSE_NODE: u64 = 0;

// ========================================================================
// Data Structures
// ========================================================================

/// A row of tabs the app owns. It keeps the tabs, the active one, the hover
/// and press state between events, and the layout of the last frame it
/// drew, which its hit testing uses.
#[derive(Clone, Debug, Default)]
pub struct TabStrip {
    /// How far the active tab's accent line reaches above the strip, in
    /// pixels, over a border the app draws there.
    accent_overhang: f32,
    /// The index of the active tab, or `None` when there are no tabs.
    active: Option<usize>,
    /// The tabs whose titles the last frame cut short, for a tooltip to say
    /// them whole.
    cut_titles: Vec<TabId>,
    /// Whether the active tab has an edge down each side, from under its
    /// accent to the strip's bottom border.
    active_edges: bool,
    /// The radius of the active tab's top corners, in logical pixels; 0
    /// for square.
    active_radius: f32,
    /// Whether the tabs go without the line down each side that borders
    /// every tab; kept negated so the derived default borders them.
    borderless: bool,
    /// A tab being dragged to a new place.
    drag: Drag<TabId>,
    /// Where another strip's tab is dragged over this one, to mark the gap
    /// it would land in.
    drop_marker: Option<Point>,
    /// The index of the first tab shown.
    first: usize,
    /// What the pointer is over.
    hovered: Option<TabStripHit>,
    /// Where the parts were in the last frame drawn, or `None` before it.
    layout: Option<TabStripLayout>,
    /// What the new-tab button is called on this strip, in place of the
    /// theme's words, where its button does something else: opens a list
    /// to add from, say.
    new_tab_label: Option<Cow<'static, str>>,
    /// The id the next tab gets.
    next_id: u64,
    /// Where the close buttons show and how wide the tabs are.
    options: TabOptions,
    /// Where the pointer is, or `None` when it is outside the window.
    pointer: Option<Point>,
    /// The button press not yet released, and what it was on.
    pressed: Option<Press>,
    /// Whether the next frame scrolls the active tab into view.
    reveal_active: bool,
    /// Wheel movement in pixels not yet turned into a whole tab of scroll.
    scroll_rest: f32,
    /// When the busy tabs' spinners started turning, or `None` while no
    /// tab is busy.
    spinner_epoch: Option<Instant>,
    /// The words of the theme last drawn in, for the new-tab button's name.
    strings: Strings,
    /// The menu of all tabs while it is open, or `None`.
    tab_list: Option<Menu<TabId>>,
    /// Where that menu was in the last frame drawn, or `None` while closed.
    tab_list_rect: Option<Rect>,
    /// The tabs, left to right.
    tabs: Vec<Tab>,
    /// Whether the strip's pane does not have the focus, which takes the
    /// accent off its active tab.
    unfocused: bool,
    /// Whether the window has lost the focus, which dims the accent.
    window_inactive: bool,
}

/// Which tabs of a [`TabStrip`] show their close button. A middle click
/// closes a tab either way.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum TabClose {
    /// The active tab, and the tab under the pointer, as editors and most
    /// browsers show them. The default.
    #[default]
    ActiveOrHovered,
    /// Only the tab under the pointer; the room for the button is kept on
    /// every tab, so tabs do not change width as the pointer moves.
    Hovered,
    /// None: the tabs make no room for one, and a tab with unsaved changes
    /// shows no dot.
    Never,
}

/// How a [`TabStrip`] draws the tabs that are not active.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum TabStyle {
    /// On the strip itself, filled only under the pointer. The default.
    #[default]
    Flat,
    /// As soft pills a shade between the strip and the active tab, lighter
    /// under the pointer, with a faint line between two of them side by
    /// side, so each tab reads as a tab.
    Filled,
    /// On the strip itself as [`TabStyle::Flat`] draws them, the active tab
    /// too: it is marked by its accent line along its bottom, over the
    /// strip's border, which runs on under it. A short line follows every
    /// tab. For a switcher whose tabs do not join what is under them, such
    /// as a popup's header.
    Underlined,
}

/// How wide the tabs of a [`TabStrip`] are.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum TabWidth {
    /// Each as wide as its title, within a short and a long bound. The
    /// default.
    #[default]
    Fit,
    /// The strip's width shared among them, each at least as wide as its
    /// title and at most the longest a title gets; a lone tab is wide.
    Fill,
    /// All as wide as the widest of them fits its title, within the same
    /// bounds as [`TabWidth::Fit`], so no tab stands out by its width.
    Equal,
    /// Each a square as tall as the strip showing only its icon, its title
    /// left to a tooltip ([`TabStrip::title_cut`] holds for it) and to
    /// screen readers: for a strip whose tabs all have icons.
    Icon,
}

/// One tab: its id, the title it shows, and its marks.
#[derive(Clone, Debug, PartialEq)]
struct Tab {
    /// Whether it waits on the user, which shows an accent dot.
    attention: bool,
    /// The app's state it shows as a symbol, or `None`.
    badge: Option<TabBadge>,
    /// Whether its work is under way, which shows a spinner.
    busy: bool,
    /// Whether it can be closed from the strip: its close button and a
    /// middle click.
    closable: bool,
    /// The icon before its title, or `None`.
    icon: Option<AnyIcon>,
    /// What the app knows the tab by.
    id: TabId,
    /// The color of a line of its own where the accent line goes, drawn
    /// whether it is active or not, or `None` for the accent line alone.
    line: Option<ThemeToken>,
    /// Whether it holds unsaved changes, which shows a dot.
    modified: bool,
    /// Why its title is struck through, for screen readers, or `None` for
    /// a title that is not.
    struck: Option<String>,
    /// The text shown on the tab.
    title: String,
}

/// A state of the app's own a tab shows in its close button's place: a
/// symbol, with a count small in its corner when it counts two or more; or
/// a spinner in a color of its own, with what it counts on its line after
/// it. Its name is what screen readers say of it.
#[derive(Clone, Debug, PartialEq)]
pub struct TabBadge {
    /// Whether its spinner turns at the calm pace, for work left running
    /// in the background ([`TabBadge::calm`]).
    calm: bool,
    /// How many it stands for, shown from two up.
    count: u32,
    /// What a spinner counts of each kind, after it on its line, each in
    /// its color ([`TabBadge::with_counts`]); none for a single count.
    counts: Vec<(u32, ThemeToken)>,
    /// What it draws.
    mark: BadgeMark,
    /// What it means, in words.
    name: String,
    /// Whether its symbol is drawn smaller, centered in its square
    /// ([`TabBadge::small`]).
    small: bool,
}

/// What a [`TabBadge`] draws.
#[derive(Clone, Debug, PartialEq)]
enum BadgeMark {
    /// A symbol.
    Icon(AnyIcon),
    /// A spinner in a theme color, for work under way apart from the
    /// tab's own, which spins in the busy color.
    Spinner(ThemeToken),
}

/// Names one tab of a [`TabStrip`] for as long as it is open. Ids are never
/// reused within a strip.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct TabId(u64);

/// A press that acts when released over the same part.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Press {
    /// The left button on a tab's close button.
    Close(TabId),
    /// The middle button on a tab, which closes it.
    Middle(TabId),
    /// The left button on the new-tab button.
    NewTab,
    /// The left button on the next-tab button.
    NextTab,
    /// The left button on the previous-tab button.
    PrevTab,
    /// The left button on the tab list button.
    TabList,
}

/// A tab dragged off its strip: which, and where the pointer is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabDrag {
    /// Where the pointer is, in physical pixels.
    pub position: Point,
    /// The tab dragged.
    pub tab: TabId,
}

/// What a point in the window means to a tab strip.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[non_exhaustive]
pub enum TabStripHit {
    /// A tab's close button.
    Close(TabId),
    /// The new-tab button.
    NewTab,
    /// The next-tab button, shown when tabs overflow.
    NextTab,
    /// The previous-tab button, shown when tabs overflow.
    PrevTab,
    /// A tab, outside its close button.
    Tab(TabId),
    /// The tab list button, shown when tabs overflow.
    TabList,
}

/// What became of an input offered to a [`TabStrip`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum TabStripResponse {
    /// This tab was clicked, or chosen in the tab list, and is now active:
    /// show its content.
    Activated(TabId),
    /// The user asked to close this tab, with its close button or a middle
    /// click. It is still open: call [`TabStrip::remove`] to close it.
    Close(TabId),
    /// This tab was right-clicked: offer what can be done with it (close
    /// it, the others, those to its left or right), as a menu where the
    /// pointer is. It is not made active.
    ContextMenu(TabId),
    /// A tab is being dragged and the pointer moved: show where it would
    /// land if it is off the strip.
    Dragging(TabDrag),
    /// A tab was dropped off the strip: move it to the strip or pane under
    /// the pointer, or leave it where it is.
    DroppedOutside(TabDrag),
    /// The strip used the event; the app should not act on it again.
    Handled,
    /// The event is not the strip's; the app handles it as usual.
    Ignored,
    /// This tab was dragged to a new place among the tabs.
    Moved(TabId),
    /// The new-tab button was clicked: add a tab with [`TabStrip::push`].
    NewTab,
}

/// Which end of a tab shown in part fades out: the one toward the tabs out
/// of sight.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FadeSide {
    /// The start, of a tab scrolled off the strip's left.
    Left,
    /// The end, of a tab running off the strip's right.
    Right,
}

// ========================================================================
// TabStrip Implementations
// ========================================================================

impl TabStrip {
    // --------------------------------------------------------------------
    // Tabs
    // --------------------------------------------------------------------

    /// A strip with no tabs.
    pub fn new() -> Self {
        Self::default()
    }

    /// How tall a strip is for cells of `metrics`, for laying out what sits
    /// below it before it is drawn. The scale factor is unused here; every
    /// bar takes it, so an app asks each bar's height the same way.
    pub fn height(metrics: CellMetrics, _scale_factor: f64) -> f32 {
        strip_height(metrics, None)
    }

    /// How tall this strip is for cells of `metrics`, taking its
    /// [`TabStrip::set_height_ratio`] into account.
    pub fn bar_height(&self, metrics: CellMetrics) -> f32 {
        strip_height(metrics, self.options.height_ratio)
    }

    /// Whether the last frame cut tab `id`'s title short, or showed only
    /// part of the tab, for the app to say the title whole in its tooltip.
    pub fn title_cut(&self, id: TabId) -> bool {
        self.cut_titles.contains(&id)
    }

    /// Where tab `id` was last drawn, for a tooltip to hang under it;
    /// `None` when it is scrolled out of sight, closed, or before the first
    /// frame.
    pub fn tab_rect(&self, id: TabId) -> Option<Rect> {
        let index = self.index_of(id)?;
        let layout = self.layout.as_ref()?;
        layout
            .slots
            .iter()
            .find(|slot| slot.index == index)
            .map(|slot| slot.body)
    }

    /// Where the active tab's accent line was last drawn, for an app to
    /// leave it out of a border it draws along the strip's top; `None`
    /// when the strip's pane does not have the focus, it has no tabs, or
    /// before the first frame.
    pub fn accent_rect(&self) -> Option<Rect> {
        let layout = self.layout.as_ref()?;
        let slot = layout
            .slots
            .iter()
            .find(|slot| self.active == Some(slot.index))?;
        self.accent_line(slot, layout.scale_factor)
    }

    /// This strip showing its tabs' close buttons as `close` says.
    pub fn with_close_buttons(self, close: TabClose) -> Self {
        let options = TabOptions {
            close,
            ..self.options
        };
        Self { options, ..self }
    }

    /// This strip drawing the tabs that are not active as `style` says.
    pub fn with_tab_style(self, style: TabStyle) -> Self {
        let options = TabOptions {
            style,
            ..self.options
        };
        Self { options, ..self }
    }

    /// This strip drawing an edge down each side of the active tab, in the
    /// border color a little toward the background, from under its accent
    /// line to the strip's bottom border, which breaks under the tab: the
    /// active tab reads as a folder's tab, joined to the pane below and
    /// apart from the tabs beside it. Off by default.
    pub fn with_active_tab_edges(self, active_edges: bool) -> Self {
        Self {
            active_edges,
            ..self
        }
    }

    /// This strip rounding the active tab's top corners by `radius` logical
    /// pixels, its accent line following the curve, as a folder's tab; its
    /// bottom stays square, joined to the pane below. A rounded tab draws
    /// its own edges when the tabs are bordered or edged, so the lines
    /// follow its corners. 0, the default, keeps it square.
    pub fn with_active_tab_radius(self, radius: f32) -> Self {
        Self {
            active_radius: radius.max(0.0),
            ..self
        }
    }

    /// This strip drawing a border down each side of every tab, in the
    /// color [`Self::with_active_tab_edges`] edges the active tab in, from
    /// the strip's top to its bottom border, in place of the faint lines
    /// between filled tabs: each tab reads as a cell of its own. The ends
    /// of the strip are left to what borders it (a pane's divider, the
    /// window's edge), and the sides of an edged active tab to its own
    /// edges, so no line is doubled. On by default.
    pub fn with_tab_borders(self, tab_borders: bool) -> Self {
        Self {
            borderless: !tab_borders,
            ..self
        }
    }

    /// This strip with its tabs as wide as `width` says.
    pub fn with_tab_width(self, width: TabWidth) -> Self {
        let options = TabOptions {
            width,
            ..self.options
        };
        Self { options, ..self }
    }

    /// This strip calling its new-tab button `label` rather than the
    /// theme's words for it, through every change of theme.
    pub fn with_new_tab_label(self, label: impl Into<Cow<'static, str>>) -> Self {
        Self {
            new_tab_label: Some(label.into()),
            ..self
        }
    }

    /// This strip with a new-tab button after its tabs, or without one
    /// where its tabs are all it ever holds. On by default.
    pub fn with_new_tab_button(self, shown: bool) -> Self {
        let options = TabOptions {
            no_new_tab: !shown,
            ..self.options
        };
        Self { options, ..self }
    }

    /// This strip with a button after its tabs, when they do not all fit,
    /// that opens a menu of all of them, or without one. Off by default,
    /// since the app must hand the open menu every input, those outside the
    /// strip and the keys too: with
    /// [`FocusTree::trap_popup`](crate::FocusTree::trap_popup), or by
    /// offering the strip every input first while
    /// [`TabStrip::is_tab_list_open`]. The [`view`](crate::view) strip does
    /// so itself, and always has the button.
    pub fn with_tab_list_button(self, shown: bool) -> Self {
        let options = TabOptions {
            tab_list: shown,
            ..self.options
        };
        Self { options, ..self }
    }

    /// This strip never shrinking any tab below `min_width` logical pixels.
    pub fn with_min_tab_width(self, min_width: f32) -> Self {
        let options = TabOptions {
            min_width: min_width.max(0.0),
            ..self.options
        };
        Self { options, ..self }
    }

    /// Changes the minimum width of any tab on this strip, in logical pixels.
    pub fn set_min_tab_width(&mut self, min_width: f32) {
        self.options.min_width = min_width.max(0.0);
    }

    /// Compress overflowing tabs down to `min_width` logical pixels before
    /// scrolling the strip.
    pub fn with_shrink_min_width(self, min_width: f32) -> Self {
        let options = TabOptions {
            shrink_min_width: Some(min_width.max(0.0)),
            ..self.options
        };
        Self { options, ..self }
    }

    /// Makes the strip `ratio` times the cell height tall, or the default
    /// height for `None`: a taller strip gives its tabs more room above
    /// and below their titles.
    pub fn set_height_ratio(&mut self, ratio: Option<f32>) {
        self.options.height_ratio = ratio.map(|ratio| ratio.max(1.0));
    }

    /// Adds a tab titled `title` at `index` (held to the end) and makes it
    /// active: a tab dragged in from another strip.
    pub fn insert(&mut self, index: usize, title: impl Into<String>) -> TabId {
        let id = TabId(self.next_id);
        self.next_id += 1;
        let index = index.min(self.tabs.len());
        self.tabs.insert(index, Tab::new(id, title.into()));
        self.set_active(index);
        id
    }

    /// The title of tab `id`, if it is open.
    pub fn title(&self, id: TabId) -> Option<&str> {
        self.index_of(id)
            .map(|index| self.tabs[index].title.as_str())
    }

    /// Moves the active tab `delta` places right (left when negative), held
    /// to the ends; whether it moved.
    pub fn move_active(&mut self, delta: isize) -> bool {
        let Some(active) = self.active else {
            return false;
        };
        let to = active
            .saturating_add_signed(delta)
            .min(self.tabs.len().saturating_sub(1));
        let id = self.tabs[active].id;
        to != active && self.move_tab(id, to)
    }

    /// The place a tab dropped at `point` would take, as the strip was last
    /// drawn: `None` when `point` is not over the strip.
    pub fn drop_index(&self, point: Point) -> Option<usize> {
        let layout = self.layout.as_ref()?;
        match layout.gap_at(point) {
            Some((gap, _)) => Some(gap),
            None => layout.bar.contains(point).then_some(self.tabs.len()),
        }
    }

    /// Marks, on the next frames, the gap a tab dragged in from another
    /// strip would land in at `point`; `None` to stop.
    pub fn show_drop_marker(&mut self, point: Option<Point>) {
        self.drop_marker = point;
    }

    /// Adds a tab titled `title` after the last one and makes it active, so
    /// the next keystroke lands in it.
    pub fn push(&mut self, title: impl Into<String>) -> TabId {
        let id = TabId(self.next_id);
        self.next_id += 1;
        self.tabs.push(Tab::new(id, title.into()));
        self.set_active(self.tabs.len() - 1);
        id
    }

    /// Closes the tab `id`; `false` when no tab has that id. The active tab
    /// stays active; when it is the one closed, the tab that took its place
    /// becomes active, or the new last tab when it was last. Closing the
    /// only tab leaves the strip empty: an app that always shows a tab
    /// pushes a new one.
    pub fn remove(&mut self, id: TabId) -> bool {
        let Some(index) = self.index_of(id) else {
            return false;
        };
        self.tabs.remove(index);
        self.active = match self.active {
            _ if self.tabs.is_empty() => None,
            Some(active) if active > index => Some(active - 1),
            Some(active) if active == index => Some(active.min(self.tabs.len() - 1)),
            other => other,
        };
        self.reveal_active = true;
        // The open list would still offer it.
        self.close_tab_list();
        true
    }

    /// Changes the title of the tab `id`; `false` when no tab has that id.
    pub fn set_title(&mut self, id: TabId, title: impl Into<String>) -> bool {
        let Some(index) = self.index_of(id) else {
            return false;
        };
        self.tabs[index].title = title.into();
        true
    }

    /// Shows `icon` before the title of tab `id`, or none; `false` when no tab has that id.
    pub fn set_icon(&mut self, id: TabId, icon: Option<AnyIcon>) -> bool {
        self.update_tab(id, |tab| tab.icon = icon)
    }

    /// Says whether tab `id` can be closed from the strip (a pinned tab,
    /// say, cannot): one that cannot shows no close button, its corner
    /// hits the tab, and a middle click leaves it open. Tabs start
    /// closable; `false` when no tab has that id.
    pub fn set_closable(&mut self, id: TabId, closable: bool) -> bool {
        self.update_tab(id, |tab| tab.closable = closable)
    }

    /// Marks tab `id` as holding unsaved changes or not; `false` when no
    /// tab has that id.
    pub fn set_modified(&mut self, id: TabId, modified: bool) -> bool {
        self.update_tab(id, |tab| tab.modified = modified)
    }

    /// Marks tab `id` as waiting on the user or not, as a program asking
    /// for input: a dot in the accent color stands in for its close button,
    /// over a modified dot. `false` when no tab has that id.
    pub fn set_attention(&mut self, id: TabId, attention: bool) -> bool {
        self.update_tab(id, |tab| tab.attention = attention)
    }

    /// Gives tab `id` `badge`, or takes it away with `None`. A spinner and
    /// the accent dot show over it, and it over the dot of unsaved
    /// changes. Returns whether the tab exists.
    pub fn set_badge(&mut self, id: TabId, badge: Option<TabBadge>) -> bool {
        let found = self.update_tab(id, |tab| tab.badge = badge);
        self.sync_spinner_epoch();
        found
    }

    /// Gives tab `id` a line of its own in `color` where the accent line
    /// goes, whether it is active or not, or takes it away with `None`: a
    /// state the app marks every tab in it by, such as a file opened as
    /// root. It dims as the accent line does. Returns whether the tab
    /// exists.
    pub fn set_line(&mut self, id: TabId, color: Option<ThemeToken>) -> bool {
        self.update_tab(id, |tab| tab.line = color)
    }

    /// Strikes the title of tab `id` through, `why` telling screen readers
    /// what the line means (`Not on disk`), or takes the line away with
    /// `None`: for a tab whose file or page is gone. Returns whether the tab
    /// exists.
    pub fn set_struck(&mut self, id: TabId, why: Option<String>) -> bool {
        self.update_tab(id, |tab| tab.struck = why)
    }

    /// Says whether the strip's window has the focus: while it does not,
    /// the active tab's accent line is dimmed. Ask for a redraw after.
    pub fn set_window_active(&mut self, active: bool) {
        self.window_inactive = !active;
    }

    /// Has the active tab's accent line reach `overhang` pixels above the
    /// strip, over a border the app draws along its top, so the accent
    /// takes the border over across the tab; the line keeps its
    /// thickness. None by default. Ask for a redraw after.
    pub fn set_accent_overhang(&mut self, overhang: f32) {
        self.accent_overhang = overhang.max(0.0);
    }

    /// Marks tab `id` as busy, with a spinner in place of its close button
    /// (its icon's, in a strip of icons alone), or not;
    /// `false` when no tab has that id. Ask for a redraw after.
    pub fn set_busy(&mut self, id: TabId, busy: bool) -> bool {
        let found = self.update_tab(id, |tab| tab.busy = busy);
        self.sync_spinner_epoch();
        found
    }

    /// Start the spinners' clock while a tab is busy or its badge spins,
    /// and stop it once none is.
    fn sync_spinner_epoch(&mut self) {
        let turning = self
            .tabs
            .iter()
            .any(|tab| tab.busy || tab.badge.as_ref().is_some_and(TabBadge::spins));
        match turning {
            true => {
                self.spinner_epoch.get_or_insert_with(Instant::now);
            }
            false => self.spinner_epoch = None,
        }
    }

    /// Makes the tab `id` active and scrolls it into view; `false` when no
    /// tab has that id.
    pub fn activate(&mut self, id: TabId) -> bool {
        let Some(index) = self.index_of(id) else {
            return false;
        };
        self.set_active(index);
        true
    }

    /// Activates the tab `delta` places right of the active one (left when
    /// negative), wrapping around both ends, and returns it; `None` when
    /// there are no tabs.
    pub fn cycle(&mut self, delta: isize) -> Option<TabId> {
        let count = self.tabs.len();
        let active = self.active?;
        // `rem_euclid` keeps the step in range however large `delta` is.
        let step = delta.rem_euclid(count as isize) as usize;
        self.set_active((active + step) % count);
        self.active()
    }

    /// The active tab, or `None` when there are no tabs.
    pub fn active(&self) -> Option<TabId> {
        self.active.map(|index| self.tabs[index].id)
    }

    /// The tabs, left to right.
    pub fn ids(&self) -> impl Iterator<Item = TabId> + '_ {
        self.tabs.iter().map(|tab| tab.id)
    }

    /// How many tabs are open.
    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    /// Whether no tab is open.
    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    /// Moves tab `id` to `index` among the tabs (the last place when past
    /// the end), the others keeping their order and the same tab staying
    /// active. Whether the tab moved.
    pub fn move_tab(&mut self, id: TabId, index: usize) -> bool {
        let Some(from) = self.index_of(id) else {
            return false;
        };
        let to = index.min(self.tabs.len() - 1);
        if from == to {
            return false;
        }
        let active = self.active();
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.active = active.and_then(|active| self.index_of(active));
        self.reveal_active = true;
        true
    }

    /// What `point` hits in the strip as last drawn, or `None` outside it
    /// or before the first frame.
    pub fn hit_test(&self, point: Point) -> Option<TabStripHit> {
        self.layout.as_ref()?.hit(point, &self.tabs)
    }

    /// Where the part of the strip at `point` was last drawn, the one
    /// [`Self::hit_test`] names there: a tab, its close button, or a
    /// button, for a tooltip to hang under; `None` off every part.
    pub fn part_rect(&self, point: Point) -> Option<Rect> {
        let layout = self.layout.as_ref()?;
        Some(match layout.hit(point, &self.tabs)? {
            TabStripHit::Close(_) => {
                let slot = layout.slots.iter().find(|slot| slot.body.contains(point))?;
                slot.close
            }
            TabStripHit::NewTab => layout.new_tab?,
            TabStripHit::NextTab => layout.next_tab?,
            TabStripHit::PrevTab => layout.prev_tab?,
            TabStripHit::TabList => layout.tab_list?,
            TabStripHit::Tab(_) => {
                layout
                    .slots
                    .iter()
                    .find(|slot| slot.body.contains(point))?
                    .body
            }
        })
    }

    // --------------------------------------------------------------------
    // Tab List
    // --------------------------------------------------------------------

    /// Opens the menu of all tabs under the tab list button, as a click on
    /// it does, the active tab marked and highlighted, for an app's key;
    /// ask for a redraw after. `false` when there is no button, as every tab
    /// fits or the strip goes without one ([`TabStrip::with_tab_list_button`]),
    /// or before the first frame.
    pub fn open_tab_list(&mut self) -> bool {
        let Some(anchor) = self.layout.as_ref().and_then(|layout| layout.tab_list) else {
            return false;
        };
        let entries = self
            .tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| {
                let item = MenuItem::new(tab.id, tab.title.as_str());
                MenuEntry::Item(item.with_radio(self.active == Some(index)))
            })
            .collect();
        let mut menu = Menu::new(entries);
        menu.open(anchor, PopupSide::Below);
        if let Some(active) = self.active {
            // From no highlight, one step down is the first tab.
            menu.move_highlight(active as isize + 1);
        }
        self.tab_list = Some(menu);
        // The pointer is the menu's until it closes.
        self.pointer = None;
        self.hovered = None;
        true
    }

    /// Whether the menu of all tabs is open. While it is, offer the strip
    /// every input before anything else.
    pub fn is_tab_list_open(&self) -> bool {
        self.tab_list.is_some()
    }

    /// Where the open menu of all tabs was last drawn, over the window, for
    /// [`FocusTree::trap_popup`](crate::FocusTree::trap_popup); `None` while
    /// it is closed.
    pub fn tab_list_rect(&self) -> Option<Rect> {
        self.tab_list_rect
    }

    /// Closes the menu of all tabs.
    fn close_tab_list(&mut self) {
        self.tab_list = None;
        self.tab_list_rect = None;
    }

    /// Activates the tab `id` chosen in the menu of all tabs, scrolling it
    /// into view, or closes the menu, as its `response` says.
    fn settle_tab_list(&mut self, response: MenuResponse<TabId>) -> TabStripResponse {
        match response {
            MenuResponse::Activated(id) => {
                self.close_tab_list();
                let was_active = self.active() == Some(id);
                match self.activate(id) && !was_active {
                    true => TabStripResponse::Activated(id),
                    false => TabStripResponse::Handled,
                }
            }
            MenuResponse::Closed => {
                self.close_tab_list();
                TabStripResponse::Handled
            }
            MenuResponse::Handled => TabStripResponse::Handled,
            MenuResponse::Ignored => TabStripResponse::Ignored,
        }
    }

    // --------------------------------------------------------------------
    // Drawing
    // --------------------------------------------------------------------

    /// Draws a short faint line between each two quiet tabs side by side
    /// (neither active nor under the pointer), so filled tabs part from each
    /// other; or after every tab, `every`, for underlined ones.
    fn draw_separators(
        &self,
        frame: &mut Frame,
        theme: &Theme,
        layout: &TabStripLayout,
        every: bool,
    ) {
        let quiet = |slot: &TabSlot| {
            let id = self.tabs[slot.index].id;
            self.active != Some(slot.index)
                && !matches!(
                    self.hovered,
                    Some(TabStripHit::Tab(hovered) | TabStripHit::Close(hovered)) if hovered == id
                )
        };
        let stroke = logical(STROKE, layout.scale_factor);
        let color = theme.surface.mix(theme.foreground, SEPARATOR_SHARE);
        let right_end = layout.bar.x + layout.bar.width;
        let short = |body: Rect, x: f32| {
            let inset = (body.height / 4.0).round();
            Rect::new(x.round(), body.y + inset, stroke, body.height - 2.0 * inset)
        };
        for pair in layout.slots.windows(2) {
            if let [left, right] = pair
                && (every || (quiet(left) && quiet(right)))
            {
                frame.fill_rect(short(right.body, right.body.x), color);
            }
        }
        if let Some(last) = layout.slots.last().filter(|_| every) {
            let x = last.body.x + last.body.width;
            if x + stroke <= right_end {
                frame.fill_rect(short(last.body, x), color);
            }
        }
    }

    /// Draws the line down each side of every tab, as
    /// [`Self::with_tab_borders`] says: at each place two tabs meet, and
    /// after the last, but not at an end of the strip nor beside an edged
    /// active tab.
    fn draw_tab_borders(&self, frame: &mut Frame, theme: &Theme, layout: &TabStripLayout) {
        let stroke = logical(STROKE, layout.scale_factor);
        let color = theme.border.mix(theme.background, ACTIVE_EDGE_SHARE);
        let (left, right) = (layout.bar.x, layout.bar.x + layout.bar.width);
        let bottom = layout.bar.y + layout.bar.height;
        let edged = |slot: &TabSlot| self.edges_active() && self.active == Some(slot.index);
        let first = layout
            .slots
            .first()
            .filter(|slot| layout.prev_tab.is_some() && !edged(slot))
            .map(|slot| slot.body);
        let meeting = layout.slots.windows(2).filter_map(|pair| match pair {
            [before, after] if !edged(before) && !edged(after) => Some(after.body),
            _ => None,
        });
        let last = layout
            .slots
            .last()
            .filter(|slot| !edged(slot))
            .map(|slot| Rect::new(slot.body.x + slot.body.width, slot.body.y, 0.0, 0.0));
        let after_list = layout
            .tab_list
            .map(|list| Rect::new(list.x + list.width, list.y, 0.0, 0.0));
        for at in first
            .into_iter()
            .chain(meeting)
            .chain(last)
            .chain(after_list)
        {
            let x = at.x.round();
            if x <= left || x + stroke > right {
                continue;
            }
            let line = Rect::new(x, at.y, stroke, (bottom - at.y).max(0.0));
            frame.fill_rect_over_text(line, color);
        }
    }

    /// Draws one tab: its background, accent, title, and close button.
    fn draw_tab(&self, frame: &mut Frame, theme: &Theme, slot: &TabSlot, layout: &TabStripLayout) {
        let scale_factor = layout.scale_factor;
        let tab = &self.tabs[slot.index];
        let is_active = self.active == Some(slot.index);
        let is_hovered = matches!(
            self.hovered,
            Some(TabStripHit::Tab(id) | TabStripHit::Close(id)) if id == tab.id
        );
        let underlined = self.options.style == TabStyle::Underlined;
        if is_active && !underlined {
            let accent = self.accent_line(slot, scale_factor);
            let accent_color = self.line_color(theme, tab, true);
            match self.active_radius > 0.0 {
                true => self.draw_rounded_active(frame, theme, slot, layout, accent, accent_color),
                false => {
                    frame.fill_rect(slot.body, theme.background);
                    if let Some(line) = accent {
                        frame.fill_rect_over_text(line, accent_color);
                    }
                }
            }
        } else {
            // An inactive tab is an item, as an underlined active one is: lit
            // under the pointer, and while its close button is.
            let state = Interaction {
                holds_hover: self.hovered == Some(TabStripHit::Close(tab.id)),
                hover: f32::from(u8::from(self.hovered == Some(TabStripHit::Tab(tab.id)))),
                ..Interaction::default()
            };
            let mut look = theme.look(Role::Item, state, scale_factor);
            match self.options.style {
                TabStyle::Flat | TabStyle::Underlined => {
                    look.corner_radius = 0.0;
                    frame.draw_look(slot.body, &look);
                }
                TabStyle::Filled => {
                    look.fill = Some(theme.surface.mix(theme.background, PILL_SHARE));
                    let pill = theme.shape.tab_pill(slot.body, scale_factor);
                    frame.draw_look(pill, &look);
                }
            }
            // A line of its own shows on an inactive tab too, dimmed so it
            // stays quieter than the active tab's.
            if tab.line.is_some()
                && let Some(line) = self.accent_line(slot, scale_factor)
            {
                frame.fill_rect_over_text(line, self.line_color(theme, tab, false));
            }
        }
        // The pointer lights the title with the tab, so the tab it would
        // pick reads at full strength, not muted on the hover light.
        let text_color = match is_active || is_hovered {
            true => theme.foreground,
            false => theme.muted,
        };
        if let Some(lead) = slot.lead {
            self.draw_lead(frame, theme, tab, lead, slot.title_origin.y, text_color);
        }
        let icon_only = self.options.width == TabWidth::Icon;
        let can_close = self.options.close != TabClose::Never;
        // Part of a tab is there to be gone to, not closed.
        let show_close = tab.closable
            && !slot.peek
            && match self.options.close {
                TabClose::ActiveOrHovered => is_active || is_hovered,
                TabClose::Hovered => is_hovered,
                TabClose::Never => false,
            };
        let shifted_spinner = (tab.busy && !icon_only && is_hovered && show_close)
            .then(|| {
                Rect::new(
                    slot.close.x - slot.mark.width,
                    slot.mark.y,
                    slot.mark.width,
                    slot.mark.height,
                )
            })
            .filter(|rect| rect.x >= slot.title_origin.x);
        // The layout sized the tab for its title as measured below; the
        // label is cut only when that room ran out, or to leave space for a
        // spinner shifted left of the close button on hover.
        let title_room = match shifted_spinner {
            Some(rect) => (rect.x - slot.title_origin.x).max(0.0).min(slot.title_room),
            None => slot.title_room,
        };
        let clip = Rect::new(
            slot.title_origin.x,
            slot.body.y,
            title_room,
            slot.body.height,
        );
        let title = title_label(tab, text_color);
        let title_width = draw_styled_label(frame, theme, &title, slot.title_origin, clip);
        if tab.struck.is_some() && !icon_only {
            let metrics = frame.cell_metrics();
            let line = Rect::new(
                slot.title_origin.x,
                slot.title_origin.y + metrics.strikethrough_top(),
                title_width,
                metrics.line_thickness(),
            );
            frame.fill_rect_over_text(line, text_color);
        }
        if let Some(rect) = shifted_spinner {
            self.draw_spinner(frame, theme, rect, slot.title_origin.y);
        } else if tab.busy && !icon_only && !(is_hovered && show_close) {
            return self.draw_spinner(frame, theme, slot.mark, slot.title_origin.y);
        }
        if let Some(badge) = &tab.badge
            && !tab.busy
            && !tab.attention
            && !icon_only
            && !(is_hovered && show_close)
        {
            return draw_badge(
                frame,
                theme,
                badge,
                slot.mark,
                self.spinner_epoch.map(|epoch| (epoch, slot.title_origin.y)),
            );
        }
        // A strip that shows no close buttons made room after the title
        // for a waiting tab's dot, which shows there; a modified one has no
        // dot without a close button to stand in for.
        if !can_close {
            if tab.attention && !icon_only {
                draw_dot(frame, slot.mark, theme.accent);
            }
            return;
        }
        let dot_color = match (tab.attention, tab.modified && tab.badge.is_none()) {
            (true, _) => Some(theme.accent),
            (false, true) => Some(text_color),
            (false, false) => None,
        };
        if let (Some(color), false) = (dot_color, is_hovered) {
            draw_dot(frame, slot.close, color);
            return;
        }
        if !show_close {
            return;
        }
        // The close button lights over its tab's own light.
        let state = Interaction {
            hover: f32::from(u8::from(self.hovered == Some(TabStripHit::Close(tab.id)))),
            pressed: self.pressed == Some(Press::Close(tab.id)),
            ..Interaction::default()
        };
        frame.draw_look(slot.close, &theme.look(Role::Quiet, state, scale_factor));
        frame.draw_button_icon(Icon::Close, slot.close, text_color);
    }

    /// Draws the active tab in `slot` with its top corners rounded by
    /// [`Self::with_active_tab_radius`]: its fill, outlined in the edge
    /// color when the tabs are bordered or edged, then its `accent` line,
    /// `None` when unfocused, as a band along the same curve.
    fn draw_rounded_active(
        &self,
        frame: &mut Frame,
        theme: &Theme,
        slot: &TabSlot,
        layout: &TabStripLayout,
        accent: Option<Rect>,
        accent_color: Rgb,
    ) {
        let radius = logical(self.active_radius, layout.scale_factor);
        let stroke = logical(STROKE, layout.scale_factor);
        let body = slot.body;
        // At an end of the strip the side is left to what borders the
        // strip, so the box reaches a stroke past it and the clip cuts that
        // side's line off; reaching past the bottom by the radius squares
        // the bottom corners the same way.
        let (left, right) = (layout.bar.x, layout.bar.x + layout.bar.width);
        let start = match body.x > left {
            true => body.x,
            false => body.x - stroke,
        };
        let end = match body.x + body.width < right {
            true => body.x + body.width,
            false => body.x + body.width + stroke,
        };
        let shape =
            |top: f32| Rect::new(start, top, end - start, body.y + body.height + radius - top);
        let border = self.edges_active().then(|| Border {
            color: Rgba::from(theme.border.mix(theme.background, ACTIVE_EDGE_SHARE)),
            width: stroke,
        });
        let tab = BoxStyle {
            border,
            corner_radius: radius,
            fill: Rgba::from(theme.background),
            shadow: None,
        };
        frame.clipped(body, |frame| frame.draw_box(shape(body.y), &tab));
        if let Some(line) = accent {
            let band = BoxStyle {
                border: None,
                corner_radius: radius,
                fill: Rgba::from(accent_color),
                shadow: None,
            };
            frame.clipped(line, |frame| frame.draw_box(shape(line.y), &band));
        }
    }

    /// Whether the active tab has edges down its sides: asked for with
    /// [`Self::with_active_tab_edges`], or drawn by a rounded tab of a
    /// bordered strip along its corners.
    fn edges_active(&self) -> bool {
        self.active_edges || (self.active_radius > 0.0 && !self.borderless)
    }

    /// Draws `tab`'s icon in `lead`, or its spinner while it is busy in a
    /// strip of icons alone, which has no other room for it.
    fn draw_lead(
        &self,
        frame: &mut Frame,
        theme: &Theme,
        tab: &Tab,
        lead: Rect,
        top: f32,
        color: Rgb,
    ) {
        if tab.busy && self.options.width == TabWidth::Icon {
            return self.draw_spinner(frame, theme, lead, top);
        }
        if let Some(icon) = &tab.icon {
            frame.draw_icon(icon, lead, theme, color);
        }
    }

    /// Draws the spinner centered across `square`, on the title's
    /// line, which starts at `top`, in the theme's busy color, so work under
    /// way stands out from the tabs at rest.
    fn draw_spinner(&self, frame: &mut Frame, theme: &Theme, square: Rect, top: f32) {
        if let Some(epoch) = self.spinner_epoch {
            frame.draw_spinner(epoch, square, top, theme.color(ThemeToken::Busy));
        }
    }

    /// Draws the strip's action buttons: prev, next, and the tab
    /// list when overflowing, then new-tab.
    fn draw_buttons(&self, frame: &mut Frame, theme: &Theme, layout: &TabStripLayout) {
        if let Some(prev) = layout.prev_tab {
            self.draw_strip_button(
                frame,
                theme,
                prev,
                Icon::ChevronLeft,
                TabStripHit::PrevTab,
                Press::PrevTab,
                layout.scale_factor,
            );
        }
        if let Some(next) = layout.next_tab {
            self.draw_strip_button(
                frame,
                theme,
                next,
                Icon::ChevronRight,
                TabStripHit::NextTab,
                Press::NextTab,
                layout.scale_factor,
            );
        }
        if let Some(tab_list) = layout.tab_list {
            self.draw_strip_button(
                frame,
                theme,
                tab_list,
                Icon::ChevronDown,
                TabStripHit::TabList,
                Press::TabList,
                layout.scale_factor,
            );
        }
        if let Some(new_tab) = layout.new_tab {
            self.draw_strip_button(
                frame,
                theme,
                new_tab,
                Icon::Plus,
                TabStripHit::NewTab,
                Press::NewTab,
                layout.scale_factor,
            );
        }
    }

    /// Draws one of the strip's own buttons.
    #[allow(clippy::too_many_arguments)]
    fn draw_strip_button(
        &self,
        frame: &mut Frame,
        theme: &Theme,
        rect: Rect,
        icon: Icon,
        hit: TabStripHit,
        press: Press,
        scale_factor: f64,
    ) {
        let state = Interaction {
            hover: f32::from(u8::from(self.hovered == Some(hit))),
            pressed: self.pressed == Some(press),
            selected: press == Press::TabList && self.is_tab_list_open(),
            ..Interaction::default()
        };
        frame.draw_look(rect, &theme.look(Role::Quiet, state, scale_factor));
        let color = match state.hover > 0.0 || state.pressed || state.selected {
            true => theme.foreground,
            false => theme.muted,
        };
        frame.draw_button_icon(icon, rect, color);
    }

    /// Draws, while a tab is dragged, the marker of the gap it would land
    /// in and its title beside the pointer.
    fn draw_drag(&self, frame: &mut Frame, theme: &Theme, layout: &TabStripLayout) {
        let dragged = self.drag.payload().zip(self.drag.position());
        let Some(pointer) = dragged.map(|(_, pointer)| pointer).or(self.drop_marker) else {
            return;
        };
        if let Some((_, x)) = layout.gap_at(pointer) {
            let width = logical(GAP_MARKER, layout.scale_factor);
            let marker = Rect::new(
                (x - width / 2.0).round(),
                layout.bar.y,
                width,
                layout.bar.height,
            );
            frame.overlay(|frame| frame.fill_rect(marker, theme.accent));
        }
        if let Some(index) = dragged.and_then(|(id, _)| self.index_of(*id)) {
            self.drag.draw(frame, &self.tabs[index].title, theme);
        }
    }

    /// Draws the line along the strip's bottom, open under the active tab
    /// so it joins the content below; or whole under underlined tabs, the
    /// active one's accent line over it.
    fn draw_border(&self, frame: &mut Frame, theme: &Theme, layout: &TabStripLayout) {
        let bar = layout.bar;
        let stroke = logical(STROKE, layout.scale_factor);
        let y = bar.y + bar.height - stroke;
        if self.options.style == TabStyle::Underlined {
            frame.fill_rect_over_text(Rect::new(bar.x, y, bar.width, stroke), theme.border);
            let active = layout
                .slots
                .iter()
                .find(|slot| self.active == Some(slot.index));
            if let Some(slot) = active
                && let Some(line) = self.accent_line(slot, layout.scale_factor)
            {
                frame.fill_rect_over_text(
                    line,
                    self.line_color(theme, &self.tabs[slot.index], true),
                );
            }
            return;
        }
        let gap = layout
            .slots
            .iter()
            .find(|slot| self.active == Some(slot.index))
            .map(|slot| (slot.body.x, slot.body.x + slot.body.width));
        let (gap_start, gap_end) = gap.unwrap_or((bar.x, bar.x));
        let right = bar.x + bar.width;
        frame.fill_rect_over_text(Rect::new(bar.x, y, gap_start - bar.x, stroke), theme.border);
        frame.fill_rect_over_text(Rect::new(gap_end, y, right - gap_end, stroke), theme.border);
        // A rounded tab drew its own edges, along its corners.
        if self.active_edges && self.active_radius <= 0.0 && gap.is_some() {
            self.draw_active_edges(frame, theme, layout, (gap_start, gap_end));
        }
    }

    /// Draws the active tab's side edges, the tab spanning `start..end`:
    /// from under its accent line (its top when it has none) down to the
    /// strip's bottom, where the border breaks under it.
    fn draw_active_edges(
        &self,
        frame: &mut Frame,
        theme: &Theme,
        layout: &TabStripLayout,
        (start, end): (f32, f32),
    ) {
        let Some(slot) = layout
            .slots
            .iter()
            .find(|slot| self.active == Some(slot.index))
        else {
            return;
        };
        let stroke = logical(STROKE, layout.scale_factor);
        let top = self
            .accent_line(slot, layout.scale_factor)
            .map_or(slot.body.y, |line| line.y + line.height);
        let bottom = layout.bar.y + layout.bar.height;
        let color = theme.border.mix(theme.background, ACTIVE_EDGE_SHARE);
        // Not at an end of the strip, where what borders the strip (a
        // pane's divider, the window's edge) is the tab's edge: two lines
        // side by side would read as a double one.
        let (left, right) = (layout.bar.x, layout.bar.x + layout.bar.width);
        let sides = [
            (start > left).then_some(start),
            (end < right).then_some(end - stroke),
        ];
        for x in sides.into_iter().flatten() {
            let edge = Rect::new(x.round(), top, stroke, (bottom - top).max(0.0));
            frame.fill_rect_over_text(edge, color);
        }
    }

    /// The accent line along the top of the active tab in `slot`, reaching
    /// [`Self::accent_overhang`] above it; along its bottom, over the
    /// strip's border, for underlined tabs.
    fn accent_line(&self, slot: &TabSlot, scale_factor: f64) -> Option<Rect> {
        let accent = logical(ACCENT_THICKNESS, scale_factor);
        let top = match self.options.style {
            TabStyle::Underlined => slot.body.y + slot.body.height - accent,
            TabStyle::Flat | TabStyle::Filled => slot.body.y - self.accent_overhang,
        };
        let line = Rect::new(slot.body.x, top, slot.body.width, accent);
        Some(line)
    }

    /// The color of `tab`'s line along its top: its own, else the accent;
    /// dimmed when the tab is inactive, or while the strip's pane or the
    /// window has lost the focus.
    fn line_color(&self, theme: &Theme, tab: &Tab, active: bool) -> Rgb {
        let color = tab.line.map_or(theme.accent, |token| theme.color(token));
        match !active || self.unfocused || self.window_inactive {
            true => color.mix(theme.background, INACTIVE_ACCENT_SHARE),
            false => color,
        }
    }

    // --------------------------------------------------------------------
    // Accessibility
    // --------------------------------------------------------------------

    /// Describes the strip as last drawn to screen readers as `id`: a tab
    /// list holding every tab (named by its title, the active one
    /// selected, the hidden ones without bounds, each in sight that can be
    /// closed holding its close button, named "Close" and its title) and
    /// the strip's buttons, all clickable, the tab list button holding its
    /// menu while open. A tab's node is the child of `id`
    /// numbered by its [`TabId`]. Nothing before the first frame.
    pub fn access(&self, frame: &mut Frame, id: FocusId) {
        let Some(layout) = &self.layout else {
            return;
        };
        frame.enter_access(id, layout.bar, Node::new(AccessRole::TabList));
        for (index, tab) in self.tabs.iter().enumerate() {
            let rect = layout
                .slots
                .iter()
                .find(|slot| slot.index == index)
                .map_or_else(Rect::default, |slot| slot.body);
            let mut node = Node::new(AccessRole::Tab);
            node.set_label(tab.title.as_str());
            let badge = tab.badge.as_ref().map(|badge| badge.name.as_str());
            let notes: Vec<&str> = badge.into_iter().chain(tab.struck.as_deref()).collect();
            if !notes.is_empty() {
                node.set_description(notes.join(", "));
            }
            node.set_selected(self.active == Some(index));
            node.add_action(Action::Click);
            let tab_id = id.child(tab.id.0);
            let close = layout
                .slots
                .iter()
                .find(|slot| slot.index == index)
                .filter(|_| tab.closable && self.options.close != TabClose::Never)
                .map(|slot| slot.close);
            let Some(close) = close else {
                frame.access(tab_id, rect, node);
                continue;
            };
            frame.enter_access(tab_id, rect, node);
            let mut button = Node::new(AccessRole::Button);
            button.set_label(format!("{} {}", self.strings.close, tab.title));
            button.add_action(Action::Click);
            frame.access(tab_id.child(CLOSE_NODE), close, button);
            frame.leave_access();
        }
        if let Some(prev) = layout.prev_tab {
            let mut button = Node::new(AccessRole::Button);
            button.set_label(self.strings.prev_tab.as_ref());
            button.add_action(Action::Click);
            frame.access(id.child(PREV_TAB_NODE), prev, button);
        }
        if let Some(next) = layout.next_tab {
            let mut button = Node::new(AccessRole::Button);
            button.set_label(self.strings.next_tab.as_ref());
            button.add_action(Action::Click);
            frame.access(id.child(NEXT_TAB_NODE), next, button);
        }
        if let Some(rect) = layout.tab_list {
            let list = id.child(TAB_LIST_NODE);
            let mut button = Node::new(AccessRole::Button);
            button.set_label(self.strings.tab_list.as_ref());
            button.set_has_popup(HasPopup::Menu);
            button.set_expanded(self.is_tab_list_open());
            button.add_action(Action::Click);
            frame.enter_access(list, rect, button);
            if let Some(menu) = &self.tab_list {
                menu.access(frame, list.child(MENU_NODE));
            }
            frame.leave_access();
        }
        if let Some(rect) = layout.new_tab {
            let mut new_tab = Node::new(AccessRole::Button);
            let label = self.new_tab_label.as_ref().unwrap_or(&self.strings.new_tab);
            new_tab.set_label(label.as_ref());
            new_tab.add_action(Action::Click);
            frame.access(id.child(NEW_TAB_NODE), rect, new_tab);
        }
        frame.leave_access();
    }

    /// Does what a screen reader's `action` on the strip described as `id`
    /// asks: a click on a tab activates it, on its close button asks to
    /// close it, on the new-tab button asks for a tab, and on the tab list
    /// button opens its menu or closes it, whose items a click chooses.
    /// Ignored for other actions and nodes.
    pub fn access_action(&mut self, id: FocusId, action: AccessAction) -> TabStripResponse {
        let list = id.child(TAB_LIST_NODE);
        if let Some(menu) = &mut self.tab_list {
            let response = menu.access_action(list.child(MENU_NODE), action.clone());
            if !response.is_ignored() {
                return self.settle_tab_list(response);
            }
        }
        let AccessAction::Click(target) = action else {
            return TabStripResponse::Ignored;
        };
        if target == id.child(PREV_TAB_NODE) {
            return self.step_active(-1);
        }
        if target == id.child(NEXT_TAB_NODE) {
            return self.step_active(1);
        }
        if target == list {
            match self.is_tab_list_open() {
                true => self.close_tab_list(),
                false => {
                    self.open_tab_list();
                }
            }
            return TabStripResponse::Handled;
        }
        if target == id.child(NEW_TAB_NODE) && !self.options.no_new_tab {
            return TabStripResponse::NewTab;
        }
        let close = self
            .tabs
            .iter()
            .filter(|tab| tab.closable && self.options.close != TabClose::Never)
            .find(|tab| id.child(tab.id.0).child(CLOSE_NODE) == target);
        if let Some(tab) = close {
            return TabStripResponse::Close(tab.id);
        }
        let tab = self
            .tabs
            .iter()
            .map(|tab| tab.id)
            .find(|tab| id.child(tab.0) == target);
        match tab {
            Some(tab) => {
                self.activate(tab);
                TabStripResponse::Activated(tab)
            }
            None => TabStripResponse::Ignored,
        }
    }

    // --------------------------------------------------------------------
    // Helpers
    // --------------------------------------------------------------------

    /// Moves the dropped tab to the gap it was dropped in; a drop off the
    /// strip is the app's.
    fn drop_tab(&mut self, dropped: Dropped<TabId>) -> TabStripResponse {
        let Some(layout) = &self.layout else {
            return TabStripResponse::Handled;
        };
        let Some((gap, _)) = layout.gap_at(dropped.position) else {
            return TabStripResponse::DroppedOutside(TabDrag {
                position: dropped.position,
                tab: dropped.payload,
            });
        };
        let Some(from) = self.index_of(dropped.payload) else {
            return TabStripResponse::Handled;
        };
        match self.move_tab(dropped.payload, index_for_gap(from, gap)) {
            true => TabStripResponse::Moved(dropped.payload),
            false => TabStripResponse::Handled,
        }
    }

    /// The index of the tab `id`.
    fn index_of(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id)
    }

    /// Whether tab `id` is open and can be closed from the strip.
    fn is_closable(&self, id: TabId) -> bool {
        self.tabs.iter().any(|tab| tab.id == id && tab.closable)
    }

    /// Runs `change` on tab `id`; whether it is open.
    fn update_tab(&mut self, id: TabId, change: impl FnOnce(&mut Tab)) -> bool {
        let Some(index) = self.index_of(id) else {
            return false;
        };
        change(&mut self.tabs[index]);
        true
    }

    /// Makes the tab at `index` active and asks for it to be shown.
    fn set_active(&mut self, index: usize) {
        self.active = Some(index);
        self.reveal_active = true;
    }

    /// Steps the active tab `delta` places, returning `Activated` when it
    /// changes.
    fn step_active(&mut self, delta: isize) -> TabStripResponse {
        let old = self.active();
        match self.cycle(delta) {
            Some(id) if Some(id) != old => TabStripResponse::Activated(id),
            Some(_) | None => TabStripResponse::Handled,
        }
    }

    /// Whether a press on the strip is not yet released, or a tab is
    /// armed to drag or dragged: what the pointer does next is the
    /// strip's wherever it goes.
    pub(crate) fn is_engaged(&self) -> bool {
        self.pressed.is_some() || self.drag.payload().is_some()
    }

    /// Whether the pointer is over the strip as last drawn.
    fn is_pointer_inside(&self) -> bool {
        match (self.pointer, &self.layout) {
            (Some(point), Some(layout)) => layout.bar.contains(point),
            (None, _) | (_, None) => false,
        }
    }

    /// Moves the hover to `hit`, redrawing when it changed.
    fn set_hovered(&mut self, cx: &mut EventCx<'_>, hit: Option<TabStripHit>) {
        if self.hovered != hit {
            self.hovered = hit;
            cx.request_redraw();
        }
    }

    /// A press of `button` over `hit`.
    fn press(
        &mut self,
        cx: &mut EventCx<'_>,
        button: PointerButton,
        hit: Option<TabStripHit>,
    ) -> TabStripResponse {
        let Some(hit) = hit else {
            return match self.is_pointer_inside() {
                true => TabStripResponse::Handled,
                false => TabStripResponse::Ignored,
            };
        };
        cx.request_redraw();
        match (button, hit) {
            (PointerButton::Left, TabStripHit::Tab(id)) => {
                let was_active = self.active() == Some(id);
                self.activate(id);
                if let (Some(point), Some(layout)) = (self.pointer, &self.layout) {
                    self.drag.arm(id, point, layout.scale_factor);
                }
                match was_active {
                    true => TabStripResponse::Handled,
                    false => TabStripResponse::Activated(id),
                }
            }
            (PointerButton::Left, TabStripHit::Close(id)) => {
                self.pressed = Some(Press::Close(id));
                TabStripResponse::Handled
            }
            (PointerButton::Left, TabStripHit::NewTab) => {
                self.pressed = Some(Press::NewTab);
                TabStripResponse::Handled
            }
            (PointerButton::Left, TabStripHit::NextTab) => {
                self.pressed = Some(Press::NextTab);
                TabStripResponse::Handled
            }
            (PointerButton::Left, TabStripHit::PrevTab) => {
                self.pressed = Some(Press::PrevTab);
                TabStripResponse::Handled
            }
            (PointerButton::Left, TabStripHit::TabList) => {
                self.pressed = Some(Press::TabList);
                TabStripResponse::Handled
            }
            (PointerButton::Middle, TabStripHit::Tab(id) | TabStripHit::Close(id))
                if self.is_closable(id) =>
            {
                self.pressed = Some(Press::Middle(id));
                TabStripResponse::Handled
            }
            (PointerButton::Right, TabStripHit::Tab(id) | TabStripHit::Close(id)) => {
                TabStripResponse::ContextMenu(id)
            }
            (
                PointerButton::Back
                | PointerButton::Forward
                | PointerButton::Middle
                | PointerButton::Other(_)
                | PointerButton::Right,
                _,
            ) => TabStripResponse::Handled,
        }
    }

    /// A release over `hit`: completes the pending press if it is still
    /// over the part it began on.
    fn release(&mut self, cx: &mut EventCx<'_>, hit: Option<TabStripHit>) -> TabStripResponse {
        let Some(press) = self.pressed.take() else {
            return TabStripResponse::Ignored;
        };
        cx.request_redraw();
        match (press, hit) {
            (Press::Close(id), Some(TabStripHit::Close(over))) if id == over => {
                TabStripResponse::Close(id)
            }
            (Press::Middle(id), Some(TabStripHit::Tab(over) | TabStripHit::Close(over)))
                if id == over =>
            {
                TabStripResponse::Close(id)
            }
            (Press::NewTab, Some(TabStripHit::NewTab)) => TabStripResponse::NewTab,
            (Press::NextTab, Some(TabStripHit::NextTab)) => self.step_active(1),
            (Press::PrevTab, Some(TabStripHit::PrevTab)) => self.step_active(-1),
            (Press::TabList, Some(TabStripHit::TabList)) => {
                self.open_tab_list();
                TabStripResponse::Handled
            }
            (
                Press::Close(_)
                | Press::Middle(_)
                | Press::NewTab
                | Press::NextTab
                | Press::PrevTab
                | Press::TabList,
                _,
            ) => TabStripResponse::Handled,
        }
    }

    /// Scrolls the tabs by the wheel's `delta`: a tab per line, or per strip
    /// height of pixels.
    fn scroll(&mut self, cx: &mut EventCx<'_>, delta: WheelDelta) {
        let Some(layout) = &self.layout else {
            return;
        };
        // Down and right both scroll toward the later tabs.
        let steps = match delta {
            WheelDelta::Lines(lines) => {
                let lines = if lines.x != 0.0 { lines.x } else { -lines.y };
                lines.signum() as isize * lines.abs().ceil() as isize
            }
            WheelDelta::Pixels(position) => {
                let pixels = if position.x != 0.0 {
                    position.x
                } else {
                    -position.y
                };
                self.scroll_rest += pixels;
                let whole = (self.scroll_rest / layout.bar.height.max(1.0)).trunc();
                self.scroll_rest -= whole * layout.bar.height;
                whole as isize
            }
        };
        let first = self
            .first
            .saturating_add_signed(steps)
            .min(layout.last_first);
        if first != self.first {
            self.first = first;
            cx.request_redraw();
        }
    }
}

impl Widget for TabStrip {
    type Output = Rect;
    type Response = TabStripResponse;

    /// Reacts to `input`: hover, clicks on tabs and buttons,
    /// middle-click to close, and the wheel to scroll tabs that do not fit;
    /// while the menu of all tabs is open, every input is the menu's.
    /// Offer it every input before acting on it, and leave alone what it
    /// handled.
    fn handle(&mut self, input: &Input, cx: &mut EventCx<'_>) -> TabStripResponse {
        if let Some(menu) = &mut self.tab_list {
            let response = menu.handle(input, cx);
            let answer = self.settle_tab_list(response);
            if !self.is_tab_list_open() {
                self.pointer = input.position();
            }
            // Losing the window's focus closes the menu, and is everyone's.
            return match *input == Input::FocusLost {
                true => TabStripResponse::Ignored,
                false => answer,
            };
        }
        match self.drag.handle_event(input, cx) {
            DragResponse::Cancelled => return TabStripResponse::Handled,
            DragResponse::Dropped(dropped) => return self.drop_tab(dropped),
            DragResponse::Ignored => {}
            DragResponse::Moved | DragResponse::Started => {
                self.pointer = self.drag.position();
                let (Some(&tab), Some(position)) = (self.drag.payload(), self.drag.position())
                else {
                    return TabStripResponse::Handled;
                };
                return TabStripResponse::Dragging(TabDrag { position, tab });
            }
        }
        match input {
            Input::PointerButton(button) => {
                self.pointer = Some(button.position);
                let hit = self.hit_test(button.position);
                match button.pressed {
                    true => self.press(cx, button.button, hit),
                    false => self.release(cx, hit),
                }
            }
            Input::PointerLeft => {
                self.pointer = None;
                self.set_hovered(cx, None);
                TabStripResponse::Ignored
            }
            Input::PointerMoved(point) => {
                self.pointer = Some(*point);
                self.set_hovered(cx, self.hit_test(*point));
                match self.is_pointer_inside() {
                    true => TabStripResponse::Handled,
                    false => TabStripResponse::Ignored,
                }
            }
            Input::Wheel(wheel) if self.is_pointer_inside() => {
                self.scroll(cx, wheel.delta);
                TabStripResponse::Handled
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
            | Input::Wheel(_) => TabStripResponse::Ignored,
        }
    }

    /// Draws the strip along the top of `area` in `theme`'s colors, and the
    /// open menu of all tabs in the frame's overlay, and
    /// returns the part of `area` below it, which is the app's to draw the
    /// active tab's content in.
    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) -> Rect {
        if self.strings != theme.strings {
            self.strings = theme.strings.clone();
        }
        let reveal = self.active.filter(|_| self.reveal_active);
        // Measured as they are drawn, so each tab is as wide as its title.
        let title_widths: Vec<f32> = self
            .tabs
            .iter()
            .map(|tab| styled_label_width(frame, theme, &title_label(tab, theme.foreground)))
            .collect();
        let layout = TabStripLayout::new(
            area,
            frame.cell_metrics(),
            label_space(frame, theme),
            frame.scale_factor(),
            self.options,
            &self.tabs,
            &title_widths,
            self.first,
            reveal,
        );
        self.first = layout.first;
        self.reveal_active = false;
        // Tabs may have moved under a pointer that has not: a closed tab's
        // neighbor slides under it.
        self.hovered = self.pointer.and_then(|point| layout.hit(point, &self.tabs));
        if layout.tab_list.is_none() {
            self.close_tab_list();
        }
        let bar = layout.bar;
        frame.fill_rect(bar, theme.surface);
        self.cut_titles = layout
            .slots
            .iter()
            .filter(|slot| {
                let title = title_label(&self.tabs[slot.index], theme.foreground);
                slot.peek || styled_label_width(frame, theme, &title) > slot.title_room + 0.5
            })
            .map(|slot| self.tabs[slot.index].id)
            .collect();
        for slot in &layout.slots {
            match slot.peek {
                true => frame.clipped(slot.body, |frame| {
                    self.draw_tab(frame, theme, slot, &layout);
                    let side = match slot.index < layout.first {
                        true => FadeSide::Left,
                        false => FadeSide::Right,
                    };
                    draw_fade(frame, slot.body, theme.surface, side);
                }),
                false => self.draw_tab(frame, theme, slot, &layout),
            }
        }
        match (self.options.style, self.borderless) {
            (TabStyle::Underlined, _) => self.draw_separators(frame, theme, &layout, true),
            (_, false) => self.draw_tab_borders(frame, theme, &layout),
            (TabStyle::Filled, true) => self.draw_separators(frame, theme, &layout, false),
            (TabStyle::Flat, true) => {}
        }
        self.draw_buttons(frame, theme, &layout);
        self.draw_border(frame, theme, &layout);
        self.draw_drag(frame, theme, &layout);
        self.layout = Some(layout);
        let window = frame.bounds();
        self.tab_list_rect = self
            .tab_list
            .as_mut()
            .and_then(|menu| menu.draw(frame, window, theme));
        Rect::new(
            area.x,
            bar.y + bar.height,
            area.width,
            (area.height - bar.height).max(0.0),
        )
    }

    /// Says whether the strip's pane has the focus: an unfocused strip's
    /// active tab has no accent line. Ask for a redraw after.
    fn set_focused(&mut self, focused: bool) {
        self.unfocused = !focused;
    }

    /// Whether the app last said the strip's pane has the focus.
    fn is_focused(&self) -> bool {
        !self.unfocused
    }

    /// Asks `cx` for a redraw of its window while a busy tab's spinner
    /// turns, and
    /// returns when it next turns, for the app's
    /// [`Application::about_to_wait`](crate::Application::about_to_wait)
    /// to hand back; `None` while no tab is busy or motion is reduced.
    fn about_to_wait(&mut self, cx: &mut EventCx<'_>) -> Option<Instant> {
        let epoch = self.spinner_epoch.filter(|_| !cx.reduced_motion())?;
        let now = Instant::now();
        // Only calm spinners turning, the strip is drawn at their pace.
        let busy = self
            .tabs
            .iter()
            .any(|tab| tab.busy || tab.badge.as_ref().is_some_and(TabBadge::spins_busily));
        let next = match busy {
            true => spinner::next_turn(epoch, now),
            false => spinner::next_calm_turn(epoch, now),
        };
        // A frame when the spinner next turns, never at once: asked at once,
        // each frame drawn would ask for the next straight away.
        cx.request_redraw_at(next);
        Some(next)
    }
}

impl Response for TabStripResponse {
    fn is_ignored(&self) -> bool {
        matches!(self, Self::Ignored)
    }
}

// ========================================================================
// TabBadge Implementations
// ========================================================================

impl TabBadge {
    /// A badge of the symbol `icon`, standing for `name`, counting one.
    pub fn new(icon: impl Into<AnyIcon>, name: impl Into<String>) -> Self {
        Self {
            calm: false,
            count: 1,
            counts: Vec::new(),
            mark: BadgeMark::Icon(icon.into()),
            name: name.into(),
            small: false,
        }
    }

    /// A badge of a spinner in `color`, standing for `name`, counting one.
    /// It turns as a busy tab's does ([`TabStrip::about_to_wait`]).
    pub fn spinner(color: ThemeToken, name: impl Into<String>) -> Self {
        Self {
            calm: false,
            count: 1,
            counts: Vec::new(),
            mark: BadgeMark::Spinner(color),
            name: name.into(),
            small: false,
        }
    }

    /// Whether it turns.
    fn spins(&self) -> bool {
        matches!(self.mark, BadgeMark::Spinner(_))
    }

    /// This badge's symbol drawn smaller, centered in its square: for a
    /// state worth a glance rather than a look, such as a file gone from
    /// disk.
    pub fn small(self) -> Self {
        Self {
            small: true,
            ..self
        }
    }

    /// This badge counting `count`, shown from two up: in a symbol's
    /// corner, or after a spinner on its line.
    pub fn with_count(self, count: u32) -> Self {
        Self { count, ..self }
    }

    /// This spinner turning at half the pace of a busy one
    /// ([`Frame::draw_calm_spinner`]), for work left running in the
    /// background rather than under way.
    pub fn calm(self) -> Self {
        Self { calm: true, ..self }
    }

    /// Whether it turns at the busy pace.
    fn spins_busily(&self) -> bool {
        self.spins() && !self.calm
    }

    /// This spinner counting things of several kinds, each a count and the
    /// color it is written in, after the spinner on its line in the order
    /// given; a count of none is left out, so the colors say which is
    /// which.
    pub fn with_counts(self, counts: impl IntoIterator<Item = (u32, ThemeToken)>) -> Self {
        Self {
            counts: counts.into_iter().collect(),
            ..self
        }
    }

    /// What a spinner writes after it on its line, each count as written
    /// and its color; none for a symbol.
    fn row_counts(&self) -> Vec<(String, ThemeToken)> {
        let BadgeMark::Spinner(color) = self.mark else {
            return Vec::new();
        };
        let counts = match self.counts.is_empty() {
            true => vec![(self.count, color)]
                .into_iter()
                .filter(|(count, _)| *count >= 2)
                .collect(),
            false => self
                .counts
                .iter()
                .copied()
                .filter(|(count, _)| *count > 0)
                .collect::<Vec<_>>(),
        };
        counts
            .into_iter()
            .map(|(count, color)| (counted(count), color))
            .collect()
    }

    /// The cells of the line's font it takes past the square of a spinner
    /// alone: its counts, small, and the gaps between them.
    pub(crate) fn extra_cells(&self) -> f32 {
        let counts = self.row_counts();
        if counts.is_empty() {
            return 0.0;
        }
        let written: usize = counts.iter().map(|(text, _)| text.chars().count()).sum();
        let small = (written + counts.len() - 1) as f32 * ROW_COUNT_SHARE;
        (1.0 + small - SQUARE_CELLS).max(0.0)
    }
}

// ========================================================================
// Tab Implementations
// ========================================================================

impl Tab {
    /// Tab `id` titled `title`, with no marks.
    fn new(id: TabId, title: String) -> Self {
        Self {
            attention: false,
            badge: None,
            busy: false,
            closable: true,
            icon: None,
            id,
            line: None,
            modified: false,
            struck: None,
            title,
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The index a tab now at `from` takes when dropped in gap `gap` (the gap
/// before the tab at that index, before the tab is taken out).
fn index_for_gap(from: usize, gap: usize) -> usize {
    match gap > from {
        true => gap - 1,
        false => gap,
    }
}

/// Draws a round dot in `color` centered in `square`, a share of its side
/// across: a tab's modified or waiting mark.
fn draw_dot(frame: &mut Frame, square: Rect, color: Rgb) {
    let side = (square.height * MODIFIED_DOT_SHARE).round().max(1.0);
    let dot = Rect::new(
        (square.x + (square.width - side) / 2.0).round(),
        (square.y + (square.height - side) / 2.0).round(),
        side,
        side,
    );
    let style = BoxStyle {
        border: None,
        corner_radius: side / 2.0,
        fill: Rgba::from(color),
        shadow: None,
    };
    frame.draw_box(dot, &style);
}

/// Fades the `side` end of `body`, a tab shown in part, into `color`, the
/// strip's own, so its cut edge reads as the tab going on out of sight
/// rather than as a narrow tab.
fn draw_fade(frame: &mut Frame, body: Rect, color: Rgb, side: FadeSide) {
    let width = (FADE_CELLS * frame.cell_metrics().width).min(body.width);
    let step = width / FADE_STEPS as f32;
    for at in 0..FADE_STEPS {
        let (share, x) = match side {
            FadeSide::Left => (
                (FADE_STEPS - at) as f32 / FADE_STEPS as f32,
                body.x + at as f32 * step,
            ),
            FadeSide::Right => (
                (at + 1) as f32 / FADE_STEPS as f32,
                body.x + body.width - width + at as f32 * step,
            ),
        };
        let alpha = (share * 255.0).round() as u8;
        let fill = Rgba::new(color.r, color.g, color.b, alpha);
        frame.fill_rect(Rect::new(x, body.y, step.ceil(), body.height), fill);
    }
}

/// Draws `badge` across `square`: its symbol, or its spinner turning from
/// `spinning`'s epoch on the title's line at its top, and from two up its
/// count small in the lower right corner, the mark drawn smaller at the top
/// left to leave it room, `9+` past nine.
fn draw_badge(
    frame: &mut Frame,
    theme: &Theme,
    badge: &TabBadge,
    square: Rect,
    spinning: Option<(Instant, f32)>,
) {
    let mark = match badge.count {
        0 | 1 if badge.small => {
            let side = (square.width.min(square.height) * BADGE_SMALL_SHARE).round();
            Rect::new(
                (square.x + (square.width - side) / 2.0).round(),
                (square.y + (square.height - side) / 2.0).round(),
                side,
                side,
            )
        }
        0 | 1 => square,
        _ => {
            let side = (square.width.min(square.height) * BADGE_ICON_SHARE).round();
            Rect::new(square.x, square.y, side, side)
        }
    };
    let count = counted(badge.count);
    match (&badge.mark, spinning) {
        (BadgeMark::Icon(icon), _) => {
            frame.draw_icon(icon, mark, theme, theme.foreground);
        }
        (BadgeMark::Spinner(color), Some((epoch, top))) => {
            let counts = badge.row_counts();
            let spinner = (epoch, top, badge.calm);
            return draw_counted_spinner(frame, theme, *color, &counts, square, spinner);
        }
        (BadgeMark::Spinner(_), None) => {}
    }
    if badge.count < 2 {
        return;
    }
    let size = square.height * BADGE_COUNT_SHARE / frame.scale_factor() as f32;
    let font = Font::new(size);
    let cell = frame.cell_metrics_of(&font);
    let width = cell.width * count.chars().count() as f32;
    let origin = Point::new(
        square.x + square.width - width,
        square.y + square.height - cell.height,
    );
    let clip = Rect::new(origin.x, origin.y, width, cell.height);
    let label = StyledText::plain(count, TextColor::Rgba(theme.foreground.into()));
    frame.with_font(&font, |frame| {
        frame.draw_text(&label, origin, clip, theme);
    });
}

/// Draws a spinner badge in `color` across `area`, turning from `epoch`
/// on the title's line at `top`, at the calm pace when `calm`, and after
/// it on that line `counts`, each as written in its color, all centered
/// together.
fn draw_counted_spinner(
    frame: &mut Frame,
    theme: &Theme,
    color: ThemeToken,
    counts: &[(String, ThemeToken)],
    area: Rect,
    (epoch, top, calm): (Instant, f32, bool),
) {
    let line = frame.cell_metrics();
    let font = Font::new(line.height * ROW_COUNT_SHARE / frame.scale_factor() as f32);
    let small = frame.cell_metrics_of(&font);
    let written: usize = counts.iter().map(|(text, _)| text.chars().count()).sum();
    let gaps = counts.len().saturating_sub(1);
    let width = line.width + small.width * (written + gaps) as f32;
    let left = (area.x + (area.width - width) / 2.0).round();
    let spinner = Rect::new(left, area.y, line.width, area.height);
    match calm {
        true => frame.draw_calm_spinner(epoch, spinner, top, theme.color(color)),
        false => frame.draw_spinner(epoch, spinner, top, theme.color(color)),
    }
    let y = count_top(line, small, top);
    let mut x = left + line.width;
    frame.with_font(&font, |frame| {
        for (text, color) in counts {
            let cells = text.chars().count() as f32;
            let label =
                StyledText::plain(text.as_str(), TextColor::Rgba(theme.color(*color).into()));
            // As tall as the line, which the small run is centered in.
            let clip = Rect::new(x, y, small.width * cells, line.height);
            frame.draw_text(&label, Point::new(x, y), clip, theme);
            x += small.width * (cells + 1.0);
        }
    });
}

/// The top of the counts after a spinner on the line at `top`, set in
/// `small`: standing a little below the spinner's lowest dots
/// ([`COUNT_DROP_SHARE`]), rather than on the line's baseline further down. A run in a smaller font is laid out in
/// the whole line's height, centered, so its baseline falls half the
/// difference lower than `small` alone says.
fn count_top(line: CellMetrics, small: CellMetrics, top: f32) -> f32 {
    let centered = (line.height - small.height) / 2.0;
    let bottom = line.height * (SPINNER_BOTTOM_SHARE + COUNT_DROP_SHARE);
    (top + bottom - small.baseline - centered).round()
}

/// `count` as a badge writes it, `9+` past nine.
fn counted(count: u32) -> String {
    match count {
        n if n > BADGE_COUNT_MAX => format!("{BADGE_COUNT_MAX}+"),
        n => n.to_string(),
    }
}

/// `tab`'s title as its label in `color`, ending in an ellipsis when cut.
fn title_label(tab: &Tab, color: Rgb) -> StyledText {
    StyledText::plain(tab.title.as_str(), TextColor::Rgba(color.into())).with_ellipsis()
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    /// The state of a part under the pointer.
    fn pointed() -> Interaction {
        Interaction {
            hover: 1.0,
            ..Interaction::default()
        }
    }
    use crate::app::access::find_node;
    use crate::app::offscreen;
    use crate::base::spinner;
    use crate::base::theme::{LabelFont, Theme};
    use crate::render::icon::spinner_frame;
    use crate::widgets::label::label_width;

    /// A strip with tabs titled `a`, `b`, `c`; `c` is active.
    fn strip() -> (TabStrip, [TabId; 3]) {
        let mut strip = TabStrip::new();
        let ids = ["a", "b", "c"].map(|title| strip.push(title));
        (strip, ids)
    }

    #[test]
    fn test_the_strip_notes_which_titles_it_cut_short() {
        let mut strip = TabStrip::new();
        let short = strip.push("a");
        let long = strip.push("a title far longer than any tab is drawn");
        let mut frame = offscreen::plain_frame(800, 100);
        strip.draw(
            &mut frame,
            Rect::new(0.0, 0.0, 800.0, 100.0),
            &Theme::dark(),
        );
        assert!(!strip.title_cut(short), "it fits");
        assert!(strip.title_cut(long), "cut to the widest a tab is");
    }

    #[test]
    fn test_a_wide_title_in_the_proportional_font_is_given_the_room_it_takes() {
        let theme = Theme {
            label_font: LabelFont::Proportional,
            ..Theme::dark()
        };
        let mut strip = TabStrip::new();
        strip.push("WWWWWWWW");
        let mut frame = offscreen::plain_frame(800, 100);
        strip.draw(&mut frame, Rect::new(0.0, 0.0, 800.0, 100.0), &theme);
        let title = title_label(&strip.tabs[0], theme.foreground);
        let width = styled_label_width(&frame, &theme, &title);
        let cells = title.width() as f32 * frame.cell_metrics().width;
        assert!(
            width > cells,
            "wider than its cells: {width} against {cells}"
        );
        let slot = &strip.layout.as_ref().expect("drawn").slots[0];
        assert!(slot.title_room >= width, "{slot:?} holds {width}");
    }

    #[test]
    fn test_a_pushed_tab_is_appended_and_active() {
        let (strip, [_, _, c]) = strip();
        assert_eq!(strip.active(), Some(c));
        assert_eq!(strip.ids().last(), Some(c));
    }

    #[test]
    fn test_closing_a_tab_before_the_active_one_keeps_the_same_tab_active() {
        let (mut strip, [a, b, _]) = strip();
        strip.activate(b);
        assert!(strip.remove(a));
        assert_eq!(strip.active(), Some(b));
    }

    #[test]
    fn test_closing_the_active_tab_activates_its_right_neighbor_or_the_last() {
        let (mut strip, [a, b, c]) = strip();
        strip.activate(b);
        strip.remove(b);
        assert_eq!(strip.active(), Some(c), "the tab that took its place");
        strip.remove(c);
        assert_eq!(strip.active(), Some(a), "it was last: the new last tab");
        strip.remove(a);
        assert_eq!(strip.active(), None);
        assert!(strip.is_empty());
        assert!(!strip.remove(a), "already closed");
    }

    #[test]
    fn test_cycling_wraps_around_both_ends() {
        let (mut strip, [a, b, c]) = strip();
        assert_eq!(strip.cycle(1), Some(a));
        assert_eq!(strip.cycle(-1), Some(c));
        assert_eq!(strip.cycle(-4), Some(b));
        assert_eq!(TabStrip::new().cycle(1), None);
    }

    #[test]
    fn test_moving_a_tab_keeps_the_others_in_order_and_the_active_tab_active() {
        let (mut strip, [a, b, c]) = strip();
        strip.activate(b);
        assert!(strip.move_tab(a, 9), "past the end moves it last");
        assert_eq!(strip.ids().collect::<Vec<_>>(), [b, c, a]);
        assert_eq!(strip.active(), Some(b));
        assert!(strip.move_tab(b, 2));
        assert_eq!(strip.ids().collect::<Vec<_>>(), [c, a, b]);
        assert_eq!(strip.active(), Some(b), "the active tab moved itself");
        assert!(!strip.move_tab(b, 2), "already there");
    }

    #[test]
    fn test_a_gap_after_the_dragged_tab_counts_it_out() {
        assert_eq!(index_for_gap(0, 2), 1, "a dragged right past its neighbor");
        assert_eq!(index_for_gap(0, 1), 0, "the gap right after it: no move");
        assert_eq!(index_for_gap(2, 0), 0);
        assert_eq!(index_for_gap(2, 3), 2, "the end, where it already is");
    }

    #[test]
    fn test_ids_are_not_reused_after_a_close() {
        let (mut strip, [_, _, c]) = strip();
        strip.remove(c);
        let d = strip.push("d");
        assert_ne!(d, c);
    }

    #[test]
    fn test_the_active_tab_joins_the_content_and_others_sit_on_the_surface() {
        let theme = Theme::dark();
        let (mut strip, [a, ..]) = strip();
        strip.activate(a);
        let area = Rect::new(0.0, 0.0, 480.0, 80.0);
        let Some(snapshot) = offscreen::render(480, 80, |frame| {
            strip.draw(frame, area, &theme);
        }) else {
            return;
        };
        let layout = strip.layout.as_ref().expect("drawn");
        let (active, inactive) = (layout.slots[0].body, layout.slots[1].body);
        let bottom = layout.bar.y + layout.bar.height - 1.0;
        snapshot.assert_pixel(active.x + 1.0, active.y, theme.accent, "the accent line");
        snapshot.assert_pixel(
            active.x + 1.0,
            active.y + active.height / 2.0,
            theme.background,
            "the active tab",
        );
        snapshot.assert_pixel(active.x + 1.0, bottom, theme.background, "the gap");
        snapshot.assert_pixel(inactive.x + 1.0, active.y + 1.0, theme.surface, "a tab");
        snapshot.assert_pixel(inactive.x + 1.0, bottom, theme.border, "the border");
    }

    #[test]
    fn test_filled_tabs_sit_on_pills_with_a_line_between_two_quiet_ones() {
        let theme = Theme::dark();
        let (strip, [_, _, c]) = strip();
        let mut strip = strip
            .with_tab_style(TabStyle::Filled)
            .with_tab_borders(false);
        strip.activate(c);
        let area = Rect::new(0.0, 0.0, 480.0, 80.0);
        let Some(snapshot) = offscreen::render(480, 80, |frame| {
            strip.draw(frame, area, &theme);
        }) else {
            return;
        };
        let layout = strip.layout.as_ref().expect("drawn");
        let (a, b) = (layout.slots[0].body, layout.slots[1].body);
        let middle = a.y + a.height / 2.0;
        let pill = theme.surface.mix(theme.background, PILL_SHARE);
        snapshot.assert_pixel(a.x + a.width / 2.0, a.y + 3.0, pill, "a quiet tab's pill");
        let line = theme.surface.mix(theme.foreground, SEPARATOR_SHARE);
        snapshot.assert_pixel(b.x, middle, line, "the line between a and b");
        // The pills stand the shape's tab gap apart, not a list row's inset
        // from each side: a's pill reaches to within half of it of b.
        let half = f32::from(theme.shape.tab_gap) / 2.0;
        snapshot.assert_pixel(b.x - half - 1.0, a.y + 3.0, pill, "a's pill up to the gap");
    }

    #[test]
    fn test_a_filled_tab_under_the_pointer_takes_the_theme_s_hover_light() {
        let theme = Theme::dark();
        let (strip, [_, _, c]) = strip();
        let mut strip = strip
            .with_tab_style(TabStyle::Filled)
            .with_tab_borders(false);
        strip.activate(c);
        let area = Rect::new(0.0, 0.0, 480.0, 80.0);
        let drawn = offscreen::render(480, 80, |frame| {
            strip.draw(frame, area, &theme);
        });
        if drawn.is_none() {
            return;
        }
        let a = strip.layout.as_ref().expect("drawn").slots[0].body;
        strip.pointer = Some(Point::new(a.x + a.width / 2.0, a.y + a.height / 2.0));
        let Some(snapshot) = offscreen::render(480, 80, |frame| {
            strip.draw(frame, area, &theme);
        }) else {
            return;
        };
        let mut look = theme.look(Role::Item, pointed(), 1.0);
        look.fill = Some(theme.surface.mix(theme.background, PILL_SHARE));
        snapshot.assert_pixel(
            a.x + a.width / 2.0,
            a.y + 3.0,
            look.over(theme.surface),
            "the hovered pill",
        );
    }

    #[test]
    fn test_the_active_tab_s_edges_run_from_under_its_accent_to_the_border_when_asked() {
        let theme = Theme::dark();
        let drawn = |edges: bool| {
            let (strip, [_, b, _]) = strip();
            let mut strip = strip.with_tab_borders(false).with_active_tab_edges(edges);
            strip.activate(b);
            let area = Rect::new(0.0, 0.0, 480.0, 80.0);
            let snapshot = offscreen::render(480, 80, |frame| {
                strip.draw(frame, area, &theme);
            })?;
            let active = strip.tab_rect(b).expect("drawn");
            let bottom = strip.layout.as_ref().expect("drawn").bar;
            Some((snapshot, active, bottom.y + bottom.height - 1.0))
        };
        let Some((snapshot, active, bottom)) = drawn(true) else {
            return;
        };
        let edge = theme.border.mix(theme.background, ACTIVE_EDGE_SHARE);
        let middle = active.y + active.height / 2.0;
        let right = active.x + active.width - 1.0;
        snapshot.assert_pixel(active.x, middle, edge, "the left edge");
        snapshot.assert_pixel(right, middle, edge, "the right edge");
        snapshot.assert_pixel(active.x, bottom, edge, "down to the border");
        snapshot.assert_pixel(active.x, active.y, theme.accent, "under the accent");
        snapshot.assert_pixel(active.x + 3.0, middle, theme.background, "the tab inside");
        let Some((plain, active, _)) = drawn(false) else {
            return;
        };
        let middle = active.y + active.height / 2.0;
        assert!(
            !plain.contains_color(Rect::new(active.x, middle, 1.0, 1.0), edge),
            "off unless asked"
        );
    }

    #[test]
    fn test_the_first_tab_leaves_its_left_edge_to_what_borders_the_strip() {
        let theme = Theme::dark();
        let (strip, [a, ..]) = strip();
        let mut strip = strip.with_active_tab_edges(true);
        strip.activate(a);
        let area = Rect::new(0.0, 0.0, 480.0, 80.0);
        let Some(snapshot) = offscreen::render(480, 80, |frame| {
            strip.draw(frame, area, &theme);
        }) else {
            return;
        };
        let active = strip.tab_rect(a).expect("drawn");
        assert_eq!(active.x, area.x, "the first tab starts the strip");
        let edge = theme.border.mix(theme.background, ACTIVE_EDGE_SHARE);
        let middle = active.y + active.height / 2.0;
        let right = active.x + active.width - 1.0;
        snapshot.assert_pixel(active.x, middle, theme.background, "no left edge");
        snapshot.assert_pixel(right, middle, edge, "the right edge");
    }

    #[test]
    fn test_every_tab_is_bordered_by_default_and_no_line_is_doubled() {
        let theme = Theme::dark();
        let (strip, [a, b, c]) = strip();
        let mut strip = strip
            .with_tab_style(TabStyle::Filled)
            .with_active_tab_edges(true);
        strip.activate(c);
        let area = Rect::new(0.0, 0.0, 480.0, 80.0);
        let Some(snapshot) = offscreen::render(480, 80, |frame| {
            strip.draw(frame, area, &theme);
        }) else {
            return;
        };
        let border = theme.border.mix(theme.background, ACTIVE_EDGE_SHARE);
        let (a, b, c) = (
            strip.tab_rect(a).expect("drawn"),
            strip.tab_rect(b).expect("drawn"),
            strip.tab_rect(c).expect("drawn"),
        );
        let middle = a.y + a.height / 2.0;
        assert_eq!(a.x, area.x, "the first tab starts the strip");
        let no_line = |x: f32| !snapshot.contains_color(Rect::new(x, middle, 1.0, 1.0), border);
        assert!(no_line(a.x), "no line at the strip's end");
        snapshot.assert_pixel(b.x, a.y + 1.0, border, "between a and b, from the top");
        snapshot.assert_pixel(b.x, middle, border, "between a and b");
        snapshot.assert_pixel(c.x, middle, border, "the active tab's own edge");
        assert!(no_line(c.x - 1.0), "not doubled beside it");
    }

    #[test]
    fn test_a_rounded_active_tab_curves_at_the_top_and_stays_square_below() {
        let theme = Theme::dark();
        let (strip, [_, b, _]) = strip();
        let mut strip = strip.with_active_tab_radius(6.0);
        strip.activate(b);
        let area = Rect::new(0.0, 0.0, 480.0, 80.0);
        let Some(snapshot) = offscreen::render(480, 80, |frame| {
            strip.draw(frame, area, &theme);
        }) else {
            return;
        };
        let active = strip.tab_rect(b).expect("drawn");
        let edge = theme.border.mix(theme.background, ACTIVE_EDGE_SHARE);
        let (middle, right) = (
            active.y + active.height / 2.0,
            active.x + active.width - 1.0,
        );
        let bottom = active.y + active.height - 1.0;
        snapshot.assert_pixel(
            active.x,
            active.y,
            theme.surface,
            "outside the top left curve",
        );
        snapshot.assert_pixel(
            right,
            active.y,
            theme.surface,
            "outside the top right curve",
        );
        let center = active.x + active.width / 2.0;
        snapshot.assert_pixel(center, active.y, theme.accent, "the accent along the top");
        snapshot.assert_pixel(active.x, middle, edge, "the left edge");
        snapshot.assert_pixel(right, middle, edge, "the right edge");
        snapshot.assert_pixel(active.x, bottom, edge, "square at the bottom");
        snapshot.assert_pixel(center, bottom, theme.background, "the gap");
    }

    #[test]
    fn test_an_underlined_strip_marks_the_active_tab_along_its_bottom_over_a_whole_border() {
        let theme = Theme::dark();
        let (strip, [a, b, c]) = strip();
        let mut strip = strip.with_tab_style(TabStyle::Underlined);
        strip.activate(b);
        let area = Rect::new(0.0, 0.0, 480.0, 80.0);
        let Some(snapshot) = offscreen::render(480, 80, |frame| {
            strip.draw(frame, area, &theme);
        }) else {
            return;
        };
        let active = strip.tab_rect(b).expect("drawn");
        let accent = strip.accent_rect().expect("an active tab");
        let bottom = active.y + active.height;
        assert_eq!(accent.y + accent.height, bottom, "along its bottom");
        let center = active.x + active.width / 2.0;
        snapshot.assert_pixel(center, bottom - 1.0, theme.accent, "the accent line");
        snapshot.assert_pixel(center, active.y + 1.0, theme.surface, "on the strip");
        let first = strip.tab_rect(a).expect("drawn");
        snapshot.assert_pixel(
            first.x + 1.0,
            bottom - 1.0,
            theme.border,
            "the border runs on",
        );
        let divider = theme.surface.mix(theme.foreground, SEPARATOR_SHARE);
        let middle = active.y + active.height / 2.0;
        for id in [a, b, c] {
            let tab = strip.tab_rect(id).expect("drawn");
            let x = tab.x + tab.width;
            snapshot.assert_pixel(x, middle, divider, "a line after every tab");
            snapshot.assert_pixel(x, active.y + 1.0, theme.surface, "short of the top");
        }
    }

    #[test]
    fn test_a_strip_without_close_buttons_still_shows_a_waiting_tab_s_dot_and_a_badge() {
        let theme = Theme::dark();
        let (strip, [a, b, _]) = strip();
        let mut strip = strip.with_close_buttons(TabClose::Never);
        strip.set_attention(a, true);
        strip.set_badge(b, Some(square_badge(ThemeToken::Busy, 1)));
        let area = Rect::new(0.0, 0.0, 480.0, 80.0);
        let Some(snapshot) = offscreen::render(480, 80, |frame| {
            strip.draw(frame, area, &theme);
        }) else {
            return;
        };
        let slots = &strip.layout.as_ref().expect("drawn").slots;
        let center = |mark: Rect| (mark.x + mark.width / 2.0, mark.y + mark.height / 2.0);
        assert!(
            slots[0].mark.width > 0.0 && slots[1].mark.width > 0.0,
            "room made"
        );
        let (x, y) = center(slots[0].mark);
        snapshot.assert_pixel(x, y, theme.accent, "the accent dot");
        let (x, y) = center(slots[1].mark);
        snapshot.assert_pixel(x, y, theme.color(ThemeToken::Busy), "the badge's symbol");
    }

    #[test]
    fn test_an_unfocused_strip_dims_the_accent() {
        let theme = Theme::dark();
        let (mut strip, [a, ..]) = strip();
        strip.activate(a);
        strip.set_focused(false);
        let area = Rect::new(0.0, 0.0, 480.0, 80.0);
        let Some(snapshot) = offscreen::render(480, 80, |frame| {
            strip.draw(frame, area, &theme);
        }) else {
            return;
        };
        let active = strip.tab_rect(a).expect("drawn");
        snapshot.assert_pixel(
            active.x + 1.0,
            active.y,
            theme.accent.mix(theme.background, INACTIVE_ACCENT_SHARE),
            "dimmed accent",
        );
    }

    #[test]
    fn test_an_overhanging_accent_rises_over_the_border_and_keeps_its_thickness() {
        let theme = Theme::dark();
        let (mut strip, [a, ..]) = strip();
        strip.activate(a);
        strip.set_accent_overhang(1.0);
        let area = Rect::new(0.0, 10.0, 480.0, 80.0);
        let Some(snapshot) = offscreen::render(480, 90, |frame| {
            strip.draw(frame, area, &theme);
        }) else {
            return;
        };
        let active = strip.tab_rect(a).expect("drawn");
        let accent = strip.accent_rect().expect("focused");
        assert_eq!(accent.y, active.y - 1.0);
        snapshot.assert_pixel(
            active.x + 1.0,
            active.y - 1.0,
            theme.accent,
            "over the border",
        );
        let below = accent.y + accent.height;
        snapshot.assert_pixel(active.x + 1.0, below, theme.background, "the tab under it");
        strip.set_focused(false);
        assert_eq!(
            strip.accent_rect(),
            Some(accent),
            "dimmed accent still overhangs"
        );
    }

    #[test]
    fn test_an_inactive_window_s_strip_dims_the_accent() {
        let theme = Theme::dark();
        let (mut strip, [a, ..]) = strip();
        strip.activate(a);
        strip.set_window_active(false);
        let area = Rect::new(0.0, 0.0, 480.0, 80.0);
        let Some(snapshot) = offscreen::render(480, 80, |frame| {
            strip.draw(frame, area, &theme);
        }) else {
            return;
        };
        let active = strip.tab_rect(a).expect("drawn");
        let dimmed = theme.accent.mix(theme.background, INACTIVE_ACCENT_SHARE);
        snapshot.assert_pixel(active.x + 1.0, active.y, dimmed, "dimmed accent");
    }

    #[test]
    fn test_a_tab_s_rect_is_where_it_was_drawn_and_the_height_is_the_strip_s() {
        let (mut strip, [a, b, _]) = strip();
        let mut frame = offscreen::plain_frame(600, 100);
        strip.draw(
            &mut frame,
            Rect::new(0.0, 0.0, 600.0, 100.0),
            &Theme::dark(),
        );
        let layout = strip.layout.clone().expect("drawn");
        assert_eq!(strip.tab_rect(a), Some(layout.slots[0].body));
        assert_eq!(strip.tab_rect(b), Some(layout.slots[1].body));
        assert_eq!(
            TabStrip::height(frame.cell_metrics(), frame.scale_factor()),
            layout.bar.height
        );
        strip.remove(a);
        assert_eq!(strip.tab_rect(a), None);
    }

    #[test]
    fn test_a_modified_tab_shows_a_dot_until_the_pointer_comes_over_it() {
        let theme = Theme::dark();
        let (mut strip, [a, b, _]) = strip();
        strip.set_modified(a, true);
        let area = Rect::new(0.0, 0.0, 480.0, 80.0);
        let render = |strip: &mut TabStrip| {
            offscreen::render(480, 80, |frame| {
                strip.draw(frame, area, &theme);
            })
        };
        let Some(dotted) = render(&mut strip) else {
            return;
        };
        let close = strip.layout.as_ref().expect("drawn").slots[0].close;
        let middle = |close: Rect| (close.x + close.width / 2.0, close.y + close.height / 2.0);
        // Beside the middle: inside the dot, off the close cross's strokes.
        let (x, y) = middle(close);
        let (x, y) = (x + 2.0, y);
        dotted.assert_pixel(x, y, theme.muted, "the dot on an inactive tab");
        strip.hovered = Some(TabStripHit::Tab(a));
        strip.pointer = Some(Point::new(close.x - 4.0, y));
        let Some(hovered) = render(&mut strip) else {
            return;
        };
        let tab = theme.look(Role::Item, pointed(), 1.0).over(theme.surface);
        hovered.assert_pixel(
            x,
            y,
            tab,
            "the close button in the dot's place, on the lit tab",
        );
        assert!(strip.set_modified(b, false));
        assert!(!strip.set_modified(TabId(99), true), "no such tab");
    }

    #[test]
    fn test_a_tab_s_own_line_shows_whether_active_or_not_in_its_color() {
        let theme = Theme::dark();
        let (mut strip, [a, _, c]) = strip();
        assert!(strip.set_line(a, Some(ThemeToken::Danger)));
        assert!(
            !strip.set_line(TabId(99), Some(ThemeToken::Danger)),
            "no such tab"
        );
        let area = Rect::new(0.0, 0.0, 480.0, 80.0);
        let line_at = |strip: &TabStrip, index: usize| {
            let slot = &strip.layout.as_ref().expect("drawn").slots[index];
            let line = strip.accent_line(slot, 1.0).expect("a line");
            (line.x + line.width / 2.0, line.y + line.height / 2.0)
        };
        let Some(drawn) = offscreen::render(480, 80, |frame| {
            strip.draw(frame, area, &theme);
        }) else {
            return;
        };
        let (x, y) = line_at(&strip, 0);
        drawn.assert_pixel(
            x,
            y,
            theme
                .color(ThemeToken::Danger)
                .mix(theme.background, INACTIVE_ACCENT_SHARE),
            "an inactive tab's own line is dimmed",
        );
        let (x, y) = line_at(&strip, 2);
        drawn.assert_pixel(x, y, theme.accent, "the active tab's accent, having none");

        strip.set_line(c, Some(ThemeToken::Danger));
        let Some(drawn) = offscreen::render(480, 80, |frame| {
            strip.draw(frame, area, &theme);
        }) else {
            return;
        };
        let (x, y) = line_at(&strip, 2);
        drawn.assert_pixel(
            x,
            y,
            theme.color(ThemeToken::Danger),
            "its own in the accent's place",
        );
    }

    #[test]
    fn test_a_struck_tab_s_title_has_a_line_through_it_and_no_other_does() {
        let theme = Theme::dark();
        let mut strip = TabStrip::new();
        // Spaces hold no glyph, so only the line can color their middle.
        let [gone, _, _] = ["a      a", "b      b", "c"].map(|title| strip.push(title));
        assert!(strip.set_struck(gone, Some("Not on disk".to_string())));
        assert!(!strip.set_struck(TabId(99), None), "no such tab");
        let area = Rect::new(0.0, 0.0, 480.0, 80.0);
        let mut line = (0.0, 0.0);
        let Some(drawn) = offscreen::render(480, 80, |frame| {
            strip.draw(frame, area, &theme);
            let metrics = frame.cell_metrics();
            line = (
                label_width(frame, &theme, "a   "),
                metrics.strikethrough_top(),
            );
        }) else {
            return;
        };
        let slots = &strip.layout.as_ref().expect("drawn").slots;
        let middle = |index: usize| {
            let origin = slots[index].title_origin;
            (origin.x + line.0, origin.y + line.1 + 0.5)
        };
        let (x, y) = middle(0);
        drawn.assert_pixel(x, y, theme.muted, "the line, in the title's color");
        let (x, y) = middle(1);
        drawn.assert_pixel(x, y, theme.surface, "no line through a tab still there");
    }

    #[test]
    fn test_a_waiting_tab_shows_an_accent_dot_over_its_modified_one() {
        let theme = Theme::dark();
        let (mut strip, [a, _, _]) = strip();
        strip.set_modified(a, true);
        assert!(strip.set_attention(a, true));
        let area = Rect::new(0.0, 0.0, 480.0, 80.0);
        let Some(dotted) = offscreen::render(480, 80, |frame| {
            strip.draw(frame, area, &theme);
        }) else {
            return;
        };
        let close = strip.layout.as_ref().expect("drawn").slots[0].close;
        let (x, y) = (
            close.x + close.width / 2.0 + 2.0,
            close.y + close.height / 2.0,
        );
        dotted.assert_pixel(x, y, theme.accent, "the accent dot");
        assert!(!strip.set_attention(TabId(99), true), "no such tab");
    }

    /// A badge of a solid square tinted `tint`, counting `count`.
    fn square_badge(tint: ThemeToken, count: u32) -> TabBadge {
        let svg = crate::render::image::Svg::parse(
            b"<svg xmlns='http://www.w3.org/2000/svg' width='8' height='8'>\
              <rect width='8' height='8'/></svg>",
        )
        .expect("an svg");
        TabBadge::new(AnyIcon::from(svg).tinted(tint), "Two shells running").with_count(count)
    }

    #[test]
    fn test_a_badge_shows_in_the_dot_s_place_under_the_accent_dot() {
        let theme = Theme::dark();
        let (mut strip, [a, _, _]) = strip();
        assert!(strip.set_badge(a, Some(square_badge(ThemeToken::Busy, 1))));
        let area = Rect::new(0.0, 0.0, 480.0, 80.0);
        let render = |strip: &mut TabStrip| {
            offscreen::render(480, 80, |frame| {
                strip.draw(frame, area, &theme);
            })
        };
        let Some(badged) = render(&mut strip) else {
            return;
        };
        let mark = strip.layout.as_ref().expect("drawn").slots[0].mark;
        let (x, y) = (mark.x + mark.width / 2.0, mark.y + mark.height / 2.0);
        badged.assert_pixel(x, y, theme.color(ThemeToken::Busy), "the badge's symbol");
        strip.set_attention(a, true);
        let Some(waiting) = render(&mut strip) else {
            return;
        };
        waiting.assert_pixel(x, y, theme.accent, "the accent dot over it");
        assert!(!strip.set_badge(TabId(99), None), "no such tab");
    }

    #[test]
    fn test_a_small_badge_keeps_its_symbol_off_its_square_s_edges() {
        let theme = Theme::dark();
        let (mut strip, [a, _, _]) = strip();
        strip.set_badge(a, Some(square_badge(ThemeToken::Busy, 1).small()));
        let area = Rect::new(0.0, 0.0, 480.0, 80.0);
        let Some(small) = offscreen::render(480, 80, |frame| {
            strip.draw(frame, area, &theme);
        }) else {
            return;
        };
        let mark = strip.layout.as_ref().expect("drawn").slots[0].mark;
        let (x, y) = (mark.x + mark.width / 2.0, mark.y + mark.height / 2.0);
        let symbol = theme.color(ThemeToken::Busy);
        small.assert_pixel(x, y, symbol, "its middle");
        let edge = small.pixel(mark.x + 1.0, y);
        assert_ne!(edge, symbol, "its square's edge left clear");
    }

    #[test]
    fn test_a_counted_badge_keeps_its_symbol_clear_of_the_count() {
        let theme = Theme::dark();
        let (mut strip, [a, _, _]) = strip();
        strip.set_badge(a, Some(square_badge(ThemeToken::Busy, 12)));
        let area = Rect::new(0.0, 0.0, 480.0, 80.0);
        let Some(counted) = offscreen::render(480, 80, |frame| {
            strip.draw(frame, area, &theme);
        }) else {
            return;
        };
        let mark = strip.layout.as_ref().expect("drawn").slots[0].mark;
        counted.assert_pixel(
            mark.x + 1.0,
            mark.y + 1.0,
            theme.color(ThemeToken::Busy),
            "the symbol at the top left",
        );
    }

    #[test]
    fn test_a_counted_spinner_writes_its_count_beside_it_in_its_color() {
        let theme = Theme::dark();
        let (mut strip, [a, _, _]) = strip();
        strip.set_badge(
            a,
            Some(TabBadge::spinner(ThemeToken::Busy, "two").with_count(2)),
        );
        let area = Rect::new(0.0, 0.0, 480.0, 40.0);
        let Some(counted) = offscreen::render(480, 40, |frame| {
            strip.draw(frame, area, &theme);
        }) else {
            return;
        };
        let slot = &strip.layout.as_ref().expect("drawn").slots[0];
        let mark = slot.mark;
        let middle = mark.x + mark.width / 2.0;
        // The count is the spinner's color, right of the middle: not in the
        // foreground, as a symbol's corner count is.
        let right = Rect::new(middle, mark.y, mark.x + mark.width - middle, mark.height);
        let busy = theme.color(ThemeToken::Busy);
        assert!(tinted(&counted, right, busy, &[theme.foreground]));
        assert!(
            !tinted(&counted, right, theme.foreground, &[busy]),
            "no corner count"
        );
    }

    #[test]
    fn test_a_spinner_s_counts_stand_a_little_below_its_lowest_dots() {
        let white = Rgb::new(0xff, 0xff, 0xff);
        let top = 10.0;
        let mut height = 0.0;
        let Some(drawn) = offscreen::render(120, 60, |frame| {
            let line = frame.cell_metrics();
            height = line.height;
            let font = Font::new(line.height * ROW_COUNT_SHARE / frame.scale_factor() as f32);
            let small = frame.cell_metrics_of(&font);
            // Every dot a spinner's frames light, so its lowest show.
            for glyph in spinner::FRAMES {
                let svg = spinner_frame(glyph).expect("a frame");
                let cell = Rect::new(10.0, top, line.width, line.height);
                frame.draw_tinted_svg(svg, cell, white);
            }
            frame.with_font(&font, |frame| {
                let y = count_top(line, small, top);
                frame.draw_plain_text("8", Point::new(60.0, y), white);
            });
        }) else {
            return;
        };
        let inked = |from: u32, to: u32| -> Vec<u32> {
            (0..60u32)
                .filter(|&y| (from..to).any(|x| drawn.pixel(x as f32, y as f32).r > 0x80))
                .collect()
        };
        let (spinner, count) = (inked(10, 50), inked(60, 100));
        let drop = (height * COUNT_DROP_SHARE).round() as u32;
        let (Some(spinner_top), Some(spinner_end)) = (spinner.first(), spinner.last()) else {
            panic!("no spinner drawn");
        };
        let (Some(count_top), Some(count_end)) = (count.first(), count.last()) else {
            panic!("no count drawn");
        };
        assert!(
            (spinner_end + 1..=spinner_end + drop + 1).contains(count_end),
            "the spinner ends at {spinner_end}, the count at {count_end}"
        );
        assert!(
            count_top >= &(spinner_top + 2),
            "the count, from {count_top}, is plainly shorter than the spinner, from {spinner_top}"
        );
    }

    /// Whether some pixel of `drawn` inside `rect` is plainly `color`:
    /// nearer it than to `others` and to the background, as a small digit's
    /// smoothed strokes are where they never reach it exactly.
    fn tinted(drawn: &offscreen::Snapshot, rect: Rect, color: Rgb, others: &[Rgb]) -> bool {
        let far = |a: Rgb, b: Rgb| {
            [(a.r, b.r), (a.g, b.g), (a.b, b.b)]
                .iter()
                .map(|(x, y)| (i32::from(*x) - i32::from(*y)).pow(2))
                .sum::<i32>()
        };
        let background = drawn.pixel(rect.x, rect.y);
        (rect.y as u32..(rect.y + rect.height) as u32).any(|y| {
            (rect.x as u32..(rect.x + rect.width) as u32).any(|x| {
                let pixel = drawn.pixel(x as f32, y as f32);
                let near = far(pixel, color);
                near < far(pixel, background) / 4
                    && others.iter().all(|other| near < far(pixel, *other))
            })
        })
    }

    /// A running spinner counting `helpers` in the subtasks color, then
    /// `shells` in the processes one.
    fn two_counts(helpers: u32, shells: u32) -> TabBadge {
        TabBadge::spinner(ThemeToken::Running, "running").with_counts([
            (helpers, ThemeToken::Subtasks),
            (shells, ThemeToken::Processes),
        ])
    }

    #[test]
    fn test_a_spinner_writes_each_count_in_its_color_and_leaves_out_none() {
        let theme = Theme::dark();
        let (mut strip, [a, b, _]) = strip();
        strip.set_badge(a, Some(two_counts(1, 2)));
        strip.set_badge(b, Some(two_counts(0, 3)));
        let area = Rect::new(0.0, 0.0, 480.0, 40.0);
        let Some(drawn) = offscreen::render(480, 40, |frame| {
            strip.draw(frame, area, &theme);
        }) else {
            return;
        };
        let slots = &strip.layout.as_ref().expect("drawn").slots;
        let subtasks = theme.color(ThemeToken::Subtasks);
        let processes = theme.color(ThemeToken::Processes);
        let running = theme.color(ThemeToken::Running);
        let others = [processes, running];
        assert!(
            tinted(&drawn, slots[0].mark, subtasks, &others),
            "the helpers' count"
        );
        assert!(tinted(
            &drawn,
            slots[0].mark,
            processes,
            &[subtasks, running]
        ));
        assert!(
            tinted(&drawn, slots[0].mark, running, &[subtasks, processes]),
            "the spinner"
        );
        assert!(
            !tinted(&drawn, slots[1].mark, subtasks, &others),
            "none left out"
        );
        assert!(
            slots[0].mark.width > slots[1].mark.width,
            "room made for both"
        );
    }

    #[test]
    fn test_screen_readers_hear_what_a_tab_s_badge_and_struck_title_mean() {
        let id = FocusId::new("tabs");
        let (mut strip, [a, b, _]) = strip();
        strip.set_badge(a, Some(square_badge(ThemeToken::Busy, 2)));
        for tab in [a, b] {
            strip.set_struck(tab, Some("Not on disk".to_string()));
        }
        let mut frame = offscreen::plain_frame(600, 100);
        strip.draw(
            &mut frame,
            Rect::new(0.0, 0.0, 600.0, 100.0),
            &Theme::dark(),
        );
        strip.access(&mut frame, id);
        let update = frame.access.tree_update("t");
        let said = |tab: TabId| find_node(&update, id.child(tab.0)).and_then(Node::description);
        assert_eq!(said(a), Some("Two shells running, Not on disk"));
        assert_eq!(said(b), Some("Not on disk"));
    }

    #[test]
    fn test_a_spinning_badge_turns_until_it_is_taken_away() {
        let mut window = crate::testing::TestWindow::new(600, 300);
        let (mut strip, [a, _, _]) = strip();
        let still = Some(square_badge(ThemeToken::Busy, 2));
        strip.set_badge(a, still);
        assert_eq!(
            strip.about_to_wait(&mut window.cx()),
            None,
            "a symbol is still"
        );
        let spinner = TabBadge::spinner(ThemeToken::Muted, "Two shells running").with_count(2);
        strip.set_badge(a, Some(spinner));
        assert!(strip.about_to_wait(&mut window.cx()).is_some(), "it turns");
        strip.set_badge(a, None);
        assert_eq!(strip.about_to_wait(&mut window.cx()), None);
    }

    #[test]
    fn test_a_strip_of_calm_spinners_alone_is_drawn_at_their_pace() {
        let mut window = crate::testing::TestWindow::new(600, 300);
        let (mut strip, [a, b, _]) = strip();
        let calm = TabBadge::spinner(ThemeToken::Running, "in the background").calm();
        strip.set_badge(a, Some(calm));
        let turn = strip.about_to_wait(&mut window.cx()).expect("it turns");
        assert!(turn > Instant::now() + spinner::FRAME, "the calm pace");
        strip.set_busy(b, true);
        let turn = strip.about_to_wait(&mut window.cx()).expect("it turns");
        assert!(
            turn <= Instant::now() + spinner::FRAME,
            "a busy one sets the pace"
        );
    }

    #[test]
    fn test_a_spinner_asks_for_its_next_turn_never_a_frame_at_once() {
        // Asked at once, each frame drawn would ask for the next straight
        // away: the window drawing hundreds a second for a spinner.
        let mut window = crate::testing::TestWindow::new(600, 300);
        let (mut strip, [a, _, _]) = strip();
        strip.set_busy(a, true);
        assert!(strip.about_to_wait(&mut window.cx()).is_some(), "it turns");
        assert!(!window.take_redraw(), "no frame asked at once");
    }

    #[test]
    fn test_a_busy_tab_keeps_the_loop_turning_until_its_work_ends() {
        let mut window = crate::testing::TestWindow::new(600, 300);
        let (mut strip, [a, b, _]) = strip();
        let mut wait = |strip: &mut TabStrip, reduced_motion: bool| {
            window.set_reduced_motion(reduced_motion);
            strip.about_to_wait(&mut window.cx())
        };
        assert_eq!(wait(&mut strip, false), None, "nothing busy");
        strip.set_busy(a, true);
        strip.set_busy(b, true);
        let turn = wait(&mut strip, false).expect("a spinner turns");
        assert!(turn <= Instant::now() + spinner::FRAME);
        strip.set_busy(a, false);
        assert!(wait(&mut strip, false).is_some(), "one still busy");
        assert_eq!(
            wait(&mut strip, true),
            None,
            "a still spinner needs no frames"
        );
        strip.set_busy(b, false);
        assert_eq!(wait(&mut strip, false), None);
    }

    #[test]
    fn test_the_new_tab_button_takes_its_name_from_the_theme_last_drawn_in() {
        let id = FocusId::new("tabs");
        let (mut strip, _) = strip();
        let theme = Theme {
            strings: Strings {
                new_tab: "Neuer Tab".into(),
                ..Strings::english()
            },
            ..Theme::dark()
        };
        let mut frame = offscreen::plain_frame(600, 100);
        strip.draw(&mut frame, Rect::new(0.0, 0.0, 600.0, 100.0), &theme);
        strip.access(&mut frame, id);
        let update = frame.access.tree_update("t");
        let button = find_node(&update, id.child(NEW_TAB_NODE)).expect("described");
        assert_eq!(button.label(), Some("Neuer Tab"));
    }

    #[test]
    fn test_a_strip_s_own_new_tab_label_outlasts_a_change_of_theme() {
        let id = FocusId::new("tabs");
        let (strip, _) = strip();
        let mut strip = strip.with_new_tab_label("Add View");
        let german = Theme {
            strings: Strings {
                new_tab: "Neuer Tab".into(),
                ..Strings::english()
            },
            ..Theme::dark()
        };
        for theme in [Theme::dark(), german] {
            let mut frame = offscreen::plain_frame(600, 100);
            strip.draw(&mut frame, Rect::new(0.0, 0.0, 600.0, 100.0), &theme);
            strip.access(&mut frame, id);
            let update = frame.access.tree_update("t");
            let button = find_node(&update, id.child(NEW_TAB_NODE)).expect("described");
            assert_eq!(button.label(), Some("Add View"));
        }
    }

    #[test]
    fn test_the_strip_describes_its_tabs_and_a_click_activates_one() {
        let id = FocusId::new("tabs");
        let (mut strip, [a, b, c]) = strip();
        let mut frame = offscreen::plain_frame(600, 100);
        strip.draw(
            &mut frame,
            Rect::new(0.0, 0.0, 600.0, 100.0),
            &Theme::dark(),
        );
        strip.access(&mut frame, id);
        let update = frame.access.tree_update("t");
        let node = |id| find_node(&update, id).expect("described");
        assert_eq!(node(id).role(), AccessRole::TabList);
        let tab_b = node(id.child(b.0));
        assert_eq!(
            (tab_b.role(), tab_b.label(), tab_b.is_selected()),
            (AccessRole::Tab, Some("b"), Some(false))
        );
        assert_eq!(node(id.child(c.0)).is_selected(), Some(true));
        assert_eq!(
            strip.access_action(id, AccessAction::Click(id.child(a.0))),
            TabStripResponse::Activated(a)
        );
        assert_eq!(strip.active(), Some(a));
        assert_eq!(
            strip.access_action(id, AccessAction::Click(id.child(NEW_TAB_NODE))),
            TabStripResponse::NewTab
        );
        assert_eq!(
            strip.access_action(id, AccessAction::Focus(id)),
            TabStripResponse::Ignored
        );
    }

    /// `strip` drawn across the top of a 600 by 300 window, returning its
    /// bar.
    fn drawn(strip: &mut TabStrip, window: &crate::testing::TestWindow) -> Rect {
        let mut frame = window.frame();
        let area = Rect::new(0.0, 0.0, 600.0, 300.0);
        strip.draw(&mut frame, area, &Theme::dark());
        strip.layout.as_ref().expect("drawn").bar
    }

    #[test]
    fn test_a_tab_dragged_off_the_strip_is_reported_with_where_it_was_dropped() {
        use crate::input::event::ButtonInput;
        let mut window = crate::testing::TestWindow::new(600, 300);
        let (mut strip, [a, _, _]) = strip();
        let bar = drawn(&mut strip, &window);
        let on_a = Point::new(bar.x + 10.0, bar.y + bar.height / 2.0);
        let below = Point::new(300.0, 200.0);
        window.feed(
            &mut strip,
            &Input::PointerButton(ButtonInput::press(PointerButton::Left, on_a)),
        );
        let moving = window.feed(&mut strip, &Input::PointerMoved(below));
        assert_eq!(
            moving,
            TabStripResponse::Dragging(TabDrag {
                position: below,
                tab: a
            })
        );
        let dropped = window.feed(
            &mut strip,
            &Input::PointerButton(ButtonInput::release(PointerButton::Left, below)),
        );
        assert_eq!(
            dropped,
            TabStripResponse::DroppedOutside(TabDrag {
                position: below,
                tab: a
            })
        );
        assert_eq!(
            strip.ids().next(),
            Some(a),
            "the app moves it, not the strip"
        );
    }

    #[test]
    fn test_another_strip_takes_a_dropped_tab_at_the_gap_under_the_pointer() {
        let window = crate::testing::TestWindow::new(600, 300);
        let (mut strip, [a, b, _]) = strip();
        let bar = drawn(&mut strip, &window);
        let middle = Point::new(bar.x + 1.0, bar.y + bar.height / 2.0);
        assert_eq!(strip.drop_index(middle), Some(0));
        assert_eq!(
            strip.drop_index(Point::new(10.0, 250.0)),
            None,
            "off the strip"
        );
        let moved = strip.insert(1, "moved");
        assert_eq!(strip.ids().collect::<Vec<_>>()[..2], [a, moved]);
        assert_eq!(strip.active(), Some(moved));
        assert_eq!(strip.title(moved), Some("moved"));
        let mut empty = TabStrip::new();
        drawn(&mut empty, &window);
        assert_eq!(
            empty.drop_index(middle),
            Some(0),
            "an empty strip takes it first"
        );
        strip.activate(b);
        assert!(strip.move_active(-5));
        assert_eq!(strip.ids().next(), Some(b), "held to the start");
        assert!(!strip.move_active(-1));
    }

    #[test]
    fn test_an_unclosable_tab_shows_no_close_and_a_middle_click_leaves_it_open() {
        use crate::input::event::ButtonInput;
        let mut window = crate::testing::TestWindow::new(600, 300);
        let (mut strip, [a, b, _]) = strip();
        strip = strip.with_close_buttons(TabClose::ActiveOrHovered);
        assert!(strip.set_closable(a, false));
        strip.activate(a);
        drawn(&mut strip, &window);
        let slots = &strip.layout.as_ref().expect("drawn").slots;
        let center = |rect: Rect| Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
        let (corner_a, corner_b) = (center(slots[0].close), center(slots[1].close));
        assert_eq!(strip.hit_test(corner_a), Some(TabStripHit::Tab(a)));
        assert_eq!(strip.hit_test(corner_b), Some(TabStripHit::Close(b)));
        let mut middle = |strip: &mut TabStrip, point| {
            window.feed(
                strip,
                &Input::PointerButton(ButtonInput::press(PointerButton::Middle, point)),
            );
            window.feed(
                strip,
                &Input::PointerButton(ButtonInput::release(PointerButton::Middle, point)),
            )
        };
        assert_ne!(middle(&mut strip, corner_a), TabStripResponse::Close(a));
        assert_eq!(middle(&mut strip, corner_b), TabStripResponse::Close(b));
    }

    #[test]
    fn test_clicking_prev_and_next_buttons_when_overflowing_switches_active_tab() {
        use crate::input::event::ButtonInput;
        let mut window = crate::testing::TestWindow::new(600, 300);
        let mut strip = TabStrip::new().with_min_tab_width(120.0);
        let a = strip.push("one");
        let _ = strip.push("two");
        let _ = strip.push("three");
        let _ = strip.push("four");
        let e = strip.push("five");
        let f = strip.push("six");
        strip.activate(a);
        drawn(&mut strip, &window);
        let center = |rect: Rect| Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0);
        let layout = strip.layout.as_ref().expect("drawn");
        assert_eq!(layout.prev_tab, None, "first tab is visible");
        let next = center(layout.next_tab.expect("next button"));
        let click = |window: &mut crate::testing::TestWindow, strip: &mut TabStrip, point| {
            window.feed(
                strip,
                &Input::PointerButton(ButtonInput::press(PointerButton::Left, point)),
            );
            window.feed(
                strip,
                &Input::PointerButton(ButtonInput::release(PointerButton::Left, point)),
            )
        };
        // Scroll to the end so the first tab is hidden and prev appears on the left.
        strip.activate(f);
        drawn(&mut strip, &window);
        let layout = strip.layout.as_ref().expect("drawn");
        let prev = layout.prev_tab.expect("prev button when first tab hidden");
        assert_eq!(prev.x, 0.0, "prev button sits at the leftmost edge");
        assert_eq!(
            click(&mut window, &mut strip, center(prev)),
            TabStripResponse::Activated(e)
        );
        assert_eq!(strip.active(), Some(e));
        // Still overflowing from the start when back at tab a.
        strip.activate(a);
        drawn(&mut strip, &window);
        let second = strip.ids().nth(1).expect("second");
        assert_eq!(
            click(&mut window, &mut strip, next),
            TabStripResponse::Activated(second)
        );
    }

    /// A strip of the tabs `one` to `six` drawn in `window`, too wide for
    /// it, the first active; and the tabs.
    fn overflowing(window: &crate::testing::TestWindow) -> (TabStrip, [TabId; 6]) {
        let mut strip = TabStrip::new()
            .with_min_tab_width(150.0)
            .with_tab_list_button(true);
        let ids = ["one", "two", "three", "four", "five", "six"].map(|title| strip.push(title));
        strip.activate(ids[0]);
        drawn(&mut strip, window);
        (strip, ids)
    }

    /// `strip` clicked at `point`, returning what the release answered.
    fn click(
        window: &mut crate::testing::TestWindow,
        strip: &mut TabStrip,
        point: Point,
    ) -> TabStripResponse {
        use crate::input::event::ButtonInput;
        let left = PointerButton::Left;
        let press = Input::PointerButton(ButtonInput::press(left, point));
        window.feed(strip, &press);
        let release = Input::PointerButton(ButtonInput::release(left, point));
        window.feed(strip, &release)
    }

    /// The middle of the drawn `strip`'s tab list button.
    fn list_button(strip: &TabStrip) -> Point {
        let layout = strip.layout.as_ref().expect("drawn");
        let rect = layout.tab_list.expect("the tabs overflow");
        Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0)
    }

    #[test]
    fn test_the_tab_list_reaches_a_tab_out_of_sight_and_brings_it_into_view() {
        let mut window = crate::testing::TestWindow::new(600, 300);
        let (mut strip, ids) = overflowing(&window);
        assert_eq!(strip.tab_rect(ids[5]), None, "out of sight");
        let button = list_button(&strip);
        assert_eq!(
            click(&mut window, &mut strip, button),
            TabStripResponse::Handled
        );
        assert!(strip.is_tab_list_open());
        drawn(&mut strip, &window);
        assert!(strip.tab_list_rect().is_some());
        // The active tab is highlighted, so one up wraps to the last.
        window.feed(&mut strip, &Input::Key(crate::parse_key("<up>").unwrap()));
        let chosen = window.feed(&mut strip, &Input::Key(crate::parse_key("RET").unwrap()));
        assert_eq!(chosen, TabStripResponse::Activated(ids[5]));
        assert!(!strip.is_tab_list_open());
        drawn(&mut strip, &window);
        assert_eq!(strip.active(), Some(ids[5]));
        assert!(strip.tab_rect(ids[5]).is_some(), "scrolled into view");
        assert_eq!(strip.tab_list_rect(), None);
    }

    #[test]
    fn test_an_overflowing_strip_has_no_tab_list_unless_the_app_asks_for_it() {
        let window = crate::testing::TestWindow::new(600, 300);
        let mut strip = TabStrip::new().with_min_tab_width(150.0);
        let ids = ["one", "two", "three", "four", "five", "six"].map(|title| strip.push(title));
        strip.activate(ids[0]);
        drawn(&mut strip, &window);
        assert_eq!(strip.tab_rect(ids[5]), None, "the tabs overflow");
        assert!(strip.layout.as_ref().expect("drawn").tab_list.is_none());
        assert!(!strip.open_tab_list(), "nor does a key open it");
    }

    #[test]
    fn test_choosing_the_active_tab_in_the_tab_list_activates_nothing() {
        let mut window = crate::testing::TestWindow::new(600, 300);
        let (mut strip, _) = overflowing(&window);
        assert!(strip.open_tab_list());
        let chosen = window.feed(&mut strip, &Input::Key(crate::parse_key("RET").unwrap()));
        assert_eq!(chosen, TabStripResponse::Handled);
        assert!(!strip.is_tab_list_open());
    }

    #[test]
    fn test_a_press_on_a_tab_under_the_open_tab_list_only_closes_it() {
        let mut window = crate::testing::TestWindow::new(600, 300);
        let (mut strip, ids) = overflowing(&window);
        strip.open_tab_list();
        drawn(&mut strip, &window);
        let second = strip.tab_rect(ids[1]).expect("in sight");
        let on_second = Point::new(second.x + 5.0, second.y + 5.0);
        click(&mut window, &mut strip, on_second);
        assert!(!strip.is_tab_list_open());
        assert_eq!(strip.active(), Some(ids[0]), "the press chose no tab");
        // And the button's own press closes the list rather than reopening it.
        strip.open_tab_list();
        drawn(&mut strip, &window);
        let button = list_button(&strip);
        click(&mut window, &mut strip, button);
        assert!(!strip.is_tab_list_open());
    }

    #[test]
    fn test_the_tab_list_closes_when_a_tab_closes_or_all_fit_or_the_window_is_left() {
        let mut window = crate::testing::TestWindow::new(600, 300);
        let (mut strip, ids) = overflowing(&window);
        strip.open_tab_list();
        strip.remove(ids[3]);
        assert!(!strip.is_tab_list_open(), "it would offer a closed tab");
        drawn(&mut strip, &window);
        strip.open_tab_list();
        assert_eq!(
            window.feed(&mut strip, &Input::FocusLost),
            TabStripResponse::Ignored,
            "left for the rest of the window"
        );
        assert!(!strip.is_tab_list_open());
        strip.open_tab_list();
        let mut wide = offscreen::plain_frame(2000, 300);
        let area = Rect::new(0.0, 0.0, 2000.0, 300.0);
        strip.draw(&mut wide, area, &Theme::dark());
        assert!(!strip.is_tab_list_open(), "its button is gone");
        assert!(!strip.open_tab_list(), "every tab shows");
    }

    #[test]
    fn test_screen_readers_open_the_tab_list_and_hear_which_tab_is_active() {
        let window = crate::testing::TestWindow::new(600, 300);
        let (mut strip, ids) = overflowing(&window);
        let id = FocusId::new("tabs");
        let list = id.child(TAB_LIST_NODE);
        let click =
            |strip: &mut TabStrip, target| strip.access_action(id, AccessAction::Click(target));
        assert_eq!(click(&mut strip, list), TabStripResponse::Handled);
        let mut frame = window.frame();
        strip.draw(
            &mut frame,
            Rect::new(0.0, 0.0, 600.0, 300.0),
            &Theme::dark(),
        );
        strip.access(&mut frame, id);
        let update = frame.access.tree_update("t");
        let button = find_node(&update, list).expect("described");
        assert_eq!(button.label(), Some("All Tabs"));
        assert_eq!(button.is_expanded(), Some(true));
        let menu = list.child(MENU_NODE);
        let toggled = |index: u64| {
            let item = find_node(&update, menu.child(index)).expect("an item for each tab");
            item.toggled()
        };
        assert_eq!(toggled(0), Some(accesskit::Toggled::True));
        assert_eq!(toggled(5), Some(accesskit::Toggled::False));
        assert_eq!(
            click(&mut strip, menu.child(5)),
            TabStripResponse::Activated(ids[5])
        );
        assert!(!strip.is_tab_list_open());
    }

    #[test]
    fn test_hovering_an_inactive_tabs_close_button_lights_it_over_the_tab_hover() {
        let theme = Theme::dark();
        let (mut strip, [a, b, _]) = strip();
        strip.activate(b);
        let area = Rect::new(0.0, 0.0, 480.0, 80.0);
        let render = |strip: &mut TabStrip| {
            offscreen::render(480, 80, |frame| {
                strip.draw(frame, area, &theme);
            })
        };
        if render(&mut strip).is_none() {
            return;
        }
        let close = strip.layout.as_ref().expect("drawn").slots[0].close;
        // Inside the close box, away from the cross strokes.
        let x = close.x + close.width / 2.0;
        let y = close.y + 2.0;
        strip.hovered = Some(TabStripHit::Close(a));
        strip.pointer = Some(Point::new(x, y));
        let Some(lit) = render(&mut strip) else {
            return;
        };
        let held = Interaction {
            holds_hover: true,
            ..Interaction::default()
        };
        let tab = theme.look(Role::Item, held, 1.0).over(theme.surface);
        let close = theme.look(Role::Quiet, pointed(), 1.0).over(tab);
        assert_ne!(close, tab);
        lit.assert_pixel(x, y, close, "the close button lit a step over its tab");
    }

    #[test]
    fn test_hovering_a_busy_tab_shifts_its_spinner_left_of_the_close_button() {
        let theme = Theme::dark();
        let (mut strip, [a, b, _]) = strip();
        strip.activate(b);
        strip.set_busy(a, true);
        let area = Rect::new(0.0, 0.0, 480.0, 80.0);
        let render = |strip: &mut TabStrip| {
            offscreen::render(480, 80, |frame| {
                strip.draw(frame, area, &theme);
            })
        };
        if render(&mut strip).is_none() {
            return;
        }
        let slot = strip.layout.as_ref().expect("drawn").slots[0].clone();
        let hover_point = Point::new(slot.close.x - 4.0, slot.close.y + slot.close.height / 2.0);
        strip.hovered = Some(TabStripHit::Tab(a));
        strip.pointer = Some(hover_point);
        let Some(hovered) = render(&mut strip) else {
            return;
        };
        let busy_color = theme.color(ThemeToken::Busy);
        let shifted = Rect::new(
            slot.close.x - slot.mark.width,
            slot.mark.y,
            slot.mark.width,
            slot.mark.height,
        );
        let has_pixel = |rect: Rect, target: Rgb| {
            let x0 = rect.x.floor().max(0.0) as u32;
            let x1 = (rect.x + rect.width).ceil().max(0.0) as u32;
            let y0 = rect.y.floor().max(0.0) as u32;
            let y1 = (rect.y + rect.height).ceil().max(0.0) as u32;
            (y0..y1).any(|py| {
                (x0..x1).any(|px| {
                    let got = hovered.pixel(px as f32, py as f32);
                    got.r.abs_diff(target.r) <= 12
                        && got.g.abs_diff(target.g) <= 12
                        && got.b.abs_diff(target.b) <= 12
                })
            })
        };
        // Where the spinner is set, not its pixels: its dots may be too fine
        // to reach its color.
        let mut frame = offscreen::plain_frame(480, 80);
        strip.draw(&mut frame, area, &theme);
        let spinner = frame
            .draw
            .pictures()
            .iter()
            .find(|picture| picture.tint == Some(busy_color))
            .expect("the spinner is drawn");
        let middle = spinner.rect.x + spinner.rect.width / 2.0;
        assert!(
            middle >= shifted.x && middle < slot.close.x,
            "the spinner at {middle} is left of the close button at {:?}",
            slot.close
        );
        assert!(
            has_pixel(slot.close, theme.foreground),
            "close button should still draw on hover"
        );
    }
}
