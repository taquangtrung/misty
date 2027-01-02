//! A [`Theme`]: the named colors widgets are drawn in (each
//! named by a [`ThemeToken`]), the [`Palette`] cell colors resolve
//! against, the [`SyntaxColors`] of highlighted source text, the
//! [`Shape`] of its boxes, the font its labels are set in
//! ([`LabelFont`]), and the words its widgets show ([`Strings`]). Two are
//! built in,
//! [`Theme::dark`] and [`Theme::light`]; with the `kdl` feature, a theme
//! file can lay its own colors and shape over either.

use std::f32::consts::SQRT_2;

use super::box_style::{Border, BoxStyle, Shadow};
use super::cell::CellColor;
use super::color::{Rgb, Rgba};
use super::direction::LayoutDirection;
use super::geometry::{Point, Rect};
use super::look::{Roles, StateLayers};
use super::motion::Motion;
use super::palette::{ANSI_COLORS, Palette};
use super::region::Region;
use super::scrollbar::ScrollbarShow;
use super::strings::Strings;
use super::syntax::SyntaxColors;

// ========================================================================
// Constants
// ========================================================================

/// The orange of the spinner of work left running in the background, in
/// the dark and the light theme.
const RUNNING_DARK: Rgb = Rgb::new(0xfa, 0xb3, 0x87);
const RUNNING_LIGHT: Rgb = Rgb::new(0xfe, 0x64, 0x0b);

/// The purple of processes a waiting worker left running, in the dark and
/// the light theme.
const PROCESSES_DARK: Rgb = Rgb::new(0xcb, 0xa6, 0xf7);
const PROCESSES_LIGHT: Rgb = Rgb::new(0x88, 0x39, 0xef);

/// The teal of helpers a waiting worker started, in the dark and the light
/// theme.
const SUBTASKS_DARK: Rgb = Rgb::new(0x94, 0xe2, 0xd5);
const SUBTASKS_LIGHT: Rgb = Rgb::new(0x17, 0x92, 0x99);

/// The green of a value that went up, in the dark and the light theme.
const RISE_DARK: Rgb = Rgb::new(0xa6, 0xe3, 0xa1);
const RISE_LIGHT: Rgb = Rgb::new(0x40, 0xa0, 0x2b);

/// The red of a value that went down, in the dark and the light theme.
const FALL_DARK: Rgb = Rgb::new(0xf3, 0x8b, 0xa8);
const FALL_LIGHT: Rgb = Rgb::new(0xd2, 0x0f, 0x39);

/// How many colors a theme has for telling series apart.
pub const SERIES_COLORS: usize = 8;

/// The series colors of the dark and the light theme: mauve, sky, peach,
/// pink, teal, blue, yellow, and lavender, leaving out the green and red
/// a rise and a fall are drawn in.
const SERIES_DARK: [Rgb; SERIES_COLORS] = [
    Rgb::new(0xcb, 0xa6, 0xf7),
    Rgb::new(0x89, 0xdc, 0xeb),
    Rgb::new(0xfa, 0xb3, 0x87),
    Rgb::new(0xf5, 0xc2, 0xe7),
    Rgb::new(0x94, 0xe2, 0xd5),
    Rgb::new(0x89, 0xb4, 0xfa),
    Rgb::new(0xf9, 0xe2, 0xaf),
    Rgb::new(0xb4, 0xbe, 0xfe),
];
const SERIES_LIGHT: [Rgb; SERIES_COLORS] = [
    Rgb::new(0x88, 0x39, 0xef),
    Rgb::new(0x04, 0xa5, 0xe5),
    Rgb::new(0xfe, 0x64, 0x0b),
    Rgb::new(0xea, 0x76, 0xcb),
    Rgb::new(0x17, 0x92, 0x99),
    Rgb::new(0x1e, 0x66, 0xf5),
    Rgb::new(0xdf, 0x8e, 0x1d),
    Rgb::new(0x72, 0x87, 0xfd),
];

/// The purple of the heading over a section of a list's rows, in the dark
/// and the light theme.
const SECTION_HEADING_DARK: Rgb = Rgb::new(0xc6, 0x78, 0xdd);
const SECTION_HEADING_LIGHT: Rgb = Rgb::new(0xa6, 0x26, 0xa4);

/// The dark theme's ANSI colors, normal then bright: black, red, green,
/// yellow, blue, magenta, cyan, white.
const DARK_ANSI: [Rgb; ANSI_COLORS] = [
    Rgb::new(0x45, 0x47, 0x5a),
    Rgb::new(0xf3, 0x8b, 0xa8),
    Rgb::new(0xa6, 0xe3, 0xa1),
    Rgb::new(0xf9, 0xe2, 0xaf),
    Rgb::new(0x89, 0xb4, 0xfa),
    Rgb::new(0xf5, 0xc2, 0xe7),
    Rgb::new(0x94, 0xe2, 0xd5),
    Rgb::new(0xba, 0xc2, 0xde),
    Rgb::new(0x58, 0x5b, 0x70),
    Rgb::new(0xf3, 0x8b, 0xa8),
    Rgb::new(0xa6, 0xe3, 0xa1),
    Rgb::new(0xf9, 0xe2, 0xaf),
    Rgb::new(0x89, 0xb4, 0xfa),
    Rgb::new(0xf5, 0xc2, 0xe7),
    Rgb::new(0x94, 0xe2, 0xd5),
    Rgb::new(0xa6, 0xad, 0xc8),
];

/// The light theme's ANSI colors, in the same order.
const LIGHT_ANSI: [Rgb; ANSI_COLORS] = [
    Rgb::new(0x5c, 0x5f, 0x77),
    Rgb::new(0xd2, 0x0f, 0x39),
    Rgb::new(0x40, 0xa0, 0x2b),
    Rgb::new(0xdf, 0x8e, 0x1d),
    Rgb::new(0x1e, 0x66, 0xf5),
    Rgb::new(0xea, 0x76, 0xcb),
    Rgb::new(0x17, 0x92, 0x99),
    Rgb::new(0xac, 0xb0, 0xbe),
    Rgb::new(0x6c, 0x6f, 0x85),
    Rgb::new(0xd2, 0x0f, 0x39),
    Rgb::new(0x40, 0xa0, 0x2b),
    Rgb::new(0xdf, 0x8e, 0x1d),
    Rgb::new(0x1e, 0x66, 0xf5),
    Rgb::new(0xea, 0x76, 0xcb),
    Rgb::new(0x17, 0x92, 0x99),
    Rgb::new(0xbc, 0xc0, 0xcc),
];

/// Where the bright ANSI colors start, after the normal ones.
const ANSI_BRIGHT: usize = 8;

/// Where white is among the normal, and among the bright, ANSI colors.
const ANSI_WHITE: usize = 7;

/// How far toward the background an unfocused view's selected row is
/// blended, where the theme names no color for it.
const INACTIVE_SHARE: f32 = 0.5;

/// How far toward the text color a spinner's accent is brightened, where
/// the theme names no color for it.
const BUSY_SHARE: f32 = 0.3;

/// The dark theme's background, shared by the theme and its palette.
const DARK_BACKGROUND: Rgb = Rgb::new(0x1e, 0x1e, 0x2e);

/// The dark theme's foreground, shared by the theme and its palette.
const DARK_FOREGROUND: Rgb = Rgb::new(0xcd, 0xd6, 0xf4);

/// The dark theme's cursor color, shared by the theme and its palette.
const DARK_CURSOR: Rgb = Rgb::new(0xf5, 0xe0, 0xdc);

/// The light theme's background, shared by the theme and its palette.
const LIGHT_BACKGROUND: Rgb = Rgb::new(0xef, 0xf1, 0xf5);

/// The light theme's foreground, shared by the theme and its palette.
const LIGHT_FOREGROUND: Rgb = Rgb::new(0x4c, 0x4f, 0x69);

/// The light theme's cursor color, shared by the theme and its palette.
const LIGHT_CURSOR: Rgb = Rgb::new(0xdc, 0x8a, 0x78);

/// The contrast a high contrast theme's text has on what it is drawn on:
/// WCAG's strictest level (AAA). A fill that keeps it under black or white
/// text stands out from the opposite background by 3, WCAG's level for the
/// parts of a control.
const HIGH_CONTRAST_TEXT: f32 = 7.0;

/// The contrast of its text that is also drawn on the selected row (muted
/// text, matched characters) from the background: enough to keep WCAG's
/// level for text (4.5) on that row.
const HIGH_CONTRAST_ROW_TEXT: f32 = 14.0;

/// How far toward the text color the line the cursor is on is, in a high
/// contrast theme.
const HIGH_CONTRAST_LINE_SHARE: f32 = 0.15;

/// How opaque the built-in themes' modal backdrop is, out of 255.
const BACKDROP_ALPHA: u8 = 140;

/// Font scale for popup, floating window, gallery, and dialog titles
/// relative to the base UI text size.
pub(crate) const POPUP_TITLE_SCALE: f32 = 1.0;

/// The one size text that labels rather than says something is set at, such
/// as a section's title, as a share of the text it stands beside.
pub(crate) const SMALL_TEXT_SCALE: f32 = 0.9;

/// The most room above and below a row of source code, in logical pixels.
const CODE_ROW_PADDING: u16 = 2;

/// Minimum vertical padding above and below a popup or floating header's
/// title, in logical pixels.
pub(crate) const POPUP_TITLE_PAD_Y: f32 = 6.0;

/// The blank space left of a popup or floating header's title, and at the
/// sides of a proportional picker's rows, in logical pixels.
pub(crate) const POPUP_TITLE_INSET_X: f32 = 10.0;

// ========================================================================
// Data Structures
// ========================================================================

/// What an app's widgets are drawn and worded with: its colors, the shape of
/// its boxes, its fonts, and the words misty's widgets show. Widget
/// code takes every color, box style, and built-in word from here,
/// never from a literal, so switching the theme restyles (or translates)
/// all of it. The default is [`Theme::dark`].
///
/// Fields are added to the theme as misty grows, so build one from a
/// built-in with struct-update syntax, changing only what the app sets:
/// `Theme { accent, ..Theme::dark() }`. A theme spelled out field by field
/// stops compiling when a field is added.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Theme {
    /// The color that marks focus and the active item.
    pub accent: Rgb,
    /// How opaque the backdrop dimming the app behind a modal (a dialog,
    /// the settings page, a centered quick pick) is, from 0 (clear) to 255
    /// (hiding the app); drawn in [`Theme::background`].
    pub backdrop_alpha: u8,
    /// The background of the content area: what a window is cleared to,
    /// what fields and the controls drawn on the accent sit on, and what a
    /// cell's [`CellColor::Default`] background means.
    pub background: Rgb,
    /// How opaque cells with the default background are drawn, 0
    /// (see-through) to 255 (solid): below 255 they let what is behind a
    /// transparent window show through, while cells with a background of
    /// their own stay solid.
    pub background_alpha: u8,
    /// Window borders and the lines between panes.
    pub border: Rgb,
    /// Whether a popup's header (a picker's, an action menu's, a floating
    /// panel's) is filled a little toward the border color. Off in the
    /// built-in themes: the header sits on the box's own color, a line under
    /// it. See [`fill_popup_header`](crate::widgets::fill_popup_header).
    pub filled_headers: bool,
    /// The font menus, buttons, and bars set their labels in: the cell
    /// grid's monospace font, or the proportional one.
    pub label_font: LabelFont,
    /// The fill of a push button at rest, enabled or not: a step off the
    /// surfaces buttons sit on ([`Theme::background`], [`Theme::raised`]),
    /// so a flat button still reads as a shape to press. The pointer over
    /// it tints it toward [`Theme::foreground`].
    pub control: Rgb,
    /// The color of the text cursor: a field's or an editor's caret, and a
    /// cell grid's cursor.
    pub cursor: Rgb,
    /// The background of the line the cursor is on, in an editor.
    pub cursor_line: Rgb,
    /// The color data is drawn in: a meter's fill, a chart's bars, a history
    /// line. Apart from [`Theme::accent`], which marks what is active, so a
    /// reading never looks selected.
    pub data: Rgb,
    /// The background of a control that destroys something, such as a
    /// window's close button, while the pointer is over it.
    pub danger: Rgb,
    /// How misty's controls and bars set the words they stress (a status toast, the
    /// mode badge, a dialog's or a popup's title, a menu heading, keycaps
    /// and key-hint headers): in bold, the built-in themes' choice, or at
    /// the regular weight, for an app drawn at one weight throughout.
    pub emphasis: Emphasis,
    /// Primary text and icons: labels, content, the active item's title,
    /// and what a cell's [`CellColor::Default`] foreground means.
    pub foreground: Rgb,
    /// The characters of a list's rows that match what was typed, in a
    /// picker or a completion list. The built-in themes make it
    /// [`Theme::accent`]; an app whose accent is too dark to read as text
    /// sets a lighter one.
    pub match_text: Rgb,
    /// How long the widgets' motions take: hover fades, caret blinks.
    pub motion: Motion,
    /// Secondary text: hints, inactive titles, disabled items.
    pub muted: Rgb,
    /// Text and icons drawn on the [`Theme::danger`] color, such as the
    /// cross on a hovered close button.
    pub on_danger: Rgb,
    /// The 256 colors a [`CellColor::Indexed`] names. The default
    /// foreground and background and the cursor are the theme's own
    /// [`Theme::foreground`], [`Theme::background`], and [`Theme::cursor`].
    pub palette: Palette,
    /// The background of a panel raised over the content: a menu, a popup,
    /// a completion list.
    pub raised: Rgb,
    /// A scrollbar's thumb.
    pub scrollbar: Rgb,
    /// A scrollbar's thumb under the pointer or being dragged.
    pub scrollbar_hover: Rgb,
    /// When scrollbars show: always (the default), only around scrolling,
    /// or never.
    pub scrollbar_show: ScrollbarShow,
    /// The background of the search match the cursor is on.
    pub search_current: Rgb,
    /// The background of the other search matches.
    pub search_match: Rgb,
    /// The heading over a section of a list's rows (a picker's Tabs and
    /// Files), told apart from the rows by its color: purple by default.
    pub section_heading: Rgb,
    /// The background of the selected row of a list: a menu, a picker, a
    /// completion list, a list view. The built-in themes make it
    /// [`Theme::selection`]; an app whose lists light their row apart from
    /// selected text (a deeper accent band, as code editors draw) sets its
    /// own.
    pub selected_row: Rgb,
    /// The outline of the selected item of a list of cards, or `None` for
    /// [`Theme::accent`].
    pub selected_border: Option<Rgb>,
    /// The background of the selected row of a list whose view does not
    /// have the keyboard (see [`Theme::unfocused`]), or `None` for
    /// [`Theme::selected_row`] blended halfway to [`Theme::background`].
    pub inactive_selected_row: Option<Rgb>,
    /// The background of selected content.
    pub selection: Rgb,
    /// How round boxes are, how thick their borders, and whether floating
    /// ones cast a shadow: [`Shape::GRID`] or [`Shape::MODERN`], or one of
    /// the app's own.
    pub shape: Shape,
    /// How much room misty's layouts leave around what they hold, such as
    /// a page's side margins: [`Spacing::STANDARD`], or the app's own to fit
    /// its pages to the rest of its window.
    pub spacing: Spacing,
    /// How the user's region writes dates and numbers and starts weeks:
    /// [`Region::ISO`] in the built-in themes.
    pub region: Region,
    /// Which side windows are read from: the left in the built-in themes.
    pub direction: LayoutDirection,
    /// The words misty's widgets show and tell screen readers (a title
    /// bar's button names, a tree's loading row), English in the built-in
    /// themes; set them to translate every widget.
    pub strings: Strings,
    /// The background of the bars around the content: title bar, tab strip,
    /// status bar.
    pub surface: Rgb,
    /// The spinner of work under way (a busy tab, an agent at work), or
    /// `None` for [`Theme::accent`] brightened toward [`Theme::foreground`],
    /// so it stands out from the accent's other marks.
    pub busy: Option<Rgb>,
    /// The spinner of work left running in the background while its owner
    /// waits (an agent's shells and subagents), told apart from
    /// [`Theme::busy`] at a glance: orange by default.
    pub running: Rgb,
    /// The count of processes a waiting worker left running (an agent's
    /// shells), after [`Theme::running`]'s spinner: purple by default.
    pub processes: Rgb,
    /// The count of helpers a waiting worker started (an agent's
    /// subagents), after [`Theme::running`]'s spinner and told apart from
    /// [`Theme::processes`]' count: teal by default.
    pub subtasks: Rgb,
    /// A value that went up (a price above its last close, a gain): green
    /// by default, apart from [`Theme::danger`] and [`Theme::running`],
    /// which say something else.
    pub rise: Rgb,
    /// A value that went down (a price below its last close, a loss): red
    /// by default.
    pub fall: Rgb,
    /// The colors that tell series apart where nothing else does (a chart
    /// comparing several prices, a legend's entries), in the order they
    /// are handed out; none is the rise's or the fall's.
    pub series: [Rgb; SERIES_COLORS],
    /// How each kind of control looks in each state: see
    /// [`Theme::look`](crate::Theme::look).
    pub roles: Roles,
    /// How strongly the pointer lights a control, laid over what is under
    /// it.
    pub states: StateLayers,
    /// The colors of highlighted source text, by highlight name.
    pub syntax: SyntaxColors,
    /// The mark of a warning, such as the bar on a warning toast.
    pub warning: Rgb,
}

/// A named color of a [`Theme`], for code that picks a color by role and
/// resolves it later, against whichever theme is current.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[non_exhaustive]
pub enum ThemeToken {
    /// [`Theme::accent`].
    Accent,
    /// [`Theme::background`].
    Background,
    /// [`Theme::border`].
    Border,
    /// [`Theme::control`].
    Control,
    /// [`Theme::cursor`].
    Cursor,
    /// [`Theme::cursor_line`].
    CursorLine,
    /// [`Theme::danger`].
    Danger,
    /// [`Theme::data`].
    Data,
    /// [`Theme::foreground`].
    Foreground,
    /// [`Theme::match_text`].
    MatchText,
    /// [`Theme::muted`].
    Muted,
    /// [`Theme::on_danger`].
    OnDanger,
    /// [`Theme::raised`].
    Raised,
    /// [`Theme::scrollbar`].
    Scrollbar,
    /// [`Theme::search_current`].
    SearchCurrent,
    /// [`Theme::search_match`].
    SearchMatch,
    /// [`Theme::section_heading`].
    SectionHeading,
    /// [`Theme::busy`], else the accent brightened.
    Busy,
    /// [`Theme::running`].
    Running,
    /// [`Theme::processes`].
    Processes,
    /// [`Theme::subtasks`].
    Subtasks,
    /// [`Theme::rise`].
    Rise,
    /// [`Theme::fall`].
    Fall,
    /// The `n`th of [`Theme::series`], from 0, starting over past the last.
    Series(u8),
    /// [`Theme::selected_row`].
    SelectedRow,
    /// [`Theme::selected_border`], else [`Theme::accent`].
    SelectedBorder,
    /// [`Theme::selection`].
    Selection,
    /// [`Theme::surface`].
    Surface,
    /// [`Theme::warning`].
    Warning,
}

/// The font a theme sets the labels of its controls and bars in: the title bar, tabs, the
/// status bar, and menu items and their keys. Content keeps its own font
/// either way: a terminal's cells, an editor's text, a table's data.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum LabelFont {
    /// The cell grid's monospace font, each character in its cells: the
    /// look of a terminal, which [`Theme::with_grid_look`] picks.
    Cells,
    /// The proportional font, each character as wide as its shape, as most
    /// desktop apps set their labels. The built-in themes' choice.
    #[default]
    Proportional,
}

/// How a theme sets the words misty's controls and bars stress. Content keeps its
/// own weights either way: a span the app made bold stays bold.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum Emphasis {
    /// In the font's bold weight. The built-in themes' choice.
    #[default]
    Bold,
    /// At the font's regular weight, as the rest of the labels: the
    /// stressed words stand out by their color alone.
    Regular,
}

/// The shape of a theme's boxes (popups, menus, dialogs, panels, fields),
/// in whole logical pixels: scaled to the display when drawn, so a theme
/// looks the same on every screen. [`Shape::MODERN`], the built-in themes'
/// shape, rounds boxes and lifts floating ones with a soft shadow;
/// [`Shape::GRID`] keeps them square and flat, as on a terminal's cell grid.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Shape {
    /// How thick box borders are; 0 for none.
    pub border_width: u16,
    /// The radius of the corners of controls and highlights inside boxes
    /// (buttons, fields, a selected row); 0 for square. Smaller than
    /// [`Shape::corner_radius`], so a highlight sits evenly inside its box.
    pub control_radius: u16,
    /// The radius of box corners; 0 for square.
    pub corner_radius: u16,
    /// How far a list's highlight (the selected or hovered row of a menu,
    /// a picker, a completion list) is drawn in from the row's sides, a
    /// pixel from its top and bottom too when there is any; 0 for a band
    /// across the whole row. See [`Shape::highlight_band`].
    pub highlight_inset: u16,
    /// The room above and below the text of each row of a menu, a picker,
    /// a completion list, an action menu, a list, a table, or a tree, on
    /// top of the row's own height; 0 for rows set close as on a cell grid.
    pub row_padding: u16,
    /// The shadow a floating box casts; `None` for none.
    pub shadow: Option<ShapeShadow>,
    /// The room between two filled tabs of a tab strip, each drawn as a pill
    /// that leaves half of it at either side; 0 for pills that meet. See
    /// [`Shape::tab_pill`].
    pub tab_gap: u16,
}

/// The shadow a floating box casts, in whole logical pixels.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ShapeShadow {
    /// How far the shadow fades out; see [`Shadow::blur`].
    pub blur: u16,
    /// The shadow's color at its darkest, blended by its alpha.
    pub color: Rgba,
    /// How far right of the box the shadow is moved; negative for left.
    pub offset_x: i16,
    /// How far below the box the shadow is moved; negative for above.
    pub offset_y: i16,
}

/// How much room misty's layouts leave around what they hold, in whole
/// logical pixels: pixels rather than lines or cells, so the room stays put
/// when the font changes and only the text inside grows.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Spacing {
    /// The room of a compact control and of a bar of them: a header's, a
    /// dense toolbar's.
    pub compact: ControlSpacing,
    /// The blank space at each side of a page's heading, content, and
    /// footer ([`page`](crate::view::page)), which a page's own
    /// [`Page::side_padding`](crate::view::Page::side_padding) overrides.
    pub page_inset: u16,
    /// The room of a regular control and of a bar of them: a form's, a
    /// dialog's, a toolbar's.
    pub regular: ControlSpacing,
}

/// The room of one size of control, in whole logical pixels: inside it
/// around its label, and inside a bar of them above and below.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ControlSpacing {
    /// The blank space at each side of a control's label (and icon).
    pub across: u16,
    /// The blank space above and below the controls in a bar of them, inside
    /// the bar's edges, so a control's fill and focus ring never touch them.
    pub bar_inset: u16,
    /// The blank space above and below a control's label.
    pub down: u16,
}

/// A size of control: what a button's [`compact`](crate::view::Button::compact)
/// chooses, and a bar of them takes.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum ControlSize {
    /// Tight, for a bar along a page or a pane: a header, a dense toolbar.
    Compact,
    /// The size of a form's and a dialog's controls.
    #[default]
    Regular,
}

// ========================================================================
// Theme Implementations
// ========================================================================

impl Theme {
    /// The built-in dark theme: light text on a deep blue-grey.
    pub fn dark() -> Self {
        Self {
            accent: Rgb::new(0x89, 0xb4, 0xfa),
            backdrop_alpha: BACKDROP_ALPHA,
            background: DARK_BACKGROUND,
            background_alpha: u8::MAX,
            border: Rgb::new(0x45, 0x47, 0x5a),
            control: Rgb::new(0x3a, 0x3c, 0x52),
            label_font: LabelFont::Proportional,
            cursor: DARK_CURSOR,
            cursor_line: Rgb::new(0x2a, 0x2b, 0x3c),
            danger: Rgb::new(0xd2, 0x0f, 0x39),
            data: Rgb::new(0xa6, 0xe3, 0xa1),
            emphasis: Emphasis::Bold,
            filled_headers: false,
            foreground: DARK_FOREGROUND,
            match_text: Rgb::new(0x89, 0xb4, 0xfa),
            motion: Motion::default(),
            muted: Rgb::new(0x6c, 0x70, 0x86),
            on_danger: Rgb::new(0xff, 0xff, 0xff),
            palette: Palette::new(DARK_ANSI),
            raised: Rgb::new(0x26, 0x26, 0x37),
            scrollbar: Rgb::new(0x45, 0x47, 0x5a),
            scrollbar_hover: Rgb::new(0x6c, 0x70, 0x86),
            scrollbar_show: ScrollbarShow::Always,
            search_current: Rgb::new(0xfa, 0xb3, 0x87),
            search_match: Rgb::new(0x57, 0x51, 0x3d),
            inactive_selected_row: None,
            selected_border: None,
            selected_row: Rgb::new(0x58, 0x5b, 0x70),
            selection: Rgb::new(0x58, 0x5b, 0x70),
            shape: Shape::MODERN,
            spacing: Spacing::STANDARD,
            region: Region::ISO,
            direction: LayoutDirection::LeftToRight,
            strings: Strings::english(),
            surface: Rgb::new(0x18, 0x18, 0x25),
            busy: None,
            running: RUNNING_DARK,
            processes: PROCESSES_DARK,
            section_heading: SECTION_HEADING_DARK,
            subtasks: SUBTASKS_DARK,
            rise: RISE_DARK,
            fall: FALL_DARK,
            series: SERIES_DARK,
            roles: Roles::STANDARD,
            states: StateLayers::DARK,
            syntax: dark_syntax(),
            warning: Rgb::new(0xf9, 0xe2, 0xaf),
        }
    }

    /// The built-in light theme: dark text on a pale grey.
    pub fn light() -> Self {
        Self {
            accent: Rgb::new(0x1e, 0x66, 0xf5),
            backdrop_alpha: BACKDROP_ALPHA,
            background: LIGHT_BACKGROUND,
            background_alpha: u8::MAX,
            border: Rgb::new(0xbc, 0xc0, 0xcc),
            control: Rgb::new(0xe6, 0xe9, 0xef),
            label_font: LabelFont::Proportional,
            cursor: LIGHT_CURSOR,
            cursor_line: Rgb::new(0xe6, 0xe9, 0xef),
            danger: Rgb::new(0xd2, 0x0f, 0x39),
            data: Rgb::new(0x40, 0xa0, 0x2b),
            emphasis: Emphasis::Bold,
            filled_headers: false,
            foreground: LIGHT_FOREGROUND,
            match_text: Rgb::new(0x1e, 0x66, 0xf5),
            motion: Motion::default(),
            muted: Rgb::new(0x8c, 0x8f, 0xa1),
            on_danger: Rgb::new(0xff, 0xff, 0xff),
            palette: Palette::new(LIGHT_ANSI),
            raised: Rgb::new(0xff, 0xff, 0xff),
            scrollbar: Rgb::new(0xbc, 0xc0, 0xcc),
            scrollbar_hover: Rgb::new(0x8c, 0x8f, 0xa1),
            scrollbar_show: ScrollbarShow::Always,
            search_current: Rgb::new(0xfe, 0x64, 0x0b),
            search_match: Rgb::new(0xf5, 0xe0, 0xb0),
            inactive_selected_row: None,
            selected_border: None,
            selected_row: Rgb::new(0xac, 0xb0, 0xbe),
            selection: Rgb::new(0xac, 0xb0, 0xbe),
            shape: Shape::MODERN,
            spacing: Spacing::STANDARD,
            region: Region::ISO,
            direction: LayoutDirection::LeftToRight,
            strings: Strings::english(),
            surface: Rgb::new(0xe6, 0xe9, 0xef),
            busy: None,
            running: RUNNING_LIGHT,
            processes: PROCESSES_LIGHT,
            section_heading: SECTION_HEADING_LIGHT,
            subtasks: SUBTASKS_LIGHT,
            rise: RISE_LIGHT,
            fall: FALL_LIGHT,
            series: SERIES_LIGHT,
            roles: Roles::STANDARD,
            states: StateLayers::LIGHT,
            syntax: light_syntax(),
            warning: Rgb::new(0xdf, 0x8e, 0x1d),
        }
    }

    /// This theme with the look of a terminal's cell grid: labels
    /// in the monospace cells ([`LabelFont::Cells`]) and square, flat
    /// boxes ([`Shape::GRID`]), its colors kept.
    pub fn with_grid_look(self) -> Self {
        Self {
            label_font: LabelFont::Cells,
            shape: Shape::GRID,
            ..self
        }
    }

    /// Whether it is a light theme: dark text on a light background.
    pub fn is_light(&self) -> bool {
        let black = Rgb::new(0, 0, 0);
        self.foreground.contrast(black) <= self.background.contrast(black)
    }

    /// This theme in high contrast, for a user who asked for it: text black
    /// on white, or white on black where the theme's text is the lighter;
    /// every other color kept, but moved toward the text color until it
    /// reads; and borders in the text color. Fonts, shape, and words stay
    /// the theme's. [`Appearance::theme`](crate::Appearance::theme) gives
    /// the built-in themes this way when the user asks for high contrast;
    /// an app with a theme of its own calls it where
    /// [`Appearance::high_contrast`](crate::Appearance::high_contrast) is
    /// set.
    pub fn with_high_contrast(self) -> Self {
        let (black, white) = (Rgb::new(0, 0, 0), Rgb::new(0xff, 0xff, 0xff));
        let (background, foreground) = match self.is_light() {
            true => (white, black),
            false => (black, white),
        };
        let text = |color: Rgb| color.standing_out(background, HIGH_CONTRAST_TEXT, foreground);
        let row_text =
            |color: Rgb| color.standing_out(background, HIGH_CONTRAST_ROW_TEXT, foreground);
        // A fill under text in the foreground.
        let fill = |color: Rgb| color.standing_out(foreground, HIGH_CONTRAST_TEXT, background);
        let control = fill(foreground);
        let selected = fill(self.accent);
        let mut palette = self.palette;
        for (index, color) in palette.colors.iter_mut().take(ANSI_COLORS).enumerate() {
            // Black and white, normal and bright, are backgrounds as often as
            // text: only the hues between are moved.
            if !matches!(index % ANSI_BRIGHT, 0 | ANSI_WHITE) {
                *color = text(*color);
            }
        }
        Self {
            accent: text(self.accent),
            background,
            background_alpha: u8::MAX,
            border: foreground,
            busy: self.busy.map(text),
            control,
            cursor: foreground,
            cursor_line: background.mix(foreground, HIGH_CONTRAST_LINE_SHARE),
            danger: text(self.danger),
            data: text(self.data),
            fall: text(self.fall),
            foreground,
            inactive_selected_row: None,
            match_text: row_text(self.match_text),
            muted: row_text(self.muted),
            on_danger: background,
            palette,
            processes: text(self.processes),
            raised: background,
            rise: text(self.rise),
            running: text(self.running),
            scrollbar: text(self.scrollbar),
            scrollbar_hover: foreground,
            search_current: text(self.search_current),
            search_match: fill(self.search_match),
            section_heading: text(self.section_heading),
            selected_border: None,
            selected_row: selected,
            selection: selected,
            series: self.series.map(text),
            subtasks: text(self.subtasks),
            surface: background,
            syntax: self.syntax.map(text),
            warning: text(self.warning),
            ..self
        }
    }

    /// This theme as a view without the keyboard is drawn in: its selected
    /// row in [`Theme::inactive_selected_row`] and its selected outline in
    /// [`Theme::border`], so the selection stays in sight but says the keys
    /// go elsewhere. Draw an unfocused view in it, and every list, table,
    /// tree, and card in the view that lights its selection with
    /// [`ThemeToken::SelectedRow`] and [`ThemeToken::SelectedBorder`]
    /// dims with it, with nothing of its own to do.
    pub fn unfocused(&self) -> Self {
        let inactive = self
            .inactive_selected_row
            .unwrap_or_else(|| self.selected_row.mix(self.background, INACTIVE_SHARE));
        Self {
            selected_border: Some(self.border),
            selected_row: inactive,
            ..self.clone()
        }
    }

    /// The color `token` names in this theme.
    pub fn color(&self, token: ThemeToken) -> Rgb {
        match token {
            ThemeToken::Accent => self.accent,
            ThemeToken::Background => self.background,
            ThemeToken::Border => self.border,
            ThemeToken::Control => self.control,
            ThemeToken::Cursor => self.cursor,
            ThemeToken::CursorLine => self.cursor_line,
            ThemeToken::Danger => self.danger,
            ThemeToken::Data => self.data,
            ThemeToken::Foreground => self.foreground,
            ThemeToken::MatchText => self.match_text,
            ThemeToken::Muted => self.muted,
            ThemeToken::OnDanger => self.on_danger,
            ThemeToken::Raised => self.raised,
            ThemeToken::Scrollbar => self.scrollbar,
            ThemeToken::SearchCurrent => self.search_current,
            ThemeToken::SearchMatch => self.search_match,
            ThemeToken::SectionHeading => self.section_heading,
            ThemeToken::Running => self.running,
            ThemeToken::Processes => self.processes,
            ThemeToken::Subtasks => self.subtasks,
            ThemeToken::Rise => self.rise,
            ThemeToken::Fall => self.fall,
            ThemeToken::Series(n) => self.series[usize::from(n) % SERIES_COLORS],
            ThemeToken::Busy => self
                .busy
                .unwrap_or_else(|| self.accent.mix(self.foreground, BUSY_SHARE)),
            ThemeToken::SelectedRow => self.selected_row,
            ThemeToken::SelectedBorder => self.selected_border.unwrap_or(self.accent),
            ThemeToken::Selection => self.selection,
            ThemeToken::Surface => self.surface,
            ThemeToken::Warning => self.warning,
        }
    }

    /// The cell color `color` used as a foreground: [`CellColor::Default`]
    /// is [`Theme::foreground`], an indexed color the palette's entry.
    pub fn foreground_of(&self, color: CellColor) -> Rgb {
        self.resolve(color, self.foreground)
    }

    /// The cell color `color` used as a background: [`CellColor::Default`]
    /// is [`Theme::background`], an indexed color the palette's entry.
    pub fn background_of(&self, color: CellColor) -> Rgb {
        self.resolve(color, self.background)
    }

    /// `color` with [`CellColor::Default`] meaning `default`.
    fn resolve(&self, color: CellColor, default: Rgb) -> Rgb {
        match color {
            CellColor::Default => default,
            CellColor::Indexed(index) => self.palette.indexed(index),
            CellColor::Rgb(rgb) => rgb,
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::dark()
    }
}

// ========================================================================
// ShapeShadow Implementations
// ========================================================================

impl ShapeShadow {
    /// A soft, translucent black shadow a little below the box: the one
    /// [`Shape::MODERN`] casts.
    pub const SOFT: Self = Self {
        blur: 12,
        color: Rgba::new(0, 0, 0, 0x59),
        offset_x: 0,
        offset_y: 4,
    };
}

// ========================================================================
// Shape Implementations
// ========================================================================

impl Shape {
    /// Square, flat boxes with a one-pixel border and no shadow: the look
    /// of a terminal's cell grid, which [`Theme::with_grid_look`] picks.
    pub const GRID: Self = Self {
        border_width: 1,
        control_radius: 0,
        corner_radius: 0,
        highlight_inset: 0,
        row_padding: 0,
        shadow: None,
        tab_gap: 0,
    };

    /// Boxes with softly rounded corners and a one-pixel border, controls
    /// and highlights rounded a little less, and menu rows given room to
    /// breathe; floating boxes cast a soft shadow below them. The built-in
    /// themes' shape.
    pub const MODERN: Self = Self {
        border_width: 1,
        control_radius: 4,
        corner_radius: 6,
        highlight_inset: 4,
        row_padding: 4,
        shadow: Some(ShapeShadow::SOFT),
        tab_gap: 2,
    };

    /// How thick box borders are on a display scaled by `scale_factor`, in
    /// physical pixels: whole pixels, and at least one when there is a
    /// border at all, so a thin border never vanishes.
    pub fn border(&self, scale_factor: f64) -> f32 {
        match self.border_width {
            0 => 0.0,
            width => (f32::from(width) * scale_factor as f32).round().max(1.0),
        }
    }

    /// The room above and below a row of source code (a picker's lines, an
    /// outline's entries, a completion's matches), in logical pixels: the
    /// row padding held to two pixels, so a list of code sits about as close
    /// as the editor's lines do.
    pub fn code_row_padding(&self) -> u16 {
        self.row_padding.min(CODE_ROW_PADDING)
    }

    /// How far inside a box's edge its content stays on a display scaled
    /// by `scale_factor`, in whole physical pixels: past the border, and far
    /// enough in that a square row of content (a highlighted item) keeps
    /// clear of the rounded corners. The border's width for square boxes.
    pub fn content_inset(&self, scale_factor: f64) -> f32 {
        let border = self.border(scale_factor);
        let radius = f32::from(self.corner_radius) * scale_factor as f32;
        // Inside the border the box is rounded by `radius - border`, about a
        // center `radius` in from both edges. A content corner `inset` in
        // from both edges touches that curve when
        // `(radius - inset) * SQRT_2 == radius - border`.
        let clear = radius - (radius - border).max(0.0) / SQRT_2;
        border.max(clear.ceil())
    }

    /// The style of a box resting in place, such as a panel or a field,
    /// filled with `fill` and lined with `border` (theme colors), on a
    /// display scaled by `scale_factor`.
    pub fn flat_box(&self, fill: Rgb, border: Rgb, scale_factor: f64) -> BoxStyle {
        let width = self.border(scale_factor);
        BoxStyle {
            border: (width > 0.0).then_some(Border {
                color: Rgba::from(border),
                width,
            }),
            corner_radius: f32::from(self.corner_radius) * scale_factor as f32,
            fill: Rgba::from(fill),
            shadow: None,
        }
    }

    /// The style of a control or highlight filled with `fill` (a theme
    /// color), such as a button or the selected row of a list, on a display
    /// scaled by `scale_factor`: rounded by [`Shape::control_radius`], with
    /// no border or shadow. A square one is a plain fill.
    pub fn highlight(&self, fill: Rgb, scale_factor: f64) -> BoxStyle {
        BoxStyle {
            border: None,
            corner_radius: f32::from(self.control_radius) * scale_factor as f32,
            fill: Rgba::from(fill),
            shadow: None,
        }
    }

    /// Where a list's highlight goes on `row`, on a display scaled by
    /// `scale_factor`: in from its sides by [`Shape::highlight_inset`] and a
    /// pixel from its top and bottom, or the whole row without an inset.
    /// Draw it with [`Shape::highlight`].
    pub fn highlight_band(&self, row: Rect, scale_factor: f64) -> Rect {
        if self.highlight_inset == 0 {
            return row;
        }
        let scale = scale_factor as f32;
        let side = (f32::from(self.highlight_inset) * scale).round();
        let edge = scale.round().max(1.0);
        Rect::new(
            row.x + side,
            row.y + edge,
            (row.width - 2.0 * side).max(0.0),
            (row.height - 2.0 * edge).max(0.0),
        )
    }

    /// Where a filled tab's pill goes in its `slot`, on a display scaled by
    /// `scale_factor`: in from its sides by half of [`Shape::tab_gap`], so
    /// two tabs side by side stand the gap apart, and a pixel from its top
    /// and bottom when there is a gap; the whole slot without one.
    pub fn tab_pill(&self, slot: Rect, scale_factor: f64) -> Rect {
        if self.tab_gap == 0 {
            return slot;
        }
        let scale = scale_factor as f32;
        let side = (f32::from(self.tab_gap) * scale / 2.0).round();
        let edge = scale.round().max(1.0);
        Rect::new(
            slot.x + side,
            slot.y + edge,
            (slot.width - 2.0 * side).max(0.0),
            (slot.height - 2.0 * edge).max(0.0),
        )
    }

    /// The style of a box floating over the content, such as a popup, a
    /// menu, or a dialog: [`Shape::flat_box`] with the shape's shadow.
    pub fn floating_box(&self, fill: Rgb, border: Rgb, scale_factor: f64) -> BoxStyle {
        let scale = scale_factor as f32;
        BoxStyle {
            shadow: self.shadow.map(|shadow| Shadow {
                blur: f32::from(shadow.blur) * scale,
                color: shadow.color,
                offset: Point::new(
                    f32::from(shadow.offset_x) * scale,
                    f32::from(shadow.offset_y) * scale,
                ),
            }),
            ..self.flat_box(fill, border, scale_factor)
        }
    }
}

// ========================================================================
// Spacing Implementations
// ========================================================================

impl Spacing {
    /// The room the built-in themes leave: about two text columns at each
    /// side of a page, a regular control's label a little more than half a
    /// column in from its sides, a compact one's closer.
    pub const STANDARD: Self = Self {
        compact: ControlSpacing {
            across: 5,
            bar_inset: 2,
            down: 2,
        },
        page_inset: 18,
        regular: ControlSpacing {
            across: 8,
            bar_inset: 4,
            down: 4,
        },
    };

    /// The room of controls of `size`.
    pub fn control(&self, size: ControlSize) -> ControlSpacing {
        match size {
            ControlSize::Compact => self.compact,
            ControlSize::Regular => self.regular,
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The dark theme's syntax colors: pastels on the deep background, plain
/// variables, comments a step brighter than muted text.
fn dark_syntax() -> SyntaxColors {
    syntax_colors(&[
        ("attribute", Rgb::new(0xf9, 0xe2, 0xaf)),
        ("boolean", Rgb::new(0xfa, 0xb3, 0x87)),
        ("comment", Rgb::new(0x7f, 0x84, 0x9c)),
        ("constant", Rgb::new(0xfa, 0xb3, 0x87)),
        ("constructor", Rgb::new(0x74, 0xc7, 0xec)),
        ("embedded", Rgb::new(0xf2, 0xcd, 0xcd)),
        ("escape", Rgb::new(0xf5, 0xc2, 0xe7)),
        ("function", Rgb::new(0x89, 0xb4, 0xfa)),
        ("function.builtin", Rgb::new(0x89, 0xdc, 0xeb)),
        ("function.macro", Rgb::new(0x94, 0xe2, 0xd5)),
        ("keyword", Rgb::new(0xcb, 0xa6, 0xf7)),
        ("label", Rgb::new(0x74, 0xc7, 0xec)),
        ("number", Rgb::new(0xfa, 0xb3, 0x87)),
        ("operator", Rgb::new(0x89, 0xdc, 0xeb)),
        ("property", Rgb::new(0xb4, 0xbe, 0xfe)),
        ("punctuation", Rgb::new(0x93, 0x99, 0xb2)),
        ("string", Rgb::new(0xa6, 0xe3, 0xa1)),
        ("string.escape", Rgb::new(0xf5, 0xc2, 0xe7)),
        ("string.special", Rgb::new(0xf5, 0xc2, 0xe7)),
        ("text.literal", Rgb::new(0xa6, 0xe3, 0xa1)),
        ("text.reference", Rgb::new(0xb4, 0xbe, 0xfe)),
        ("text.title", Rgb::new(0x89, 0xb4, 0xfa)),
        ("text.uri", Rgb::new(0xf5, 0xe0, 0xdc)),
        ("type", Rgb::new(0xf9, 0xe2, 0xaf)),
        ("variable.builtin", Rgb::new(0xf3, 0x8b, 0xa8)),
        ("variable.parameter", Rgb::new(0xeb, 0xa0, 0xac)),
    ])
}

/// The light theme's syntax colors: the same roles as the dark theme's,
/// deepened to read on the pale background.
fn light_syntax() -> SyntaxColors {
    syntax_colors(&[
        ("attribute", Rgb::new(0xdf, 0x8e, 0x1d)),
        ("boolean", Rgb::new(0xfe, 0x64, 0x0b)),
        ("comment", Rgb::new(0x7c, 0x7f, 0x93)),
        ("constant", Rgb::new(0xfe, 0x64, 0x0b)),
        ("constructor", Rgb::new(0x20, 0x9f, 0xb5)),
        ("embedded", Rgb::new(0xdd, 0x78, 0x78)),
        ("escape", Rgb::new(0xea, 0x76, 0xcb)),
        ("function", Rgb::new(0x1e, 0x66, 0xf5)),
        ("function.builtin", Rgb::new(0x04, 0xa5, 0xe5)),
        ("function.macro", Rgb::new(0x17, 0x92, 0x99)),
        ("keyword", Rgb::new(0x88, 0x39, 0xef)),
        ("label", Rgb::new(0x20, 0x9f, 0xb5)),
        ("number", Rgb::new(0xfe, 0x64, 0x0b)),
        ("operator", Rgb::new(0x04, 0xa5, 0xe5)),
        ("property", Rgb::new(0x72, 0x87, 0xfd)),
        ("punctuation", Rgb::new(0x7c, 0x7f, 0x93)),
        ("string", Rgb::new(0x40, 0xa0, 0x2b)),
        ("string.escape", Rgb::new(0xea, 0x76, 0xcb)),
        ("string.special", Rgb::new(0xea, 0x76, 0xcb)),
        ("text.literal", Rgb::new(0x40, 0xa0, 0x2b)),
        ("text.reference", Rgb::new(0x72, 0x87, 0xfd)),
        ("text.title", Rgb::new(0x1e, 0x66, 0xf5)),
        ("text.uri", Rgb::new(0xdc, 0x8a, 0x78)),
        ("type", Rgb::new(0xdf, 0x8e, 0x1d)),
        ("variable.builtin", Rgb::new(0xd2, 0x0f, 0x39)),
        ("variable.parameter", Rgb::new(0xe6, 0x45, 0x53)),
    ])
}

/// Syntax colors giving each name of `colors` its color.
fn syntax_colors(colors: &[(&str, Rgb)]) -> SyntaxColors {
    colors
        .iter()
        .fold(SyntaxColors::new(), |syntax, (name, color)| {
            syntax.with(*name, *color)
        })
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {

    #[test]
    fn test_series_colors_start_over_past_the_last_and_spare_rise_and_fall() {
        let theme = Theme::dark();
        assert_eq!(theme.color(ThemeToken::Series(1)), theme.series[1]);
        assert_eq!(
            theme.color(ThemeToken::Series(SERIES_COLORS as u8)),
            theme.series[0]
        );
        for theme in [Theme::dark(), Theme::light()] {
            assert!(!theme.series.contains(&theme.rise));
            assert!(!theme.series.contains(&theme.fall));
        }
    }

    #[test]
    fn test_an_unfocused_theme_dims_the_selection_and_keeps_the_rest() {
        let theme = Theme::dark();
        let unfocused = theme.unfocused();
        assert_eq!(theme.color(ThemeToken::SelectedBorder), theme.accent);
        assert_eq!(unfocused.color(ThemeToken::SelectedBorder), theme.border);
        assert_eq!(
            unfocused.color(ThemeToken::SelectedRow),
            theme.selected_row.mix(theme.background, INACTIVE_SHARE)
        );
        assert_eq!(unfocused.selection, theme.selection, "text selection kept");
        assert_eq!(unfocused.accent, theme.accent);
        let own = Theme {
            inactive_selected_row: Some(Rgb::new(1, 2, 3)),
            ..Theme::dark()
        };
        assert_eq!(
            own.unfocused().selected_row,
            Rgb::new(1, 2, 3),
            "the theme's own"
        );
    }

    use super::*;

    /// A rough brightness, enough to tell light from dark.
    fn brightness(color: Rgb) -> u32 {
        u32::from(color.r) + u32::from(color.g) + u32::from(color.b)
    }

    #[test]
    fn test_each_builtin_theme_puts_text_on_the_side_its_name_says() {
        let dark = Theme::dark();
        assert!(brightness(dark.foreground) > brightness(dark.background));
        let light = Theme::light();
        assert!(brightness(light.foreground) < brightness(light.background));
    }

    #[test]
    fn test_muted_text_sits_between_the_background_and_the_foreground() {
        for theme in [Theme::dark(), Theme::light()] {
            let [background, muted, foreground] =
                [theme.background, theme.muted, theme.foreground].map(brightness);
            assert!(
                background.min(foreground) < muted && muted < background.max(foreground),
                "{theme:?}"
            );
        }
    }

    #[test]
    fn test_high_contrast_reads_everywhere_and_keeps_the_side_and_the_look() {
        const TEXT_ON_ROW: f32 = 4.5;
        const PART: f32 = 2.9;
        for theme in [Theme::dark(), Theme::light()] {
            let high = Theme {
                accent: theme.background,
                ..theme.clone()
            }
            .with_high_contrast();
            assert_eq!(
                brightness(high.foreground) > brightness(high.background),
                brightness(theme.foreground) > brightness(theme.background)
            );
            let base = high.background;
            let mut texts = vec![
                high.accent,
                high.data,
                high.fall,
                high.match_text,
                high.muted,
                high.processes,
                high.rise,
                high.running,
                high.section_heading,
                high.subtasks,
                high.warning,
                high.palette.indexed(1),
            ];
            texts.extend(high.series);
            texts.extend(["comment", "string"].map(|name| high.syntax.color(name).unwrap()));
            for color in texts {
                assert!(color.contrast(base) >= HIGH_CONTRAST_TEXT, "{color:?}");
            }
            for fill in [high.control, high.selected_row, high.selection] {
                assert!(high.foreground.contrast(fill) >= HIGH_CONTRAST_TEXT);
                assert!(high.muted.contrast(fill) >= TEXT_ON_ROW, "{fill:?}");
                assert!(high.match_text.contrast(fill) >= TEXT_ON_ROW);
            }
            assert!(high.control.contrast(base) >= PART, "a button is seen");
            assert!(high.on_danger.contrast(high.danger) >= HIGH_CONTRAST_TEXT);
            assert_eq!(
                (high.shape, high.label_font),
                (theme.shape, theme.label_font)
            );
        }
        // The user's hue is kept where it can be.
        let high = Theme::dark().with_high_contrast();
        assert_eq!(high.accent, Theme::dark().accent, "it read already");
        assert!(high.selected_row.contrast(high.background) >= PART);
        assert!(high.selected_row.b > high.selected_row.r, "still blue");
    }

    #[test]
    fn test_default_cell_colors_follow_a_theme_changed_by_struct_update() {
        let (foreground, background) = (Rgb::new(1, 2, 3), Rgb::new(4, 5, 6));
        let theme = Theme {
            background,
            foreground,
            ..Theme::dark()
        };
        assert_eq!(theme.foreground_of(CellColor::Default), foreground);
        assert_eq!(theme.background_of(CellColor::Default), background);
        let exact = Rgb::new(9, 8, 7);
        assert_eq!(theme.foreground_of(CellColor::Rgb(exact)), exact);
        assert_eq!(
            theme.background_of(CellColor::Indexed(15)),
            theme.palette.indexed(15)
        );
    }

    #[test]
    fn test_the_builtin_themes_are_modern_and_the_grid_look_is_opt_in() {
        for theme in [Theme::dark(), Theme::light()] {
            assert_eq!(theme.shape, Shape::MODERN);
            assert_eq!(theme.label_font, LabelFont::Proportional);
            let grid = theme.clone().with_grid_look();
            assert_eq!(grid.shape, Shape::GRID);
            assert_eq!(grid.label_font, LabelFont::Cells);
            assert_eq!(grid.background, theme.background, "colors kept");
        }
    }

    #[test]
    fn test_a_highlight_band_is_inset_by_the_shape_and_scaled_or_the_whole_row() {
        let row = Rect::new(10.0, 20.0, 200.0, 30.0);
        assert_eq!(Shape::GRID.highlight_band(row, 2.0), row);
        assert_eq!(
            Shape::MODERN.highlight_band(row, 1.0),
            Rect::new(14.0, 21.0, 192.0, 28.0)
        );
        assert_eq!(
            Shape::MODERN.highlight_band(row, 2.0),
            Rect::new(18.0, 22.0, 184.0, 26.0),
            "8 pixels in and 2 off the edges at twice the scale"
        );
    }

    #[test]
    fn test_two_tabs_side_by_side_stand_the_shape_s_tab_gap_apart() {
        let (a, b) = (
            Rect::new(0.0, 0.0, 100.0, 30.0),
            Rect::new(100.0, 0.0, 100.0, 30.0),
        );
        let gap = |shape: Shape, scale: f64| {
            let (left, right) = (shape.tab_pill(a, scale), shape.tab_pill(b, scale));
            right.x - (left.x + left.width)
        };
        assert_eq!(gap(Shape::MODERN, 1.0), f32::from(Shape::MODERN.tab_gap));
        assert_eq!(
            gap(Shape::MODERN, 2.0),
            2.0 * f32::from(Shape::MODERN.tab_gap)
        );
        assert!(
            gap(Shape::MODERN, 1.0) < 2.0 * f32::from(Shape::MODERN.highlight_inset),
            "a tab is not a list row"
        );
        assert_eq!(Shape::GRID.tab_pill(a, 1.0), a, "a gap of 0 meets");
    }

    #[test]
    fn test_a_grid_box_is_square_and_flat_even_floating() {
        let theme = Theme::dark();
        let style = Shape::GRID.floating_box(theme.surface, theme.border, 1.0);
        assert_eq!(style.corner_radius, 0.0);
        assert_eq!(style.shadow, None);
        assert_eq!(style.border.map(|border| border.width), Some(1.0));
    }

    #[test]
    fn test_a_modern_box_scales_with_the_display_and_floats_on_a_shadow() {
        let theme = Theme::dark();
        let flat = Shape::MODERN.flat_box(theme.surface, theme.border, 2.0);
        assert_eq!(flat.corner_radius, 12.0, "6 logical pixels at 2x");
        assert_eq!(flat.shadow, None, "a resting box casts none");
        let floating = Shape::MODERN.floating_box(theme.surface, theme.border, 2.0);
        let shadow = floating.shadow.expect("a floating box casts one");
        assert_eq!(shadow.blur, 24.0);
        assert_eq!(shadow.offset, Point::new(0.0, 8.0));
        assert_eq!(floating.fill, Rgba::from(theme.surface));
    }

    #[test]
    fn test_a_thin_border_stays_a_whole_pixel_and_none_stays_none() {
        assert_eq!(Shape::GRID.border(0.5), 1.0, "never thinner than a pixel");
        assert_eq!(Shape::GRID.border(1.5), 2.0, "rounded to a whole pixel");
        let borderless = Shape {
            border_width: 0,
            ..Shape::MODERN
        };
        assert_eq!(borderless.border(2.0), 0.0);
        let theme = Theme::dark();
        assert_eq!(
            borderless.flat_box(theme.surface, theme.border, 2.0).border,
            None
        );
    }

    #[test]
    fn test_content_clears_the_border_and_the_rounded_corners() {
        assert_eq!(Shape::GRID.content_inset(1.0), 1.0, "just the border");
        assert_eq!(Shape::GRID.content_inset(2.0), 2.0);
        // 6 - 5 / sqrt(2) is about 2.46: three pixels keep a square row's
        // corner inside the curve.
        assert_eq!(Shape::MODERN.content_inset(1.0), 3.0);
        assert_eq!(Shape::MODERN.content_inset(2.0), 5.0, "12 - 10 / sqrt(2)");
    }

    #[test]
    fn test_a_highlight_is_rounded_less_than_its_box_and_plain_on_the_grid() {
        let theme = Theme::dark();
        let grid = Shape::GRID.highlight(theme.selection, 2.0);
        assert_eq!(grid.corner_radius, 0.0);
        assert_eq!((grid.border, grid.shadow), (None, None), "a plain fill");
        let modern = Shape::MODERN.highlight(theme.selection, 2.0);
        assert_eq!(modern.corner_radius, 8.0, "4 logical pixels at 2x");
        assert!(
            modern.corner_radius
                < Shape::MODERN
                    .flat_box(theme.surface, theme.border, 2.0)
                    .corner_radius
        );
        assert_eq!(modern.fill, Rgba::from(theme.selection));
    }
}
