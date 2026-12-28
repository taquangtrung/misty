//! [`Picker`]: the view of a [`PickerSession`], the one popup every
//! type-to-filter list is drawn as (a command palette, quick open, a
//! project search). It shows a heading with the count, the query line, the
//! rows on screen (a label with its description after it, a detail on a
//! second line, a hint at the right, an icon before it, the letters the
//! query matched lit), a line naming the keys the picker offers now, the
//! selected row's action menu while it is open, and a side panel of the
//! text the app previews. [`command_palette`] is the picker over a
//! [`CommandRegistry`].
//!
//! The app holds at most one picker, so two never show at once. It feeds
//! the view every input with its [`Widget::handle`](crate::Widget::handle):
//! a key one of the [`PickerAct`]s does by default is that act (an app
//! with a keymap of its own turns the defaults off with
//! [`Picker::without_default_keys`] and calls [`Picker::act`]), and
//! any other key goes to the query, which filters as it is typed. A click
//! on a row runs its first action, a click on a row's button runs that
//! button's, and a click outside the picker closes it. The app calls its
//! [`Widget::about_to_wait`](crate::Widget::about_to_wait) from
//! [`Application::about_to_wait`](crate::Application::about_to_wait) to
//! take in the rows the source and the matcher sent, then carries out
//! what [`Picker::take_tick`] hands back.
//!
//! The picker is always the same size, centered near the top of the
//! window over a dimmed backdrop, so filtering never reflows it. One made
//! [`Picker::with_anchor`] is a menu instead, filtered as it is typed:
//! hung under a rect (a row, the cursor's cell) or above it where there is
//! no room below, as tall as its rows need, with no backdrop.

use std::collections::HashMap;
use std::time::Instant;

use accesskit::{Action, Node, Role};

use super::super::super::app::access::AccessAction;
use super::super::super::app::context::EventCx;
use super::super::super::app::control::MeasureCx;
use super::super::super::app::focus::FocusId;
use super::super::super::app::frame::Frame;
use super::super::super::app::widget::{Response, Widget};
use super::super::super::base::clock;
use super::super::super::base::color::{Rgb, Rgba};
use super::super::super::base::geometry::{Point, Rect};
use super::super::super::base::key::{Key, parse_key};
use super::super::super::base::look::{Interaction, Role as LookRole};
use super::super::super::base::spinner;
use super::super::super::base::styled::{Span, StyledText, TextColor, TextSize};
use super::super::super::base::text;
use super::super::super::base::theme::{LabelFont, POPUP_TITLE_SCALE, Theme, ThemeToken};
use super::super::super::input::event::{Input, PointerButton, WheelDelta, wheel_lines};
use super::super::super::platform::waker::Waker;
use super::super::super::render::icon::logical;
use super::super::super::render::image::IconSet;
use super::super::super::render::layout::{Extent, Length, TextUnit};
use super::super::super::render::paragraph::Paragraph;
use super::super::command::CommandRegistry;
use super::super::label::{
    draw_styled_label, draw_styled_label_in, label_space, styled_label_width, styled_label_width_in,
};
use super::super::popup::{
    FIELD_TOP, Popup, PopupSide, draw_backdrop, field_gap, popup_title_inset,
};
use super::super::popup_frame::{
    FrameHeader, FrameParts, PopupFrame, PopupPlacement, WINDOW_POPUP_ROWS,
    WINDOW_POPUP_WIDTH_SPACES, draw_frame_header, frame_header_height, frame_title,
};
use super::super::text_field::{
    PLACEHOLDER_INDENT_SPACES, TextFieldResponse, draw_frame, framed_height,
};
use super::super::tooltip::Tooltip;
use super::{
    ActionId, Field, FixedSource, MenuView, PickerAct, PickerMemory, PickerSession, PreviewKind,
    PreviewUpdate, Reply, Row, RowKey, SavedLines, SessionView, Tick, ViewRow,
};

// ========================================================================
// Constants
// ========================================================================

/// How many lines of rows the picker shows unless told otherwise
/// ([`Picker::with_rows`]); at most this many for one hung from an anchor.
const VISIBLE_LINES: usize = WINDOW_POPUP_ROWS;

/// How wide the list is unless told otherwise ([`Picker::with_width`]), in
/// text units.
const WIDTH_SPACES: f32 = WINDOW_POPUP_WIDTH_SPACES;

/// How wide the side panel is beside the list, in cells, since it previews
/// code on the grid, and how many lines it takes under the list where the
/// window has no room beside it.
const PANEL_COLS: usize = 60;
const PANEL_LINES: usize = 10;

/// The narrowest and the widest the action menu is, in text units.
const MENU_MIN_WIDTH_SPACES: f32 = 28.0;
const MENU_WIDTH_SPACES: f32 = 40.0;

/// The fewest lines of rows a picker resized by the user keeps.
const MIN_LINES: usize = 3;

/// The narrowest a picker resized by the user gets, in cells.
const MIN_COLS: usize = 20;

/// The room between a label and its hint, its columns, or a spinner, and
/// between columns: in cells for rows on the cell grid, in logical pixels
/// for proportional rows.
const GAP_CELLS: f32 = 2.0;
const GAP: f32 = 16.0;

/// What stands between a label and its description.
const DESCRIPTION_GAP: &str = " ";

/// The most of a row's width its label or any one column takes, so a long
/// one cannot push the rest out of sight.
const COLUMN_SHARE: f32 = 0.4;

/// The cells a row's button takes on the cell grid; a proportional row's
/// is a line wide.
const BUTTON_CELLS: f32 = 2.0;

/// The room between a row's icon and its label: in cells for rows on the
/// cell grid, in logical pixels for proportional rows.
const ICON_GAP_CELLS: f32 = 0.6;
const ICON_GAP: f32 = 6.0;

/// The share of a line's height an icon is tall.
const ICON_SHARE: f32 = 0.85;

/// How large a row's detail is drawn, as a share of its label's size: a
/// line under the label, set smaller as it says less.
const DETAIL_SCALE: f32 = 0.85;

/// What precedes the query.
const PROMPT: &str = "> ";

/// What stands between two of the hints line's keys.
const HINT_SEPARATOR: &str = " · ";

/// The thickness of the lines between the picker's parts, in logical
/// pixels.
const SEPARATOR_STROKE: f32 = 1.0;

/// Extra room above a later section's heading in the rows list, in logical
/// pixels.
const SECTION_TOP_GAP: f32 = 4.0;

/// The color matched characters are drawn in: not the selection color, so
/// they stay visible on the selected row.
const MATCH_COLOR: TextColor = TextColor::Token(ThemeToken::MatchText);

/// The color of the prompt before the query.
const PROMPT_COLOR: TextColor = TextColor::Token(ThemeToken::Accent);

/// The color labels are drawn in.
const LABEL_COLOR: TextColor = TextColor::Token(ThemeToken::Foreground);

/// The color of a section's heading among the rows.
const SECTION_COLOR: TextColor = TextColor::Token(ThemeToken::SectionHeading);

/// The color the heading, the count, descriptions, details, and hints are
/// drawn in.
const QUIET_COLOR: TextColor = TextColor::Token(ThemeToken::Muted);

/// The color a source's failure is said in.
const ERROR_COLOR: TextColor = TextColor::Token(ThemeToken::Danger);

/// The child number of the rows' list under the picker's node.
const ROWS_NODE: u64 = 0;

/// The child number of the header's close button under the picker's node.
const CLOSE_NODE: u64 = 1;

/// The child number of the query's field under the picker's node.
const QUERY_NODE: u64 = 2;

// ========================================================================
// Data Structures
// ========================================================================

/// The view of a picker session over rows doing `O`s and previewing as
/// `P`s. It keeps the session, the panel's text, and where the last frame
/// drew each part, which its pointer handling uses.
pub struct Picker<O, P = ()> {
    /// The rect the picker hangs from as a menu, or `None` for one placed
    /// as [`Picker::set_placement`] says.
    anchor: Option<Rect>,
    /// What screen readers name the close button, from the theme's words
    /// when last drawn.
    close_label: String,
    /// Whether keys a picker act does by default are those acts.
    default_keys: bool,
    /// The colors each row's description is drawn in, as runs of
    /// `(characters, color)`, by row.
    description_colors: HashMap<RowKey, Vec<(usize, Rgb)>>,
    /// The drag moving or resizing the picker, while the button is held.
    grab: Option<Grab>,
    /// The key the hints line names for an act, by act, where the app's
    /// keymap binds it to another than its default.
    hint_keys: HashMap<PickerAct, String>,
    /// The index on screen of the row under the pointer.
    hovered: Option<usize>,
    /// Whether the pointer is over the header's close button.
    hovered_close: bool,
    /// Whether a row has shown an icon, so their column stays for the rest
    /// of the session whatever the query leaves.
    icons_seen: bool,
    /// When the busy rows' spinners started turning, or `None` while no
    /// row shown is busy.
    spinner_epoch: Option<Instant>,
    /// The icons rows and buttons name.
    icons: IconSet,
    /// Where the parts were last drawn, or `None` before the first frame.
    layout: Option<PickLayout>,
    /// How far the user moved the picker from its place.
    offset: Point,
    /// Where the pointer is over the picker, or `None` off it.
    pointer: Option<Point>,
    /// The text the side panel shows: the selected row's preview, as the
    /// app read it.
    panel: Vec<StyledText>,
    /// What the ticks since the app last took it handed back, for the app
    /// to carry out; `None` when none handed back anything.
    pending: Option<PickerTick<O, P>>,
    /// The lines of rows the list showed when it was last drawn, which
    /// the selection moves and pages by.
    lines: usize,
    /// The session.
    picker: PickerSession<O, P>,
    /// Where the picker goes in the window.
    placement: PickerPlacement,
    /// How the query line is drawn.
    query_style: QueryStyle,
    /// How many lines of rows it shows, as the app asked.
    rows: usize,
    /// How wide its list is, as the app asked.
    width: Extent,
    /// The shares of the window's width and height a picker placed in the
    /// window takes, or `None` for the size its rows need.
    window_share: Option<(f32, f32)>,
    /// The size the user gave the picker, `(width, height)`, or `None` for
    /// the size it takes.
    size: Option<(f32, f32)>,
    /// What the button under the pointer does, once it has rested there.
    tooltip: Tooltip,
}

/// How a [`Picker`] draws its query line.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum QueryStyle {
    /// After a `> ` prompt on a plain line on the cell grid, as a
    /// terminal's picker reads.
    Prompt,
    /// In a box a line and a half tall, lined with the accent and set a
    /// little in from the picker, as a desktop app's search field is, in
    /// the frame's label font. The default.
    #[default]
    Field,
}

/// What a [`Picker`]'s ticks took in for the app to carry out, handed
/// over by [`Picker::take_tick`]: at least one of the three is set.
#[derive(Debug)]
#[non_exhaustive]
pub struct PickerTick<O, P = ()> {
    /// What saving the rows came to, where the source saves them its own
    /// way, or what an `Enter` held for the query's rows ran once they
    /// came: carry it out and close the picker.
    pub outcome: Option<O>,
    /// What to preview, when the selection came to rest on another row:
    /// read it and show it with [`Picker::set_panel`].
    pub preview: Option<PreviewUpdate<P>>,
    /// The rows saved as lines of text, where the source saves them no way
    /// of its own: keep them as the app keeps text, and close the picker.
    pub saved: Option<SavedLines>,
}

/// Where a [`Picker`] goes in the window: where any popup goes.
pub type PickerPlacement = PopupPlacement;

/// A drag of the picker under way.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Grab {
    /// Moving it by its heading: where the drag began, and the offset then.
    Move {
        /// The offset when the drag began.
        offset: Point,
        /// Where the pointer was pressed.
        origin: Point,
    },
    /// Resizing it by its grip: where the drag began, and the size then.
    Resize {
        /// Where the pointer was pressed.
        origin: Point,
        /// The size when the drag began.
        size: (f32, f32),
    },
}

/// A row's button as drawn: where, the row on screen it is on, its
/// action, and what it is called.
type DrawnButton = (Rect, usize, ActionId, String);

/// Where a picker's parts were drawn.
#[derive(Clone, Debug, Default, PartialEq)]
struct PickLayout {
    /// Each button drawn.
    buttons: Vec<DrawnButton>,
    /// The header's close button, for a placed picker.
    close: Option<Rect>,
    /// The action menu's box, while it is open.
    menu: Option<Rect>,
    /// The action menu's entries, top to bottom.
    menu_rows: Vec<Rect>,
    /// The resize grip, for a picker the user may resize.
    grip: Option<Rect>,
    /// The heading's strip, which moves a placed picker.
    heading: Rect,
    /// The height of a line of text, as last drawn.
    line: f32,
    /// The whole box.
    popup: Rect,
    /// The rows on screen, top to bottom, each its lines.
    rows: Vec<Rect>,
    /// The display's scale factor, as last drawn.
    scale_factor: f64,
}

/// The keys the hints line names: the defaults when the picker answers
/// them, and those the app named.
#[derive(Clone, Copy, Debug)]
struct HintKeys<'a> {
    /// Whether the acts' default keys are the picker's.
    defaults: bool,
    /// The keys the app named, by act.
    named: &'a HashMap<PickerAct, String>,
}

/// Where the parts of a picker go, before they are drawn.
#[derive(Clone, Copy, Debug)]
struct Geometry {
    /// The list's column of text, heading to hints line.
    list: Rect,
    /// The side panel's text, when it is shown.
    panel: Option<Rect>,
    /// Whether the panel is beside the list rather than under it.
    panel_beside: bool,
    /// The whole box.
    popup: Rect,
    /// How tall each row is.
    row_height: f32,
    /// The rows the list shows.
    rows: usize,
}

// ========================================================================
// Picker Implementations
// ========================================================================

impl<O, P> Picker<O, P> {
    /// The view of `picker`, centered near the top of the window, its keys
    /// the acts' defaults.
    pub fn new(mut picker: PickerSession<O, P>) -> Self {
        picker.set_lines(VISIBLE_LINES);
        Self {
            anchor: None,
            close_label: String::new(),
            default_keys: true,
            description_colors: HashMap::new(),
            grab: None,
            hint_keys: HashMap::new(),
            hovered: None,
            hovered_close: false,
            icons: IconSet::default(),
            icons_seen: false,
            spinner_epoch: None,
            layout: None,
            lines: VISIBLE_LINES,
            offset: Point::default(),
            panel: Vec::new(),
            pointer: None,
            pending: None,
            picker,
            placement: PickerPlacement::default(),
            query_style: QueryStyle::default(),
            rows: VISIBLE_LINES,
            size: None,
            tooltip: Tooltip::new(),
            width: Extent::Text(WIDTH_SPACES),
            window_share: None,
        }
    }

    /// This picker showing `rows` lines of rows (one at least), rather than
    /// twelve: one hung from an anchor shows as many as it has, up to it.
    /// A picker given a share of the window ([`Picker::with_window_share`])
    /// shows what fits that instead.
    pub fn with_rows(mut self, rows: usize) -> Self {
        let rows = rows.max(1);
        self.picker.set_lines(rows);
        Self {
            lines: rows,
            rows,
            ..self
        }
    }

    /// This picker's list `width` wide, rather than 72 text units, short of
    /// the window: one hung from an anchor as wide as its text, up to it.
    /// [`Extent::Fraction`] is a share of the area it is drawn over;
    /// [`Extent::Auto`] spans it. A picker given a share of the window
    /// ([`Picker::with_window_share`]) takes that instead.
    pub fn with_width(self, width: Extent) -> Self {
        Self { width, ..self }
    }

    /// This picker hung from `anchor` as a menu filtered as it is typed:
    /// a row's actions under the row, the choices at the cursor under its
    /// cell. It opens under `anchor`, or above it where only there it fits,
    /// as tall as its rows need (at most [`Picker::with_rows`]) and as wide
    /// as its widest (at most [`Picker::with_width`]), with no backdrop.
    pub fn with_anchor(self, anchor: Rect) -> Self {
        Self {
            anchor: Some(anchor),
            ..self
        }
    }

    /// This picker drawing the icons its rows and buttons name from `icons`.
    pub fn with_icons(self, icons: IconSet) -> Self {
        Self { icons, ..self }
    }

    /// This picker, placed in the window, taking `width` and `height` of the
    /// window's width and height (each held to a tenth or more, the whole at
    /// most) in the middle of it, as a desktop app's command palette does,
    /// rather than the size its rows need near the top.
    pub fn with_window_share(self, width: f32, height: f32) -> Self {
        Self {
            window_share: Some((width.clamp(0.1, 1.0), height.clamp(0.1, 1.0))),
            ..self
        }
    }

    /// This picker drawing its query line as `query_style` says.
    pub fn with_query_style(self, query_style: QueryStyle) -> Self {
        Self {
            query_style,
            ..self
        }
    }

    /// This picker taking keys only for its query: an app with a keymap of
    /// its own resolves them and calls [`Picker::act`].
    pub fn without_default_keys(self) -> Self {
        Self {
            default_keys: false,
            ..self
        }
    }

    /// The session.
    pub fn picker(&self) -> &PickerSession<O, P> {
        &self.picker
    }

    /// The session, to seed its query or run a source's action.
    pub fn picker_mut(&mut self) -> &mut PickerSession<O, P> {
        &mut self.picker
    }

    /// The session, for the app to park it to resume once the picker
    /// closes.
    pub fn into_picker(self) -> PickerSession<O, P> {
        self.picker
    }

    /// Does `act`, as a key the app's keymap bound to it.
    pub fn act(&mut self, act: PickerAct) -> Reply<O> {
        // The lines drawn, not the most a list shows: told another count,
        // the session would fetch its rows again for it, then again when
        // the next frame says the count it drew.
        self.picker.act(act, self.lines, Instant::now())
    }

    /// Hangs the picker from `anchor` as [`Picker::with_anchor`] does,
    /// from the next frame, or places it as its placement says with `None`:
    /// for an anchor that moves, such as the cursor of the text it acts on.
    pub fn set_anchor(&mut self, anchor: Option<Rect>) {
        self.anchor = anchor;
    }

    /// The icons rows and buttons name, for an app that adds them as rows
    /// naming them come in rather than all up front.
    pub fn icons_mut(&mut self) -> &mut IconSet {
        &mut self.icons
    }

    /// Names `key` for `act` in the hints line: the key an app's own keymap
    /// binds it to, written as the app writes keys.
    pub fn set_hint_key(&mut self, act: PickerAct, key: impl Into<String>) {
        self.hint_keys.insert(act, key.into());
    }

    /// Puts the picker where `placement` says, from the next frame.
    pub fn set_placement(&mut self, placement: PickerPlacement) {
        self.placement = placement;
    }

    /// Draws each row's description in its colors, as runs of
    /// `(characters, color)` by row (a line of code in its syntax colors),
    /// the characters past the runs and rows with none in the muted color.
    /// Matched characters stay lit.
    pub fn set_description_colors(&mut self, colors: HashMap<RowKey, Vec<(usize, Rgb)>>) {
        self.description_colors = colors;
    }

    /// Shows `lines` in the side panel: the selected row's preview, as the
    /// app read it when [`Picker::take_tick`] handed it over.
    pub fn set_panel(&mut self, lines: Vec<StyledText>) {
        self.panel = lines;
    }

    /// What the picker's ticks (its [`Widget::about_to_wait`]) took in
    /// since the last call, for the app to carry out: an outcome or rows
    /// saved, and a preview to read. Ticks the app did not take in between
    /// are merged: the first outcome and rows saved are kept, and the
    /// latest preview. `None` when no tick since took in any of them.
    pub fn take_tick(&mut self) -> Option<PickerTick<O, P>> {
        self.pending.take()
    }

    /// The query caret's cell in the last frame, in physical pixels, for
    /// [`ImeFocus::follow`](crate::ImeFocus::follow) to anchor the input
    /// method's candidate window to; `None` before the first frame.
    pub fn cursor_area(&self) -> Option<Rect> {
        self.picker.field().cursor_area()
    }

    /// The picker's box in the last frame, in physical pixels: for an app
    /// keeping what the picker covers in sight around it, as one docked
    /// over a pane's foot does the place it previews. `None` before the
    /// first frame.
    pub fn drawn_area(&self) -> Option<Rect> {
        self.layout.as_ref().map(|layout| layout.popup)
    }

    /// The action menu's box in the last frame, while it is open.
    pub(crate) fn menu_area(&self) -> Option<Rect> {
        self.layout.as_ref()?.menu
    }

    /// Describes the picker as last drawn to screen readers as `id`: a
    /// dialog named by its title, holding the query's field, which has the
    /// focus while the picker does, and the rows on screen as a list,
    /// each named by its label, the selected one selected, and clickable
    /// (see [`Picker::access_action`]). Nothing before the first frame.
    pub fn access(&self, frame: &mut Frame, id: FocusId) {
        let Some(layout) = &self.layout else {
            return;
        };
        let view = self.picker.view();
        let mut dialog = Node::new(Role::Dialog);
        dialog.set_label(view.title.as_str());
        frame.enter_access(id, layout.popup, dialog);
        let query = id.child(QUERY_NODE);
        self.picker.field().access(frame, query);
        frame.access.set_inner_focus(id, query);
        let list = id.child(ROWS_NODE);
        let band = match (layout.rows.first(), layout.rows.last()) {
            (Some(first), Some(last)) => Rect::new(
                first.x,
                first.y,
                first.width,
                last.y + last.height - first.y,
            ),
            _ => layout.popup,
        };
        frame.enter_access(list, band, Node::new(Role::List));
        for (at, (row, rect)) in view.rows.iter().zip(&layout.rows).enumerate() {
            let mut node = Node::new(Role::ListItem);
            node.set_label(row.row.label.as_str());
            node.set_selected(view.selected == Some(at));
            node.add_action(Action::Click);
            frame.access(list.child(at as u64), *rect, node);
        }
        frame.leave_access();
        if let Some(close) = layout.close {
            let mut button = Node::new(Role::Button);
            button.set_label(self.close_label.as_str());
            button.add_action(Action::Click);
            frame.access(id.child(CLOSE_NODE), close, button);
        }
        frame.leave_access();
    }

    /// Does what a screen reader's `action` on the picker described as
    /// `id` asks: a click on a row does what a click on it with the
    /// pointer does (selects it and accepts it), and the query's text may be
    /// selected or replaced. Ignored for other actions and nodes.
    pub fn access_action(&mut self, id: FocusId, action: AccessAction) -> Reply<O> {
        let AccessAction::Click(target) = action else {
            return self
                .picker
                .access_query(id.child(QUERY_NODE), action, clock::now());
        };
        if target == id.child(CLOSE_NODE) && self.layout.as_ref().is_some_and(|l| l.close.is_some())
        {
            return Reply::Close;
        }
        let list = id.child(ROWS_NODE);
        let count = self.layout.as_ref().map_or(0, |layout| layout.rows.len());
        match (0..count).find(|&at| list.child(at as u64) == target) {
            Some(at) => {
                self.picker.select_shown(at);
                self.act(PickerAct::Accept)
            }
            None => Reply::Ignored,
        }
    }

    /// Reacts to pointer `input`: the query takes presses and drags on it,
    /// a left press runs the action menu's entry, a row's button, or a row's
    /// first action under it, and closes the picker outside it; the wheel
    /// moves the selection. Every pointer input is the picker's.
    fn handle_pointer(&mut self, input: &Input, cx: &mut EventCx<'_>) -> Reply<O> {
        if self.drag(input) {
            return Reply::Consumed;
        }
        if self.picker.field_mut().handle_pointer(input, cx) != TextFieldResponse::Ignored {
            return Reply::Consumed;
        }
        match input {
            Input::PointerButton(button) => {
                match button.pressed && button.button == PointerButton::Left {
                    true => self.press(button.position),
                    false => Reply::Consumed,
                }
            }
            Input::PointerLeft => {
                self.hovered = None;
                self.hovered_close = false;
                self.pointer = None;
                Reply::Consumed
            }
            Input::PointerMoved(position) => {
                self.pointer = Some(*position);
                self.hovered = self
                    .layout
                    .as_ref()
                    .and_then(|layout| layout.rows.iter().position(|row| row.contains(*position)));
                self.hovered_close = self
                    .layout
                    .as_ref()
                    .and_then(|layout| layout.close)
                    .is_some_and(|close| close.contains(*position));
                Reply::Consumed
            }
            Input::Wheel(wheel) => {
                let down = match wheel.delta {
                    WheelDelta::Lines(lines) => lines.y < 0.0,
                    WheelDelta::Pixels(pixels) => pixels.y < 0.0,
                };
                let act = match down {
                    true => PickerAct::Next,
                    false => PickerAct::Previous,
                };
                for _ in 0..wheel_lines().round() as usize {
                    self.act(act);
                }
                Reply::Consumed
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
            | Input::Key(_) => Reply::Ignored,
        }
    }

    /// Moves or resizes the picker by `input` while it is grabbed, starts
    /// a grab on a left press on the heading (to move it) or on the grip
    /// (to resize it), and ends it on the release. Whether the input was
    /// the grab's.
    fn drag(&mut self, input: &Input) -> bool {
        if let Some(grab) = self.grab {
            return self.follow_grab(input, grab);
        }
        let Input::PointerButton(button) = input else {
            return false;
        };
        if !button.pressed || button.button != PointerButton::Left {
            return false;
        }
        let Some(layout) = &self.layout else {
            return false;
        };
        let point = button.position;
        let popup = layout.popup;
        if layout.grip.is_some_and(|grip| grip.contains(point)) {
            self.grab = Some(Grab::Resize {
                origin: point,
                size: (popup.width, popup.height),
            });
            return true;
        }
        let on_close = layout.close.is_some_and(|close| close.contains(point));
        let on_heading = layout.heading.contains(point) && !on_close && layout.menu.is_none();
        if on_heading && self.anchor.is_none() {
            self.grab = Some(Grab::Move {
                offset: self.offset,
                origin: point,
            });
            return true;
        }
        false
    }

    /// Moves or resizes the picker by `input` under `grab`, ending the
    /// grab on a release. Every pointer input is the grab's.
    fn follow_grab(&mut self, input: &Input, grab: Grab) -> bool {
        match input {
            Input::PointerMoved(point) => {
                match grab {
                    Grab::Move { offset, origin } => {
                        self.offset = Point::new(
                            offset.x + point.x - origin.x,
                            offset.y + point.y - origin.y,
                        );
                    }
                    Grab::Resize { origin, size } => {
                        let least = self.least_size();
                        self.size = Some((
                            (size.0 + point.x - origin.x).max(least.0),
                            (size.1 + point.y - origin.y).max(least.1),
                        ));
                    }
                }
                true
            }
            Input::PointerButton(button) => {
                if !button.pressed {
                    self.grab = None;
                }
                true
            }
            Input::PointerLeft | Input::Wheel(_) => true,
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
            | Input::Key(_) => false,
        }
    }

    /// The smallest size the user may resize the picker to: a few rows of
    /// a narrow list.
    fn least_size(&self) -> (f32, f32) {
        let Some(layout) = &self.layout else {
            return (0.0, 0.0);
        };
        let line = layout.line;
        let cell = line / 2.0;
        let width = MIN_COLS as f32 * cell;
        let height = layout.heading.height
            + self.query_height(line, layout.scale_factor)
            + (MIN_LINES + 1) as f32 * line;
        (
            width.min(layout.popup.width),
            height.min(layout.popup.height),
        )
    }

    /// A left press at `point`: an action menu entry, the close button, a
    /// button, or a row runs; outside the picker, it closes.
    fn press(&mut self, point: Point) -> Reply<O> {
        let Some(layout) = &self.layout else {
            return Reply::Consumed;
        };
        if let Some(menu) = layout.menu {
            let entry = layout.menu_rows.iter().position(|row| row.contains(point));
            return match (entry, menu.contains(point)) {
                (Some(at), _) => {
                    self.picker.select_shown(at);
                    self.act(PickerAct::Accept)
                }
                (None, true) => Reply::Consumed,
                (None, false) => self.act(PickerAct::Close),
            };
        }
        if layout.close.is_some_and(|close| close.contains(point)) {
            return Reply::Close;
        }
        let button = layout
            .buttons
            .iter()
            .find(|(rect, ..)| rect.contains(point));
        if let Some(&(_, at, action, _)) = button {
            return self.picker.click_button(at, action);
        }
        if let Some(at) = layout.rows.iter().position(|row| row.contains(point)) {
            self.picker.select_shown(at);
            return self.act(PickerAct::Accept);
        }
        match layout.popup.contains(point) {
            true => Reply::Consumed,
            false => Reply::Close,
        }
    }

    /// Where the parts go in `area`, for `view`: the box its placement (or
    /// its anchor) gives it at the size it takes, then the size and the
    /// offset the user gave it, and the lines and columns fitted inside.
    /// Where the box goes and how the user changed it, as every popup's
    /// frame says.
    fn popup_frame(&self) -> PopupFrame {
        PopupFrame {
            anchor: self.anchor,
            offset: self.offset,
            placement: self.placement,
            share: self.window_share,
            size: self.size,
        }
    }

    fn geometry(&self, frame: &Frame, view: &SessionView, area: Rect, theme: &Theme) -> Geometry {
        let metrics = frame.cell_metrics();
        let scale_factor = frame.scale_factor();
        let units = self.units(frame, theme);
        let padding = units.pad;
        let inset = Popup::inset(&theme.shape, scale_factor);
        let stroke = logical(SEPARATOR_STROKE, scale_factor);
        let margins = 2.0 * (padding + inset);
        // The list in pixels, as wide as its text measures; the panel,
        // which previews code, in columns a column after it.
        let column = metrics.width;
        let panel_width = PANEL_COLS as f32 * column;
        let room = (area.width - margins).max(0.0);
        let unit = TextUnit {
            across: label_space(frame, theme),
            down: units.label_line,
        };
        let most = match self.width.length(true, unit, scale_factor) {
            Length::Fixed(pixels) => pixels,
            Length::Percent(share) => share * area.width,
            Length::Auto | Length::Flex(_) => room,
        };
        let natural = match self.anchor {
            Some(_) => anchored_width(frame, theme, units, view, self.icon_column(view)).min(most),
            None => most,
        };
        let shown = view.panel && view.preview_kind == PreviewKind::Panel;
        let natural_beside = shown && room >= natural + column + panel_width;
        let natural_list = natural.min(room);
        let natural_width = match natural_beside {
            true => natural_list + column + panel_width,
            false => natural_list,
        };
        let slot = row_slot(units);
        let row_height = view
            .rows
            .first()
            .map_or(slot, |shown| row_height(&shown.row, units));
        // As many rows as fill the lines every picker shows, so a picker of
        // taller rows is no taller; one hung from an anchor as many as all
        // its rows, up to that, so filtering never shrinks it.
        let most_rows = ((self.rows as f32 * slot) / row_height).floor().max(1.0) as usize;
        let natural_rows = match self.anchor {
            Some(_) => view.total.clamp(1, most_rows),
            None => most_rows,
        };
        let hint_lines = usize::from(!view.hints.is_empty());
        // The height around the rows: the heading and query, the hints, the
        // panel under the list, the separators, and the box's inset.
        let header_height = self.header_height(frame, view, theme);
        let around_rows = |beside: bool| {
            let under = match shown && !beside {
                true => PANEL_LINES,
                false => 0,
            };
            let strokes = 1 + usize::from(under > 0);
            header_height
                + hint_lines as f32 * units.label_line
                + under as f32 * metrics.height
                + hint_lines as f32 * 2.0 * row_pad(theme, scale_factor)
                + strokes as f32 * stroke
                + 2.0 * inset
        };
        let width = (natural_width + margins).ceil();
        let natural_height = natural_rows as f32 * row_height + around_rows(natural_beside);
        // Where the box goes is the frame's, as every popup's is.
        let popup_frame = self.popup_frame();
        let (width, height) = popup_frame.sized(area, (width, natural_height));
        let placed = popup_frame.placed_by(frame, area, (width, height));
        let popup = popup_frame.moved(placed);
        let sized = Rect::new(placed.x, placed.y, popup.width, popup.height);
        // What fits the box as it ended up.
        let fits = (popup.width - margins).max(0.0);
        let beside = match sized == placed && self.anchor.is_none() && placed.width == width {
            true => natural_beside,
            false => shown && fits >= MIN_COLS as f32 * column + column + panel_width,
        };
        let rows = match popup.height == natural_height {
            true => natural_rows,
            false => (((popup.height - around_rows(beside)) / row_height)
                .floor()
                .max(0.0) as usize)
                .max(MIN_LINES),
        };
        // A floating box given a height (a share of the window, or the
        // user's) ends under a whole row, rather than leaving what is left
        // over of a row between the rows and the hints: grown to show the
        // row that only partly fit, where the room around it allows, else
        // trimmed to the rows that fit whole. One sized by its share stays
        // in the middle. A docked or filling box keeps the height it fills.
        let bound = popup_frame.bound(area);
        let whole = |rows: usize| rows as f32 * row_height + around_rows(beside);
        let centered = popup_frame.centered();
        let refit = |height: f32| {
            let rise = match centered {
                true => ((popup.height - height) / 2.0).round(),
                false => 0.0,
            };
            Rect::new(popup.x, popup.y + rise, popup.width, height)
        };
        let (rows, popup) = match bound {
            Some(bound) if whole(rows) < popup.height => {
                let grown = refit(whole(rows + 1));
                let fits = grown.y >= bound.y && grown.y + grown.height <= bound.y + bound.height;
                match fits {
                    true => (rows + 1, grown),
                    false => (rows, refit(whole(rows))),
                }
            }
            _ => (rows, popup),
        };
        let content = Popup::with_rect(popup).content(&theme.shape, scale_factor);
        // Beside a panel, what the panel and the column before it leave;
        // alone, the list takes the box's width, its padding even on both
        // sides.
        let list_width = match beside {
            true => (fits - column - panel_width).max(0.0),
            false => (content.width - 2.0 * padding).max(0.0),
        };
        let list = Rect::new(
            content.x + padding,
            content.y,
            list_width,
            header_height
                + rows as f32 * row_height
                + hint_lines as f32 * (units.label_line + 2.0 * row_pad(theme, scale_factor))
                + stroke,
        );
        let panel = shown.then(|| match beside {
            true => Rect::new(
                list.x + list.width + column,
                content.y,
                panel_width,
                list.height,
            ),
            false => Rect::new(
                list.x,
                list.y + list.height + stroke,
                list.width,
                PANEL_LINES as f32 * metrics.height,
            ),
        });
        Geometry {
            list,
            panel,
            panel_beside: beside,
            popup,
            row_height,
            rows,
        }
    }

    /// How tall the query line is in lines `line` pixels high, at
    /// `scale_factor`.
    fn query_height(&self, line: f32, scale_factor: f64) -> f32 {
        match self.query_style {
            QueryStyle::Prompt => line,
            QueryStyle::Field => {
                framed_height(line, scale_factor)
                    + field_gap(line)
                    + logical(FIELD_TOP, scale_factor)
            }
        }
    }

    /// The header's title (and any source error) as a styled paragraph at
    /// [`POPUP_TITLE_SCALE`].
    fn heading_paragraph(view: &SessionView, theme: &Theme) -> Paragraph {
        let mut paragraph = frame_title(view.title.as_str(), theme);
        if let Some(error) = &view.error {
            paragraph = paragraph.with(
                Span::new(format!(": {error}"), ERROR_COLOR)
                    .size(TextSize::Scale(POPUP_TITLE_SCALE)),
            );
        }
        paragraph
    }

    /// How tall the heading's strip is: every popup's header's height.
    fn heading_height(frame: &Frame, _view: &SessionView, theme: &Theme) -> f32 {
        frame_header_height(&MeasureCx::new(frame, theme))
    }

    /// How tall the heading and the query line are together.
    fn header_height(&self, frame: &Frame, view: &SessionView, theme: &Theme) -> f32 {
        Self::heading_height(frame, view, theme)
            + self.query_height(self.query_line(frame, theme), frame.scale_factor())
    }

    /// Whether the query is set in the proportional font: a boxed query is
    /// a desktop search field, in the proportional font where the theme's
    /// labels are; a prompt line is on the cell grid.
    fn proportional_query(&self, frame: &Frame, theme: &Theme) -> bool {
        self.query_style == QueryStyle::Field && frame.label_font(theme) == LabelFont::Proportional
    }

    /// How tall a line of the query's text is.
    fn query_line(&self, frame: &Frame, theme: &Theme) -> f32 {
        match self.proportional_query(frame, theme) {
            true => frame.ui_line_height(),
            false => frame.cell_metrics().height,
        }
    }

    /// What the picker is measured in, drawn in `frame` with `theme`: its
    /// rows in the font its source sets them in.
    fn units(&self, frame: &Frame, theme: &Theme) -> Units {
        let rows = self.picker.row_font().unwrap_or(frame.label_font(theme));
        Units::new(frame, theme, rows)
    }

    /// Draws the heading across the top of the box, as every popup's
    /// frame draws it ([`draw_frame_header`]): the title, the count and the
    /// close button at the right; then the query line under it, from the
    /// top of `list`.
    fn draw_header(
        &mut self,
        frame: &mut Frame,
        view: &SessionView,
        (parts, list): (&FrameParts, Rect),
        theme: &Theme,
    ) {
        let metrics = frame.cell_metrics();
        let units = self.units(frame, theme);
        let scale_factor = frame.scale_factor();
        let strip = parts.strip;
        let title = Self::heading_paragraph(view, theme);
        let header = FrameHeader {
            close_lit: self.hovered_close,
            count: Some(StyledText::plain(view.count(&theme.strings), QUIET_COLOR)),
            count_line: units.label_line,
            fill: None,
            // A boxed query under an unfilled heading sets it off with its
            // own border; a prompt line, or a filled heading, takes the line.
            line: self.query_style == QueryStyle::Prompt || theme.filled_headers,
            pad: units.pad,
            right: Some(list.x + list.width),
            title: &title,
        };
        draw_frame_header(frame, theme, parts, &header);
        let top = list.y + strip.height;
        let field = match self.query_style {
            QueryStyle::Prompt => {
                let query_line = Rect::new(list.x, top, list.width, metrics.height);
                let prompt = StyledText::plain(PROMPT, PROMPT_COLOR);
                frame.draw_text(&prompt, Point::new(list.x, top), query_line, theme);
                let prompt_width = text::width(PROMPT) as f32 * metrics.width;
                Rect::new(
                    list.x + prompt_width,
                    top,
                    (list.width - prompt_width).max(0.0),
                    metrics.height,
                )
            }
            QueryStyle::Field => {
                // Where every popup's search field goes (see
                // [`Popup::field_rect`]), under the heading's strip.
                let query_line = self.query_line(frame, theme);
                let height = framed_height(query_line, scale_factor);
                let under = Rect::new(
                    strip.x,
                    strip.y + strip.height,
                    strip.width,
                    (top + height - (strip.y + strip.height)).max(0.0),
                );
                let well = Popup::field_rect(under, &theme.shape, scale_factor, query_line);
                // Framed as a misty text field is, as a gallery's filter is,
                // its text in from the border as far as the rows' text is in
                // from theirs, so the query lines up with what it matches.
                draw_frame(frame, well, (true, true), theme);
                let side =
                    (2.0 * f32::from(theme.shape.highlight_inset) * scale_factor as f32).round();
                let left = parts.content.x + side;
                Rect::new(
                    left,
                    (well.y + (height - query_line) / 2.0).round(),
                    (well.x + well.width - side - left).max(0.0),
                    query_line,
                )
            }
        };
        let top = field.y;
        // The placeholder in the query's font.
        let proportional = self.proportional_query(frame, theme);
        if view.query.is_empty() && !view.placeholder.is_empty() {
            let placeholder = StyledText::plain(view.placeholder.as_str(), QUIET_COLOR);
            // Clear of the caret at the field's start, as a text field's is.
            let space = match proportional {
                true => frame.label_space_in(LabelFont::Proportional),
                false => frame.cell_metrics().width,
            };
            let indent = (PLACEHOLDER_INDENT_SPACES * space).round();
            let at = Point::new(field.x + indent, top);
            match proportional {
                true => {
                    draw_styled_label(frame, theme, &placeholder, at, field);
                }
                false => {
                    frame.draw_text(&placeholder, at, field, theme);
                }
            }
        }
        let query_field = self.picker.field_mut();
        query_field.set_proportional_font(proportional);
        query_field.draw(frame, field, theme);
    }

    /// When the busy rows' spinners next turn, counted from when they
    /// started: the picker is to be drawn again then. `None` while no row
    /// shown is busy. For an app driving the picker itself, as
    /// [`Widget::about_to_wait`] does for one misty drives.
    pub fn turn_spinners(&mut self, now: Instant) -> Option<Instant> {
        let busy = self.picker.view().rows.iter().any(|shown| shown.row.busy);
        if !busy {
            self.spinner_epoch = None;
            return None;
        }
        let epoch = *self.spinner_epoch.get_or_insert(now);
        Some(spinner::next_turn(epoch, now))
    }

    /// Keeps the busy rows' spinners turning while motion is not reduced:
    /// asks `cx` for a redraw and says when they next turn.
    fn spin(&mut self, cx: &mut EventCx<'_>) -> Option<Instant> {
        if cx.reduced_motion() {
            self.spinner_epoch = None;
            return None;
        }
        let next = self.turn_spinners(Instant::now())?;
        cx.request_redraw();
        Some(next)
    }

    /// Whether rows keep a column for icons: the source says its rows lead
    /// with them, or a row of this session has shown one, so labels never
    /// jump sideways as the query filters the rows with icons out.
    fn icon_column(&self, view: &SessionView) -> bool {
        view.icons || self.icons_seen || view.rows.iter().any(|shown| shown.row.icon.is_some())
    }

    /// Draws the rows on screen in `rows`; where each row and each button
    /// was drawn.
    fn draw_rows(
        &self,
        frame: &mut Frame,
        view: &SessionView,
        rows: Rect,
        theme: &Theme,
    ) -> (Vec<Rect>, Vec<DrawnButton>) {
        let units = self.units(frame, theme);
        let scale_factor = frame.scale_factor();
        let has_icons = self.icon_column(view);
        let widths = column_widths(frame, units.rows, view, rows.width);
        let side = (2.0 * f32::from(theme.shape.highlight_inset) * scale_factor as f32).round();
        let mut bands = Vec::new();
        let mut buttons = Vec::new();
        let mut top = rows.y;
        let mut last_section: Option<&str> = None;
        for (at, shown) in view.rows.iter().enumerate() {
            let height = row_height(&shown.row, units);
            let section = shown
                .row
                .section
                .as_deref()
                .filter(|name| last_section != Some(*name));
            let heading_h = match section {
                Some(_) => section_heading_height(units, scale_factor, top == rows.y),
                None => 0.0,
            };
            if top + heading_h + height > rows.y + rows.height {
                break;
            }
            if let Some(name) = section {
                let gap = match top == rows.y {
                    true => 0.0,
                    false => logical(SECTION_TOP_GAP, scale_factor),
                };
                let label_y = top + gap + units.row_pad;
                let heading = section_heading(name, theme);
                let line = Rect::new(
                    rows.x + side,
                    label_y,
                    (rows.width - 2.0 * side).max(0.0),
                    units.line,
                );
                draw_styled_label(frame, theme, &heading, Point::new(line.x, label_y), line);
                top += heading_h;
                last_section = Some(name);
            }
            let band = Rect::new(rows.x, top, rows.width, height);
            let lit = view.selected == Some(at);
            let state = Interaction {
                selected: lit,
                ..Interaction::default()
            };
            frame.draw_look(
                theme.shape.highlight_band(band, scale_factor),
                &theme.look(LookRole::Item, state, scale_factor),
            );
            let look = RowLook {
                has_icons,
                with_buttons: lit || self.hovered == Some(at),
            };
            let drawn = self.draw_row(frame, shown, (band, units), look, widths.as_deref(), theme);
            let drawn = drawn.into_iter();
            buttons.extend(drawn.map(|(rect, action, title)| (rect, at, action, title)));
            bands.push(band);
            top += height;
        }
        (bands, buttons)
    }

    /// Draws `shown` in `band`, measured in `units`, as `look` says: its
    /// icon, label, columns `widths` wide where the rows have them, and
    /// description, buttons, hint, and detail; where each button was drawn.
    fn draw_row(
        &self,
        frame: &mut Frame,
        shown: &ViewRow,
        (band, units): (Rect, Units),
        look: RowLook,
        widths: Option<&[f32]>,
        theme: &Theme,
    ) -> Vec<(Rect, ActionId, String)> {
        let line_height = units.line;
        let font = units.rows;
        let scale_factor = frame.scale_factor();
        // The text sits the shape's row padding into the band, the detail
        // right under the label.
        let top = band.y + units.row_pad;
        // In from the band's sides past its highlight, so the icon and the
        // hint sit inside the lit band.
        let side = (2.0 * f32::from(theme.shape.highlight_inset) * scale_factor as f32).round();
        let row = &shown.row;
        let foreground = theme.foreground;
        let mut x = band.x + side;
        if look.has_icons {
            let rect = icon_rect(x, top, line_height);
            if let Some(name) = row.icon.as_deref() {
                frame.draw_named_icon(&self.icons, name, rect, foreground);
            }
            // The icon, then a gap before the label, whether this row has an
            // icon or not, so the labels line up.
            x += rect.width + units.icon_gap;
        }
        let mut right = band.x + band.width - side;
        if row.busy {
            // At work: a spinner turns at the line's right end, before
            // the hint.
            let rect = icon_rect(right - line_height, top, line_height);
            let epoch = self.spinner_epoch.unwrap_or_else(Instant::now);
            frame.draw_spinner(epoch, rect, top, theme.color(ThemeToken::Busy));
            right = rect.x - units.gap;
        }
        if !row.hint.is_empty() {
            let hint = highlighted(&row.hint, &shown.lit.hint, QUIET_COLOR);
            let hint_x = right - styled_label_width_in(frame, font, &hint);
            let line = Rect::new(band.x, top, band.width, line_height);
            draw_styled_label_in(frame, theme, font, &hint, Point::new(hint_x, top), line);
            right = hint_x - units.gap;
        }
        let mut drawn = Vec::new();
        if look.with_buttons {
            for action in shown.buttons.iter().rev() {
                let Some(name) = action
                    .button
                    .as_deref()
                    .filter(|name| self.icons.get(name).is_some())
                else {
                    continue;
                };
                right -= units.button;
                let rect = icon_rect(right, top, line_height);
                frame.draw_named_icon(&self.icons, name, rect, foreground);
                let rect = Rect::new(right, top, units.button, line_height);
                drawn.push((rect, action.id, action.title.clone()));
            }
        }
        // The detail starts under the label, whatever the columns take.
        let detail_x = x;
        if let Some(widths) = widths {
            let gap = units.gap;
            let mut at = x;
            for (place, width) in widths.iter().enumerate() {
                let text = match place.checked_sub(1) {
                    None => highlighted(&row.label, &shown.lit.label, LABEL_COLOR),
                    Some(column) => highlighted(
                        row.field(Field::Column(column)),
                        shown.lit.columns.get(column).map_or(&[][..], Vec::as_slice),
                        QUIET_COLOR,
                    ),
                };
                // The last part takes what room is left, as nothing follows.
                let last = place + 1 == widths.len() && row.description.is_empty();
                let end = match last {
                    true => right,
                    false => (at + width).min(right),
                };
                let clip = Rect::new(at, top, (end - at).max(0.0), line_height);
                draw_styled_label_in(
                    frame,
                    theme,
                    font,
                    &text.with_ellipsis(),
                    Point::new(at, top),
                    clip,
                );
                at += width + gap;
            }
            x = at;
        }
        let mut line = match widths {
            Some(_) => StyledText::new(),
            None => highlighted(&row.label, &shown.lit.label, LABEL_COLOR),
        };
        if !row.description.is_empty() {
            if widths.is_none() {
                line.push(Span::new(DESCRIPTION_GAP, QUIET_COLOR));
            }
            let colors = self.description_colors.get(&row.key).map(Vec::as_slice);
            let description = match colors {
                Some(runs) => colored(&row.description, &shown.lit.description, runs, QUIET_COLOR),
                None => highlighted(&row.description, &shown.lit.description, QUIET_COLOR),
            };
            for span in description.spans() {
                line.push(span.clone());
            }
        }
        let clip = Rect::new(x, top, (right - x).max(0.0), line_height);
        draw_styled_label_in(
            frame,
            theme,
            font,
            &line.with_ellipsis(),
            Point::new(x, top),
            clip,
        );
        if !row.detail.is_empty() {
            let top = top + line_height;
            let detail = highlighted(&row.detail, &shown.lit.detail, QUIET_COLOR).with_ellipsis();
            let clip = Rect::new(
                detail_x,
                top,
                (band.x + band.width - side - detail_x).max(0.0),
                detail_height(line_height),
            );
            let at = Point::new(detail_x, top);
            frame.with_text_scale(DETAIL_SCALE, |frame| {
                draw_styled_label_in(frame, theme, font, &detail, at, clip);
            });
        }
        drawn
    }

    /// Draws the panel's text in `panel`, a line set between it and the
    /// list: left of it `beside`, else above it.
    fn draw_panel(&self, frame: &mut Frame, panel: Rect, beside: bool, theme: &Theme) {
        let metrics = frame.cell_metrics();
        let stroke = logical(SEPARATOR_STROKE, frame.scale_factor());
        let edge = match beside {
            true => Rect::new(panel.x - metrics.width / 2.0, panel.y, stroke, panel.height),
            false => Rect::new(panel.x, panel.y - stroke, panel.width, stroke),
        };
        frame.fill_rect_over_text(edge, theme.border);
        let fits = (panel.height / metrics.height).floor() as usize;
        for (at, line) in self.panel.iter().take(fits).enumerate() {
            let top = panel.y + at as f32 * metrics.height;
            let clip = Rect::new(panel.x, top, panel.width, metrics.height);
            frame.draw_text(line, Point::new(panel.x, top), clip, theme);
        }
    }
}

impl<O, P> Widget for Picker<O, P> {
    type Output = ();
    type Response = Reply<O>;

    /// Reacts to `input`: keys and input method text as the module
    /// documentation lists, and the pointer: the query takes presses and
    /// drags on it, a left press runs the action menu's entry, a row's
    /// button, or a row's first action under it and closes the picker
    /// outside it, and the wheel moves the selection. The picker is modal:
    /// every input is its own. Asks for a redraw whenever it used the input.
    fn handle(&mut self, input: &Input, cx: &mut EventCx<'_>) -> Reply<O> {
        let now = Instant::now();
        // A key, a press, or a scroll puts a button's tooltip away.
        let pressed = matches!(input, Input::PointerButton(button) if button.pressed);
        if pressed || matches!(input, Input::Key(_) | Input::Wheel(_)) {
            self.tooltip.dismiss();
        }
        let response = match input {
            Input::Ime(ime) => self.picker.ime(ime, now),
            // A section's keys mean nothing in a picker without sections,
            // and go on to its source, as a file browser's Ctrl+O does.
            Input::Key(key) => match PickerAct::for_default_key(*key)
                .filter(|_| self.default_keys)
                .filter(|act| !act.steps_sections() || self.picker.has_sections())
            {
                Some(act) => self.act(act),
                None => self.picker.key(*key, cx, now),
            },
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
            | Input::PointerButton(_)
            | Input::PointerLeft
            | Input::PointerMoved(_)
            | Input::Wheel(_) => self.handle_pointer(input, cx),
        };
        if !response.is_ignored() {
            cx.request_redraw();
        }
        response
    }

    /// Draws the picker in the frame's overlay, in `theme`'s colors: near
    /// the top of `area` over a dimmed backdrop across it, or hung from its
    /// anchor inside `area`.
    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) {
        let mut view = self.picker.view();
        self.icons_seen |= view.rows.iter().any(|shown| shown.row.icon.is_some());
        let geometry = self.geometry(frame, &view, area, theme);
        let metrics = frame.cell_metrics();
        let units = self.units(frame, theme);
        let scale_factor = frame.scale_factor();
        // The session counts lines, each row the lines it takes. When section
        // headings consume vertical room, cap the session's visible lines to
        // the rows that actually fit so the selection stays scrolled in sight.
        let row_lines = view.rows.first().map_or(1, |shown| shown.row.lines());
        let rows_height = geometry.rows as f32 * geometry.row_height;
        let visible_rows = match view.rows.iter().any(|shown| shown.row.section.is_some()) {
            true => visible_rows_in_height(&view, rows_height, units, scale_factor).max(1),
            false => geometry.rows,
        };
        self.lines = visible_rows * row_lines;
        self.picker.set_lines(self.lines);
        if view.selected.is_some_and(|at| at >= visible_rows) {
            view = self.picker.view();
        }
        let stroke = logical(SEPARATOR_STROKE, scale_factor);
        let popup_frame = self.popup_frame();
        if popup_frame.backdrop() {
            draw_backdrop(frame, area, theme);
        }
        let open = Popup::with_rect(geometry.popup).open(frame, theme);
        let heading_height = Self::heading_height(frame, &view, theme);
        let parts = popup_frame.parts(geometry.popup, &theme.shape, scale_factor, heading_height);
        let content = parts.content;
        let list = geometry.list;
        let separator_y = list.y
            + heading_height
            + self.query_height(self.query_line(frame, theme), scale_factor);
        // The rows' bands reach as far past the list's text on the right as
        // they do on the left, but stop at the text beside a panel.
        let list_right = match geometry.panel.is_some() && geometry.panel_beside {
            true => list.x + list.width,
            false => list.x + list.width + (list.x - content.x),
        };
        let rows = Rect::new(
            content.x,
            separator_y + stroke,
            list_right - content.x,
            geometry.rows as f32 * geometry.row_height,
        );
        if self.close_label != theme.strings.close {
            self.close_label = theme.strings.close.to_string();
        }
        let mut layout = PickLayout {
            close: parts.close,
            grip: parts.grip,
            heading: parts.strip,
            line: metrics.height,
            popup: geometry.popup,
            scale_factor,
            ..PickLayout::default()
        };
        frame.overlay(|frame| {
            self.draw_header(frame, &view, (&parts, list), theme);
            // A boxed query's border already sets it off from the rows.
            if self.query_style == QueryStyle::Prompt {
                let separator = Rect::new(content.x, separator_y, list_right - content.x, stroke);
                frame.fill_rect_over_text(separator, theme.border);
            }
            let mut drawn = None;
            frame.clipped(rows, |frame| {
                drawn = Some(self.draw_rows(frame, &view, rows, theme))
            });
            (layout.rows, layout.buttons) = drawn.unwrap_or_default();
            if !view.hints.is_empty() {
                let pad = row_pad(theme, scale_factor);
                // At the foot of the box, the room whole rows leave over
                // between it and them, unless a panel is under the list.
                let under_rows = rows.y + rows.height + pad;
                let foot = content.y + content.height - pad - units.label_line;
                let top = match geometry.panel.is_some() && !geometry.panel_beside {
                    true => under_rows,
                    false => under_rows.max(foot),
                };
                let line = Rect::new(list.x, top, list.width, units.label_line);
                let keys = HintKeys {
                    defaults: self.default_keys,
                    named: &self.hint_keys,
                };
                draw_hints(frame, &view, line, keys, theme);
            }
            if let Some(panel) = geometry.panel {
                self.draw_panel(frame, panel, geometry.panel_beside, theme);
            }
            // Closed before the action menu, which hangs past the box.
            frame.close_box(open);
            if let Some(menu) = &view.menu {
                let row = view
                    .selected
                    .and_then(|at| layout.rows.get(at).copied())
                    .unwrap_or(rows);
                let (menu_box, entries) = draw_menu(frame, menu, (row, units), area, theme);
                layout.menu = Some(menu_box);
                layout.menu_rows = entries;
            }
        });
        // The button under the pointer is named once the pointer rests.
        let button = self.pointer.and_then(|point| {
            let buttons = layout.buttons.iter();
            buttons.rev().find(|(rect, ..)| rect.contains(point))
        });
        match button {
            Some((rect, _, _, title)) => self.tooltip.hover(*rect, title.as_str()),
            None => {
                self.tooltip.leave();
            }
        }
        self.tooltip.draw(frame, area, theme);
        self.layout = Some(layout);
    }

    /// Takes in what the source and the matcher sent, asking for a redraw
    /// when the view changed and emptying the panel when the selected row
    /// has nothing to preview, and keeps the rest for
    /// [`Picker::take_tick`], and blinks the query's caret. Returns
    /// when to tick again for work waiting on a pause or for the caret,
    /// whichever is first.
    fn about_to_wait(&mut self, cx: &mut EventCx<'_>) -> Option<Instant> {
        let Tick {
            again,
            outcome,
            preview,
            redraw,
            saved,
        } = self.picker.tick(Instant::now());
        if matches!(preview, Some(PreviewUpdate::Clear)) {
            self.panel.clear();
        }
        if redraw {
            cx.request_redraw();
        }
        if outcome.is_some() || preview.is_some() || saved.is_some() {
            let later = PickerTick {
                outcome,
                preview,
                saved,
            };
            self.pending = Some(match self.pending.take() {
                Some(kept) => merge_ticks(kept, later),
                None => later,
            });
        }
        let caret = self.picker.field_mut().about_to_wait(cx);
        let tooltip = self.tooltip.about_to_wait(cx);
        let spin = self.spin(cx);
        again
            .into_iter()
            .chain(caret)
            .chain(tooltip)
            .chain(spin)
            .min()
    }
}

impl<O> Response for Reply<O> {
    fn is_ignored(&self) -> bool {
        matches!(self, Self::Ignored)
    }
}

/// What a picker's parts are measured in for one frame: the room around
/// them in the theme's label font, the rows' lines and gaps in the rows'
/// font. On the cell grid each is a share of a cell; in the proportional
/// font a few logical pixels, which no grid lines up with.
#[derive(Clone, Copy, Debug)]
struct Units {
    /// A column of the window font, which the box's widths are given in.
    col: f32,
    /// The room between a label and its hint, its columns, or a spinner.
    gap: f32,
    /// How wide a row's button is.
    button: f32,
    /// The room between a row's icon and its label.
    icon_gap: f32,
    /// A line of the frame's labels: the count, the hints, the action
    /// menu's entries.
    label_line: f32,
    /// A line of the rows' text.
    line: f32,
    /// The room above and below a row's text: the shape's row padding, held
    /// close for rows of code.
    row_pad: f32,
    /// The room at each side of the list and the action menu, and between
    /// the heading's parts.
    pad: f32,
    /// The font the rows are set in.
    rows: LabelFont,
}

/// How one row is drawn.
#[derive(Clone, Copy, Debug)]
struct RowLook {
    /// Whether some row on screen has an icon, so every label lines up
    /// after one.
    has_icons: bool,
    /// Whether its buttons show: it is selected, or under the pointer.
    with_buttons: bool,
}

// ========================================================================
// Units Implementations
// ========================================================================

impl Units {
    /// What a picker drawn in `frame` with `theme` is measured in, its rows
    /// set in `rows`.
    fn new(frame: &Frame, theme: &Theme, rows: LabelFont) -> Self {
        let cell = frame.cell_metrics();
        let scale_factor = frame.scale_factor();
        let line_in = |font| match font {
            LabelFont::Cells => cell.height,
            LabelFont::Proportional => frame.ui_line_height(),
        };
        let line = line_in(rows);
        let row_padding = match rows {
            LabelFont::Cells => theme.shape.code_row_padding(),
            LabelFont::Proportional => theme.shape.row_padding,
        };
        let (gap, button, icon_gap) = match rows {
            LabelFont::Cells => (
                (GAP_CELLS * cell.width).round(),
                (BUTTON_CELLS * cell.width).round(),
                (ICON_GAP_CELLS * cell.width).round(),
            ),
            LabelFont::Proportional => (
                logical(GAP, scale_factor),
                line,
                logical(ICON_GAP, scale_factor),
            ),
        };
        Self {
            button,
            col: cell.width,
            gap,
            icon_gap,
            label_line: line_in(frame.label_font(theme)),
            line,
            pad: popup_title_inset(frame, theme),
            row_pad: (f32::from(row_padding) * scale_factor as f32).round(),
            rows,
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// A picker over the commands of `registry` that can run now, each
/// labelled `Group: Title` with its key hint, handing back the command's
/// id; titled, and its one action named, in `theme`'s words.
pub fn command_palette<M: Send + 'static>(
    waker: Waker<M>,
    registry: &CommandRegistry,
    theme: &Theme,
) -> Picker<&'static str> {
    let commands: Vec<_> = registry
        .commands()
        .filter(|command| registry.is_enabled(command.id))
        .collect();
    let rows = commands
        .iter()
        .zip(0..)
        .map(|(command, key)| {
            let row = Row::new(RowKey(key), format!("{}: {}", command.group, command.title));
            match registry.chord_hint(command.id, &theme.strings) {
                Some(hint) => row.with_hint(hint),
                None => row,
            }
        })
        .collect();
    let ids: Vec<&'static str> = commands.iter().map(|command| command.id).collect();
    let source = FixedSource::new(
        "commands",
        theme.strings.command_palette.as_ref(),
        rows,
        theme.strings.picker_choose.as_ref(),
        move |row: RowKey| {
            usize::try_from(row.0)
                .ok()
                .and_then(|at| ids.get(at).copied())
        },
    );
    Picker::new(PickerSession::open(
        Box::new(source),
        PickerMemory::default(),
        waker,
    ))
}

/// `earlier` and what the tick after it took in, `later`, as one: the
/// first outcome and rows saved, and the latest preview.
fn merge_ticks<O, P>(earlier: PickerTick<O, P>, later: PickerTick<O, P>) -> PickerTick<O, P> {
    PickerTick {
        outcome: earlier.outcome.or(later.outcome),
        preview: later.preview.or(earlier.preview),
        saved: earlier.saved.or(later.saved),
    }
}

/// Draws the line naming the keys of what the picker offers now, at
/// `line`.
fn draw_hints(frame: &mut Frame, view: &SessionView, line: Rect, keys: HintKeys, theme: &Theme) {
    let mut hints = StyledText::new().with_ellipsis();
    for act in &view.hints {
        let word = match act {
            PickerAct::ActionMenu => &theme.strings.picker_actions,
            PickerAct::Save => &theme.strings.picker_save,
            PickerAct::TogglePanel => &theme.strings.picker_preview,
            PickerAct::Accept
            | PickerAct::Close
            | PickerAct::HistoryNext
            | PickerAct::HistoryPrevious
            | PickerAct::Next
            | PickerAct::NextSection
            | PickerAct::PageDown
            | PickerAct::PageUp
            | PickerAct::Previous
            | PickerAct::PreviousSection => continue,
        };
        if !hints.spans().is_empty() {
            hints.push(Span::new(HINT_SEPARATOR, QUIET_COLOR));
        }
        let key = match keys.named.get(act) {
            Some(named) => Some(named.clone()),
            None => keys
                .defaults
                .then(|| default_key(*act))
                .flatten()
                .map(|key| key.to_string()),
        };
        if let Some(key) = key {
            hints.push(Span::new(format!("{key} "), QUIET_COLOR));
        }
        hints.push(Span::new(word.as_ref(), QUIET_COLOR));
    }
    draw_styled_label(frame, theme, &hints, Point::new(line.x, line.y), line);
}

/// Draws `menu`, the action menu, hung under `row`, the selected row, at
/// its right end, inside `area`, measured in `units`; where its box and
/// entries were drawn. Its entries are as tall as the rows. Its filter line
/// and its entries are labels, in the theme's label font.
fn draw_menu(
    frame: &mut Frame,
    menu: &MenuView,
    (row, units): (Rect, Units),
    area: Rect,
    theme: &Theme,
) -> (Rect, Vec<Rect>) {
    let metrics = frame.cell_metrics();
    let scale_factor = frame.scale_factor();
    let padding = units.pad;
    let entry_line = row.height.max(units.label_line);
    let inset = Popup::inset(&theme.shape, scale_factor);
    let stroke = logical(SEPARATOR_STROKE, scale_factor);
    // The titles are labels, measured as they are drawn below.
    let widest = menu.actions.iter().map(|action| {
        let title = StyledText::plain(action.title.as_str(), LABEL_COLOR);
        styled_label_width(frame, theme, &title).ceil()
    });
    let filter_line =
        StyledText::plain(PROMPT, PROMPT_COLOR).with(Span::new(menu.filter.as_str(), LABEL_COLOR));
    let space = label_space(frame, theme);
    let filter = styled_label_width(frame, theme, &filter_line).ceil() + space;
    let text_room = widest
        .fold(filter, f32::max)
        .clamp(MENU_MIN_WIDTH_SPACES * space, MENU_WIDTH_SPACES * space);
    let width = (text_room + 2.0 * (padding + inset)).ceil();
    let entries_height = menu.actions.len().max(1) as f32 * entry_line;
    let height = metrics.height + entries_height + stroke + 2.0 * inset;
    let right = row.x + row.width - padding;
    let anchor = Rect::new(right - width, row.y, width, row.height);
    let popup = Popup::placed(frame, anchor, (width, height), PopupSide::Below, area);
    let style = theme
        .shape
        .floating_box(theme.raised, theme.border, scale_factor);
    let content = popup.content(&theme.shape, scale_factor);
    let text_x = content.x + padding;
    let text_width = (content.width - 2.0 * padding).max(0.0);
    let open = frame.open_box(popup.rect(), &style);
    let line = Rect::new(text_x, content.y, text_width, metrics.height);
    draw_styled_label(
        frame,
        theme,
        &filter_line,
        Point::new(text_x, content.y),
        line,
    );
    let separator = Rect::new(content.x, content.y + metrics.height, content.width, stroke);
    frame.fill_rect_over_text(separator, theme.border);
    let mut entries = Vec::new();
    for (at, action) in menu.actions.iter().enumerate() {
        let top = content.y + metrics.height + stroke + at as f32 * entry_line;
        let band = Rect::new(content.x, top, content.width, entry_line);
        if at == menu.selected {
            frame.draw_box(
                band,
                &theme.shape.highlight(theme.selected_row, scale_factor),
            );
        }
        let title = StyledText::plain(action.title.as_str(), LABEL_COLOR).with_ellipsis();
        let clip = Rect::new(text_x, top, text_width, entry_line);
        draw_styled_label(frame, theme, &title, Point::new(text_x, top), clip);
        entries.push(band);
    }
    frame.close_box(open);
    (popup.rect(), entries)
}

/// The first of `act`'s default keys, as a hint names it.
fn default_key(act: PickerAct) -> Option<Key> {
    act.default_keys()
        .first()
        .and_then(|spec| parse_key(spec).ok())
}

/// How wide the text of a picker hung from an anchor is, measured in
/// `units`: its widest row's label, description, and hint in the rows'
/// font, its heading and count in `theme`'s label font, or its prompt, as
/// each is drawn.
fn anchored_width(
    frame: &Frame,
    theme: &Theme,
    units: Units,
    view: &SessionView,
    has_icons: bool,
) -> f32 {
    let measure = |font, text: &str| {
        styled_label_width_in(frame, font, &StyledText::plain(text, QUIET_COLOR)).ceil()
    };
    let row_text = |text: &str| measure(units.rows, text);
    let icon = match has_icons {
        true => icon_rect(0.0, 0.0, units.line).width + units.icon_gap,
        false => 0.0,
    };
    let rows = view.rows.iter().map(|shown| {
        let row = &shown.row;
        let description = match row.description.is_empty() {
            true => 0.0,
            false => row_text(DESCRIPTION_GAP) + row_text(&row.description),
        };
        let hint = match row.hint.is_empty() {
            true => 0.0,
            false => units.gap + row_text(&row.hint),
        };
        let line = icon + row_text(&row.label) + description + hint;
        line.max(icon + row_text(&row.detail))
    });
    let label = |text: &str| measure(frame.label_font(theme), text);
    // The widest count it can show: every match, the last of them at.
    let count = label(&format!("{0}/{0}", view.total));
    let header = label(&view.title) + units.pad + count;
    let prompt = (text::width(PROMPT) + 1) as f32 * units.col;
    rows.chain([header, prompt]).fold(0.0, f32::max)
}

/// How far a row's text sits into its band: the shape's row padding, in
/// physical pixels on a display scaled by `scale_factor`.
fn row_pad(theme: &Theme, scale_factor: f64) -> f32 {
    (f32::from(theme.shape.row_padding) * scale_factor as f32).round()
}

/// The height each line of the rows measured in `units` takes: the line
/// with the rows' padding above and below.
fn row_slot(units: Units) -> f32 {
    units.line + 2.0 * units.row_pad
}

/// How tall `row` is measured in `units`: a slot for its label, and a
/// smaller line right under it for its detail.
fn row_height(row: &Row, units: Units) -> f32 {
    let slot = row_slot(units);
    match row.detail.is_empty() {
        true => slot,
        false => slot + detail_height(units.line),
    }
}

/// How tall a section heading band of rows measured in `units` is, with a
/// small top gap above later sections.
fn section_heading_height(units: Units, scale_factor: f64, first: bool) -> f32 {
    let gap = match first {
        true => 0.0,
        false => logical(SECTION_TOP_GAP, scale_factor),
    };
    gap + row_slot(units)
}

/// How many data rows in `view` fit inside `room` pixels when section
/// headings are drawn above each section's first visible row. Past the
/// rows `view` holds, the room left counts in rows as tall as its last:
/// counted by the rows held alone, a list opening with a few would ask
/// for only those and grow a few rows each answer, filling slowly.
fn visible_rows_in_height(view: &SessionView, room: f32, units: Units, scale_factor: f64) -> usize {
    let mut used = 0.0;
    let mut last_section: Option<&str> = None;
    let mut count = 0;
    let mut last_height = row_slot(units);
    for shown in &view.rows {
        let height = row_height(&shown.row, units);
        last_height = height;
        let section = shown
            .row
            .section
            .as_deref()
            .filter(|name| last_section != Some(*name));
        let heading_h = match section {
            Some(_) => section_heading_height(units, scale_factor, used == 0.0),
            None => 0.0,
        };
        if used + heading_h + height > room {
            return count;
        }
        if let Some(name) = section {
            used += heading_h;
            last_section = Some(name);
        }
        used += height;
        count += 1;
    }
    count + ((room - used) / last_height).floor().max(0.0) as usize
}

/// How wide the label and each column of the rows on screen in `view`
/// are drawn in `font`, so they line up: each as wide as its widest, at
/// most [`COLUMN_SHARE`] of `room`; `None` while no row has columns.
fn column_widths(
    frame: &Frame,
    font: LabelFont,
    view: &SessionView,
    room: f32,
) -> Option<Vec<f32>> {
    let count = view
        .rows
        .iter()
        .map(|shown| shown.row.columns.len())
        .max()
        .filter(|count| *count > 0)?;
    let most = (room * COLUMN_SHARE).round();
    let width = |text: &str| {
        let text = StyledText::plain(text, LABEL_COLOR);
        styled_label_width_in(frame, font, &text).ceil().min(most)
    };
    let mut widths = vec![0.0_f32; count + 1];
    for shown in &view.rows {
        let row = &shown.row;
        widths[0] = widths[0].max(width(&row.label));
        for (column, text) in row.columns.iter().enumerate() {
            widths[column + 1] = widths[column + 1].max(width(text));
        }
    }
    Some(widths)
}

/// How tall a row's detail line is under labels `line` pixels high.
fn detail_height(line: f32) -> f32 {
    (line * DETAIL_SCALE).round().max(1.0)
}

/// Where an icon is drawn on the line at `top`, from `x`: a square
/// [`ICON_SHARE`] of the line tall, in its middle.
fn icon_rect(x: f32, top: f32, line_height: f32) -> Rect {
    let size = (line_height * ICON_SHARE).round();
    Rect::new(x, (top + (line_height - size) / 2.0).round(), size, size)
}

/// A section's heading among the rows, as its source names it, in its own
/// color so it never reads as one of the rows under it.
fn section_heading(name: &str, theme: &Theme) -> StyledText {
    StyledText::from(Span::new(name, SECTION_COLOR).emphasized(theme.emphasis))
}

/// `text` with the chars at `positions` (char indices, in order) in the
/// match color, the rest in `color`.
fn highlighted(text: &str, positions: &[usize], color: TextColor) -> StyledText {
    let mut styled = StyledText::new();
    let mut run = String::new();
    let mut run_lit = false;
    for (at, c) in text.chars().enumerate() {
        let lit = positions.binary_search(&at).is_ok();
        if lit != run_lit && !run.is_empty() {
            styled.push(styled_run(std::mem::take(&mut run), run_lit, color));
        }
        run_lit = lit;
        run.push(c);
    }
    if !run.is_empty() || styled.spans().is_empty() {
        styled.push(styled_run(run, run_lit, color));
    }
    styled
}

/// `text` drawn in `runs` of `(characters, color)`, the characters past
/// them in `rest`, with the chars at `positions` lit in the match color.
fn colored(text: &str, positions: &[usize], runs: &[(usize, Rgb)], rest: TextColor) -> StyledText {
    let mut colors = runs
        .iter()
        .flat_map(|&(count, color)| std::iter::repeat_n(TextColor::Rgba(Rgba::from(color)), count));
    let mut styled = StyledText::new();
    let mut run = String::new();
    let mut run_look = None;
    for (at, c) in text.chars().enumerate() {
        let lit = positions.binary_search(&at).is_ok();
        let color = colors.next().unwrap_or(rest);
        let look = (lit, color);
        if run_look.is_some_and(|before| before != look) && !run.is_empty() {
            let (lit, color) = run_look.unwrap_or(look);
            styled.push(styled_run(std::mem::take(&mut run), lit, color));
        }
        run_look = Some(look);
        run.push(c);
    }
    if let Some((lit, color)) = run_look {
        styled.push(styled_run(run, lit, color));
    }
    styled
}

/// A run of `text`: lit in the match color, its weight kept, or in
/// `color`.
fn styled_run(text: String, lit: bool, color: TextColor) -> Span {
    match lit {
        true => Span::new(text, MATCH_COLOR),
        false => Span::new(text, color),
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::offscreen;
    use crate::base::key::parse_key_sequence;
    use crate::base::theme::POPUP_TITLE_INSET_X;
    use crate::input::event::ButtonInput;
    use crate::testing::{TestWindow, drawn_text};
    use crate::widgets::picker::{
        Action, Feed, FixedSource, MatchOn, Matching, PickerMemory, Resume, Source,
    };

    /// A source of fixed rows, each running `open` and `kill`, and handing
    /// back ten times its key, plus one for `kill`.
    struct Rows(Vec<Row>);

    impl Source<u64> for Rows {
        fn id(&self) -> &'static str {
            "rows"
        }

        fn title(&self) -> String {
            "Rows".to_string()
        }

        fn matching(&self) -> Matching {
            Matching::Words(MatchOn::LABEL)
        }

        fn resume(&self) -> Resume {
            Resume::Reread
        }

        fn feed(&mut self, _query: &str) -> Feed {
            Feed::Fixed(std::mem::take(&mut self.0))
        }

        fn actions(&self, _row: RowKey) -> Vec<Action> {
            ["open", "kill"]
                .into_iter()
                .map(|id| Action {
                    button: None,
                    id: ActionId(id),
                    title: id.to_string(),
                })
                .collect()
        }

        fn run(&mut self, action: ActionId, row: RowKey, _query: &str) -> Option<u64> {
            Some(row.0 * 10 + u64::from(action == ActionId("kill")))
        }
    }

    /// [`Rows`] of source code, set on the cell grid.
    struct CodeRows(Rows);

    impl Source<u64> for CodeRows {
        fn id(&self) -> &'static str {
            self.0.id()
        }

        fn title(&self) -> String {
            self.0.title()
        }

        fn matching(&self) -> Matching {
            self.0.matching()
        }

        fn resume(&self) -> Resume {
            self.0.resume()
        }

        fn row_font(&self) -> Option<LabelFont> {
            Some(LabelFont::Cells)
        }

        fn feed(&mut self, query: &str) -> Feed {
            self.0.feed(query)
        }

        fn actions(&self, row: RowKey) -> Vec<Action> {
            self.0.actions(row)
        }

        fn run(&mut self, action: ActionId, row: RowKey, query: &str) -> Option<u64> {
            self.0.run(action, row, query)
        }
    }

    /// The view of a picker over rows labelled `labels`, keyed by their
    /// places, its rows taken in.
    fn view(labels: &[&str]) -> Picker<u64> {
        let rows = labels
            .iter()
            .zip(0..)
            .map(|(label, key)| Row::new(RowKey(key), *label))
            .collect();
        let picker = PickerSession::synchronous(Box::new(Rows(rows)), PickerMemory::default());
        let mut pick = Picker::new(picker);
        pick.about_to_wait(&mut TestWindow::new(800, 600).cx());
        pick
    }

    #[test]
    fn test_labels_and_columns_take_the_width_of_their_widest_up_to_a_share() {
        let frame = offscreen::plain_frame(800, 600);
        let theme = Theme::dark();
        let picked = |rows: Vec<Row>| {
            let picker = PickerSession::synchronous(Box::new(Rows(rows)), PickerMemory::default());
            let mut pick = Picker::new(picker);
            pick.about_to_wait(&mut TestWindow::new(800, 600).cx());
            pick
        };
        let width = |text: &str| {
            styled_label_width(&frame, &theme, &StyledText::plain(text, LABEL_COLOR)).ceil()
        };
        let pick = picked(vec![
            Row::new(RowKey(0), "a").with_columns(["long project", "x"]),
            Row::new(RowKey(1), "longer label").with_columns(["p"]),
        ]);
        let widths =
            column_widths(&frame, theme.label_font, &pick.picker.view(), 800.0).expect("columns");
        assert_eq!(
            widths,
            [width("longer label"), width("long project"), width("x")]
        );
        let narrow =
            column_widths(&frame, theme.label_font, &pick.picker.view(), 50.0).expect("columns");
        assert!(narrow.iter().all(|width| *width <= 20.0), "{narrow:?}");
        let plain = picked(vec![Row::new(RowKey(0), "a")]);
        assert_eq!(
            column_widths(&frame, theme.label_font, &plain.picker.view(), 800.0),
            None
        );
    }

    #[test]
    fn test_a_busy_row_keeps_the_picker_turning_and_none_lets_it_rest() {
        let mut idle = view(&["a", "b"]);
        assert_eq!(idle.turn_spinners(Instant::now()), None, "nothing at work");
        let rows = vec![
            Row::new(RowKey(0), "idle"),
            Row::new(RowKey(1), "working").with_busy(true),
        ];
        let picker = PickerSession::synchronous(Box::new(Rows(rows)), PickerMemory::default());
        let mut busy = Picker::new(picker);
        busy.about_to_wait(&mut TestWindow::new(800, 600).cx());
        let now = Instant::now();
        let next = busy.turn_spinners(now).expect("a spinner turns");
        assert!(next > now && next <= now + spinner::FRAME, "its next turn");
    }

    /// `pick` drawn in `frame`, as big as the frame.
    fn draw(pick: &mut Picker<u64>, frame: &mut Frame) {
        let bounds = frame.bounds();
        pick.draw(frame, bounds, &Theme::dark());
    }

    /// The replies to `pick` of `inputs`, one after the other, the picker
    /// ticked after each as an app's event loop does.
    fn send(pick: &mut Picker<u64>, inputs: &[Input]) -> Vec<Reply<u64>> {
        let mut window = TestWindow::new(800, 600);
        inputs
            .iter()
            .map(|input| {
                let reply = window.send(input, |input, cx| pick.handle(input, cx));
                pick.about_to_wait(&mut window.cx());
                reply
            })
            .collect()
    }

    /// The inputs of typing `keys`, in misty's key notation.
    fn keys(keys: &str) -> Vec<Input> {
        parse_key_sequence(keys)
            .expect("keys")
            .into_iter()
            .map(Input::Key)
            .collect()
    }

    /// A left press at `x`, `y`.
    fn press(x: f32, y: f32) -> Input {
        Input::PointerButton(ButtonInput::press(PointerButton::Left, Point::new(x, y)))
    }

    #[test]
    fn test_the_querys_caret_blinks_with_no_work_waiting() {
        let mut pick = view(&["apple"]);
        assert_eq!(
            pick.picker.tick(Instant::now()).again,
            None,
            "no work waits"
        );
        let next = pick.about_to_wait(&mut TestWindow::new(800, 600).cx());
        assert!(next.is_some(), "the caret's next blink");
    }

    #[test]
    fn test_ticks_that_take_in_only_rows_hand_the_app_nothing() {
        let mut pick = view(&["apple", "banana"]);
        send(&mut pick, &keys("a"));
        assert!(
            pick.take_tick().is_none(),
            "rows came in, nothing to carry out"
        );
    }

    #[test]
    fn test_ticks_not_taken_keep_the_first_outcome_and_the_latest_preview() {
        let tick = |outcome: Option<u64>, preview: Option<u64>| PickerTick::<u64, u64> {
            outcome,
            preview: preview.map(PreviewUpdate::Show),
            saved: None,
        };
        let merged = merge_ticks(tick(Some(1), Some(1)), tick(None, Some(2)));
        assert_eq!(merged.outcome, Some(1), "an outcome is never lost");
        assert_eq!(merged.preview, Some(PreviewUpdate::Show(2)));
        let merged = merge_ticks(tick(None, Some(1)), tick(Some(2), None));
        assert_eq!(merged.outcome, Some(2));
        assert_eq!(merged.preview, Some(PreviewUpdate::Show(1)), "kept");
    }

    #[test]
    fn test_typing_filters_and_enter_runs_the_selected_rows_first_action() {
        let mut pick = view(&["apple", "banana", "plum"]);
        send(&mut pick, &keys("a n"));
        assert_eq!(pick.picker().view().matched, 1, "only banana holds an");
        assert_eq!(send(&mut pick, &keys("RET")), [Reply::Run(10)]);
    }

    #[test]
    fn test_the_action_menu_opens_on_f4_and_runs_the_entry_clicked() {
        let mut frame = offscreen::plain_frame(800, 600);
        let mut pick = view(&["apple"]);
        send(&mut pick, &keys("<f4>"));
        draw(&mut pick, &mut frame);
        let layout = pick.layout.clone().expect("drawn");
        assert_eq!(layout.menu_rows.len(), 2, "open and kill");
        let kill = layout.menu_rows[1];
        assert_eq!(
            send(&mut pick, &[press(kill.x + 2.0, kill.y + 2.0)]),
            [Reply::Run(1)]
        );
    }

    #[test]
    fn test_the_action_menu_hangs_at_the_row_s_right_end_with_entries_as_tall_as_rows() {
        let mut frame = offscreen::plain_frame(800, 600);
        let mut pick = view(&["apple"]);
        send(&mut pick, &keys("<f4>"));
        draw(&mut pick, &mut frame);
        let layout = pick.layout.clone().expect("drawn");
        let (row, menu) = (layout.rows[0], layout.menu.expect("open"));
        assert!(
            menu.y >= row.y + row.height,
            "under the row: {menu:?} {row:?}"
        );
        assert!(
            menu.x + menu.width <= row.x + row.width
                && menu.x + menu.width > row.x + row.width / 2.0,
            "at the row's right end: {menu:?} {row:?}"
        );
        let space = label_space(&frame, &Theme::dark());
        assert!(
            menu.width >= MENU_MIN_WIDTH_SPACES * space,
            "never narrower than the least"
        );
        for entry in &layout.menu_rows {
            assert!(entry.height >= row.height, "as tall as a row");
        }
    }

    #[test]
    fn test_a_boxed_query_is_a_field_s_height_and_takes_the_line_under_the_heading_only_if_filled()
    {
        // The line along the heading's bottom, if drawn: as wide as the strip.
        let heading_line = |style: QueryStyle, filled: bool| {
            let theme = Theme {
                filled_headers: filled,
                ..Theme::dark()
            };
            let mut frame = offscreen::plain_frame(800, 600);
            let mut pick = view(&["apple", "banana"]).with_query_style(style);
            let bounds = frame.bounds();
            pick.draw(&mut frame, bounds, &theme);
            let strip = pick.layout.clone().expect("drawn").heading;
            let border = Rgba::from(theme.border);
            let line = frame.overlay.quads().any(|quad| {
                quad.color == border
                    && quad.rect.width == strip.width
                    && quad.rect.y + quad.rect.height == strip.y + strip.height
            });
            (line, frame)
        };
        assert!(
            !heading_line(QueryStyle::Field, false).0,
            "the box's border sets it off"
        );
        assert!(
            heading_line(QueryStyle::Prompt, false).0,
            "a prompt line takes it"
        );
        assert!(
            heading_line(QueryStyle::Field, true).0,
            "a filled heading takes it"
        );

        let (_, frame) = heading_line(QueryStyle::Field, false);
        let accent = Rgba::from(Theme::dark().accent);
        let field = frame
            .overlay
            .quads()
            .find(|quad| quad.border.is_some_and(|border| border.color == accent))
            .expect("the query's box");
        let height = framed_height(frame.cell_metrics().height, frame.scale_factor());
        assert_eq!(field.rect.height, height, "a text field's height");
    }

    #[test]
    fn test_a_boxed_query_starts_where_the_rows_text_starts() {
        let mut pick = view(&["kiwi", "lime"]).with_query_style(QueryStyle::Field);
        send(&mut pick, &keys("k i w i"));
        pick.about_to_wait(&mut TestWindow::new(800, 600).cx());
        let mut frame = offscreen::plain_frame(800, 600);
        draw(&mut pick, &mut frame);
        let starts: Vec<f32> = [&frame.draw, &frame.overlay]
            .into_iter()
            .flat_map(|layer| layer.text())
            .filter(|segment| {
                segment
                    .runs
                    .iter()
                    .map(|run| run.text.as_str())
                    .collect::<String>()
                    == "kiwi"
            })
            .map(|segment| segment.origin.x)
            .collect();
        let [query, row] = starts[..] else {
            panic!("the query and its row: {starts:?}");
        };
        assert!((query - row).abs() <= 1.0, "query at {query}, row at {row}");
    }

    #[test]
    fn test_a_boxed_query_lowers_the_rows_by_its_box_and_gap_and_they_still_take_clicks() {
        let mut frame = offscreen::plain_frame(800, 600);
        let line = frame.cell_metrics().height;
        // How far below the heading the first row starts.
        let mut rows_below = |style: QueryStyle| {
            let mut pick = view(&["apple", "banana"]).with_query_style(style);
            draw(&mut pick, &mut frame);
            let layout = pick.layout.clone().expect("drawn");
            (layout.rows[0].y - layout.heading.y, pick, layout.rows[1])
        };
        let (prompt, _, _) = rows_below(QueryStyle::Prompt);
        let (field, mut pick, banana) = rows_below(QueryStyle::Field);
        let top = logical(FIELD_TOP, frame.scale_factor());
        let boxed = framed_height(line, frame.scale_factor()) + field_gap(line) + top;
        assert_eq!(field - prompt, boxed - line);
        let on_banana = press(banana.x + 4.0, banana.y + 4.0);
        assert_eq!(send(&mut pick, &[on_banana]), [Reply::Run(10)]);
    }

    #[test]
    fn test_rows_take_the_shapes_row_padding_and_the_grid_sets_them_close() {
        let mut frame = offscreen::plain_frame(800, 600);
        let line = frame.cell_metrics().height;
        let mut row_height = |theme: &Theme| {
            let mut pick = view(&["apple", "banana"]);
            let bounds = frame.bounds();
            pick.draw(&mut frame, bounds, theme);
            pick.layout.clone().expect("drawn").rows[0].height
        };
        let modern = Theme::dark();
        let padding = f32::from(modern.shape.row_padding);
        assert_eq!(row_height(&modern), line + 2.0 * padding);
        assert_eq!(row_height(&Theme::dark().with_grid_look()), line);
        let rows = vec![Row::new(RowKey(0), "fn main() {}")];
        let source = Box::new(CodeRows(Rows(rows)));
        let mut code = Picker::new(PickerSession::synchronous(source, PickerMemory::default()));
        code.about_to_wait(&mut TestWindow::new(800, 600).cx());
        let bounds = frame.bounds();
        code.draw(&mut frame, bounds, &modern);
        let tight = f32::from(modern.shape.code_row_padding());
        assert!(tight < padding, "code sits closer than labels");
        assert_eq!(
            code.layout.clone().expect("drawn").rows[0].height,
            line + 2.0 * tight
        );
    }

    #[test]
    fn test_a_detail_sits_close_under_its_label_and_as_many_rows_fill_the_same_box() {
        let mut frame = offscreen::plain_frame(800, 600);
        let theme = Theme::dark();
        let slot = row_slot(Units::new(&frame, &theme, theme.label_font));
        let mut drawn = |rows: Vec<Row>| {
            let picker = PickerSession::synchronous(Box::new(Rows(rows)), PickerMemory::default());
            let mut pick = Picker::new(picker);
            pick.about_to_wait(&mut TestWindow::new(800, 600).cx());
            let bounds = frame.bounds();
            pick.draw(&mut frame, bounds, &theme);
            let layout = pick.layout.clone().expect("drawn");
            (layout.rows, layout.popup.height)
        };
        let plain = (0..40).map(|key| Row::new(RowKey(key), "label")).collect();
        let detailed = (0..40)
            .map(|key| Row::new(RowKey(key), "label").with_detail("detail"))
            .collect();
        let (plain_rows, plain_height) = drawn(plain);
        let (detailed_rows, detailed_height) = drawn(detailed);
        let height = detailed_rows[0].height;
        assert!(
            height > slot && height < 2.0 * slot,
            "{height} between one slot and two"
        );
        assert!(
            detailed_rows.len() > plain_rows.len() / 2,
            "more than half as many rows"
        );
        assert!(
            plain_height - detailed_height < height,
            "the box less than a row shorter"
        );
    }

    #[test]
    fn test_a_picker_given_a_window_share_takes_it_in_the_middle_grown_to_a_whole_row() {
        let mut frame = offscreen::plain_frame(800, 600);
        let slot = row_slot(Units::new(&frame, &Theme::dark(), LabelFont::Proportional));
        let mut pick = view(&["apple", "banana"]).with_window_share(0.7, 0.6);
        draw(&mut pick, &mut frame);
        let popup = popup(&pick);
        assert_eq!(popup.width, 560.0);
        let grown = popup.height - 360.0;
        assert!(
            grown > 0.0 && grown < slot,
            "grown to the row that partly fit"
        );
        let middle = 120.0 + ((360.0 - popup.height) / 2.0).round();
        assert_eq!((popup.x, popup.y), (120.0, middle), "centered both ways");
    }

    #[test]
    fn test_moving_down_a_list_of_more_lines_than_the_default_keeps_to_the_drawn_rows() {
        // Each move told the session the list showed the default twelve
        // lines and each frame the lines it drew, so the session fetched
        // its rows twice a key and scrolled a row short of the bottom.
        let labels: Vec<String> = (0..60).map(|at| format!("row {at}")).collect();
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let mut frame = offscreen::plain_frame(800, 900);
        let mut pick = view(&labels).with_window_share(0.7, 0.9);
        draw(&mut pick, &mut frame);
        let lines = pick.lines;
        assert!(lines > VISIBLE_LINES, "{lines} lines");
        for _ in 0..lines + 3 {
            pick.act(PickerAct::Next);
            pick.about_to_wait(&mut TestWindow::new(800, 900).cx());
            draw(&mut pick, &mut frame);
        }
        let shown = pick.picker().view();
        assert_eq!(shown.selected, Some(lines - 1), "on the last row drawn");
    }

    #[test]
    fn test_the_app_sets_how_many_rows_a_picker_shows_and_how_wide_it_is() {
        let labels: Vec<String> = (0..60).map(|at| format!("row {at}")).collect();
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let mut frame = offscreen::plain_frame(1200, 900);
        let mut default = view(&labels);
        draw(&mut default, &mut frame);
        let mut taller = view(&labels).with_rows(20);
        draw(&mut taller, &mut frame);
        assert_eq!(default.lines, VISIBLE_LINES);
        assert_eq!(taller.lines, 20, "the rows asked");
        let width = |pick: &Picker<u64>| pick.layout.as_ref().expect("drawn").popup.width;
        let mut half = view(&labels).with_width(Extent::Fraction(0.5));
        draw(&mut half, &mut frame);
        assert!(
            width(&half) < width(&default),
            "{} under {}",
            width(&half),
            width(&default)
        );
        assert!(width(&half) >= 600.0, "half the window, its padding beside");
    }

    #[test]
    fn test_a_row_s_band_sits_evenly_in_a_box_of_any_width() {
        // A box whose width is no whole number of columns left the remainder
        // all on the right of the rows, past a column of padding the left
        // did not have.
        for share in [0.7, 0.71, 0.733] {
            let mut frame = offscreen::plain_frame(800, 600);
            let mut pick = view(&["apple", "banana"]).with_window_share(share, 0.6);
            draw(&mut pick, &mut frame);
            let popup = popup(&pick);
            let row = pick.layout.clone().expect("drawn").rows[0];
            let left = row.x - popup.x;
            let right = popup.x + popup.width - (row.x + row.width);
            assert!((left - right).abs() < 1.0, "{left} and {right} at {share}");
        }
    }

    #[test]
    fn test_the_icon_column_stays_when_the_query_filters_the_icons_out() {
        let rows = vec![
            Row::new(RowKey(0), "apple").with_icon("file"),
            Row::new(RowKey(1), "banana"),
        ];
        let picker = PickerSession::synchronous(Box::new(Rows(rows)), PickerMemory::default());
        let mut pick = Picker::new(picker);
        pick.about_to_wait(&mut TestWindow::new(800, 600).cx());
        let mut frame = offscreen::plain_frame(800, 600);
        draw(&mut pick, &mut frame);
        send(&mut pick, &keys("b a n"));
        draw(&mut pick, &mut frame);
        let view = pick.picker.view();
        assert!(
            view.rows.iter().all(|shown| shown.row.icon.is_none()),
            "only banana left"
        );
        assert!(
            pick.icon_column(&view),
            "the column kept, so banana does not jump left"
        );
    }

    #[test]
    fn test_rows_take_their_own_font_and_the_heading_its_inset_in_the_labels() {
        let segment = |frame: &Frame, text: &str| {
            frame
                .overlay
                .text()
                .iter()
                .find(|segment| segment.runs.iter().any(|run| run.text.contains(text)))
                .cloned()
                .expect("drawn")
        };
        let mut frame = offscreen::plain_frame(800, 600);
        let mut pick = view(&["fn main"]);
        draw(&mut pick, &mut frame);
        assert!(
            segment(&frame, "fn main").wrap.is_some(),
            "a label, as the theme's"
        );
        let strip = pick.layout.clone().expect("drawn").heading;
        let inset = segment(&frame, "Rows").origin.x - strip.x;
        assert_eq!(
            inset,
            logical(POPUP_TITLE_INSET_X, 1.0),
            "pixels, not a cell"
        );
        let mut frame = offscreen::plain_frame(800, 600);
        let rows = vec![Row::new(RowKey(0), "fn main")];
        let source = Box::new(CodeRows(Rows(rows)));
        let mut code = Picker::new(PickerSession::synchronous(source, PickerMemory::default()));
        code.about_to_wait(&mut TestWindow::new(800, 600).cx());
        draw(&mut code, &mut frame);
        assert!(
            segment(&frame, "fn main").wrap.is_none(),
            "on the cell grid"
        );
        assert!(
            segment(&frame, "Rows").wrap.is_some(),
            "the heading stays a label"
        );
        let mut frame = offscreen::plain_frame(800, 600);
        let mut grid = view(&["fn main"]);
        let bounds = frame.bounds();
        grid.draw(&mut frame, bounds, &Theme::dark().with_grid_look());
        let strip = grid.layout.clone().expect("drawn").heading;
        let inset = segment(&frame, "Rows").origin.x - strip.x;
        assert_eq!(
            inset,
            frame.cell_metrics().width.round(),
            "a cell on the grid"
        );
    }

    #[test]
    fn test_the_drawn_area_is_the_box_once_drawn() {
        let mut pick = view(&["apple"]);
        assert_eq!(pick.drawn_area(), None, "nothing before the first frame");
        let mut frame = offscreen::plain_frame(800, 600);
        draw(&mut pick, &mut frame);
        let popup = pick.layout.clone().expect("drawn").popup;
        assert_eq!(pick.drawn_area(), Some(popup));
    }

    #[test]
    fn test_a_click_on_a_row_runs_it_and_outside_closes() {
        let mut frame = offscreen::plain_frame(800, 600);
        let mut pick = view(&["apple", "banana"]);
        draw(&mut pick, &mut frame);
        let banana = pick.layout.clone().expect("drawn").rows[1];
        let on_banana = press(banana.x + 4.0, banana.y + 4.0);
        assert_eq!(send(&mut pick, &[on_banana]), [Reply::Run(10)]);
        assert_eq!(send(&mut pick, &[press(2.0, 590.0)]), [Reply::Close]);
    }

    /// [`Rows`] whose query line says what to type.
    struct HintedRows(Rows);

    impl Source<u64> for HintedRows {
        fn id(&self) -> &'static str {
            self.0.id()
        }

        fn title(&self) -> String {
            self.0.title()
        }

        fn placeholder(&self) -> String {
            "Type to filter".to_string()
        }

        fn matching(&self) -> Matching {
            self.0.matching()
        }

        fn resume(&self) -> Resume {
            self.0.resume()
        }

        fn feed(&mut self, query: &str) -> Feed {
            self.0.feed(query)
        }

        fn actions(&self, row: RowKey) -> Vec<Action> {
            self.0.actions(row)
        }

        fn run(&mut self, action: ActionId, row: RowKey, query: &str) -> Option<u64> {
            self.0.run(action, row, query)
        }
    }

    #[test]
    fn test_the_placeholder_starts_clear_of_the_query_s_caret() {
        let mut frame = offscreen::plain_frame(800, 600);
        let rows = HintedRows(Rows(vec![Row::new(RowKey(0), "apple")]));
        let picker = PickerSession::synchronous(Box::new(rows), PickerMemory::default());
        let mut pick = Picker::new(picker);
        pick.about_to_wait(&mut TestWindow::new(800, 600).cx());
        draw(&mut pick, &mut frame);
        let texts = drawn_text(&frame);
        let at = texts
            .iter()
            .position(|text| text == "Type to filter")
            .expect("the placeholder is drawn");
        let segments: Vec<_> = [&frame.draw, &frame.overlay]
            .into_iter()
            .flat_map(|layer| layer.text())
            .collect();
        let hint = segments[at].origin.x;
        let caret = pick.picker.field_mut().cursor_area().expect("drawn").x;
        let width = crate::widgets::text_field::CARET_WIDTH;
        assert!(
            hint >= caret + width + 2.0,
            "the hint at {hint}, the caret at {caret}"
        );
    }

    #[test]
    fn test_the_hints_line_names_the_keys_the_picker_offers() {
        let mut frame = offscreen::plain_frame(800, 600);
        let mut pick = view(&["apple"]);
        draw(&mut pick, &mut frame);
        let text = drawn_text(&frame).join("");
        assert!(text.contains("<f4> "), "{text}");
        assert!(text.contains("actions"), "{text}");
        assert!(text.contains("save"), "{text}");
        assert!(!text.contains("preview"), "no panel to show: {text}");
    }

    #[test]
    fn test_an_app_with_its_own_keymap_names_its_keys_in_the_hints_line() {
        let mut frame = offscreen::plain_frame(800, 600);
        let mut pick = view(&["apple"]).without_default_keys();
        pick.set_hint_key(PickerAct::Save, "F3");
        draw(&mut pick, &mut frame);
        let text = drawn_text(&frame).join("");
        assert!(text.contains("F3 "), "{text}");
        assert!(!text.contains("<f4>"), "no default named: {text}");
    }

    #[test]
    fn test_an_app_with_its_own_keymap_turns_the_defaults_off() {
        let mut pick = view(&["apple", "banana"]).without_default_keys();
        send(&mut pick, &keys("C-n"));
        assert_eq!(pick.picker().view().selected, Some(0), "C-n is no act");
        assert_eq!(pick.act(PickerAct::Next), Reply::Consumed);
        assert_eq!(pick.act(PickerAct::Accept), Reply::Run(10));
    }

    #[test]
    fn test_an_anchored_picker_hangs_under_its_anchor_as_tall_as_its_rows() {
        let mut frame = offscreen::plain_frame(800, 600);
        let anchor = Rect::new(40.0, 100.0, 300.0, 20.0);
        let mut pick = view(&["Copy", "Rename", "Delete"]).with_anchor(anchor);
        draw(&mut pick, &mut frame);
        let layout = pick.layout.clone().expect("drawn");
        assert_eq!(
            (layout.popup.x, layout.popup.y),
            (40.0, 120.0),
            "under the row"
        );
        assert_eq!(layout.rows.len(), 3);
        assert!(
            layout.popup.width < 300.0,
            "as wide as its widest: {:?}",
            layout.popup
        );
        // As wide as its text measures, not rounded up to whole columns.
        let theme = Theme::dark();
        let units = pick.units(&frame, &theme);
        let view = pick.picker().view();
        let text = anchored_width(&frame, &theme, units, &view, pick.icon_column(&view));
        let inset = Popup::inset(&theme.shape, frame.scale_factor());
        let width = (text + 2.0 * (units.pad + inset)).ceil();
        assert_eq!(layout.popup.width, width, "its measured text and margins");
        send(&mut pick, &keys("r e"));
        draw(&mut pick, &mut frame);
        let popup = pick.layout.expect("drawn").popup;
        assert_eq!(popup, layout.popup, "filtering keeps its size");
    }

    /// The box `pick` was last drawn in.
    fn popup(pick: &Picker<u64>) -> Rect {
        pick.layout.as_ref().expect("drawn").popup
    }

    /// The pointer moved to `x`, `y`.
    fn moved(x: f32, y: f32) -> Input {
        Input::PointerMoved(Point::new(x, y))
    }

    /// The left button let go at `x`, `y`.
    fn release(x: f32, y: f32) -> Input {
        let press = ButtonInput::press(PointerButton::Left, Point::new(x, y));
        Input::PointerButton(ButtonInput {
            pressed: false,
            ..press
        })
    }

    #[test]
    fn test_a_docked_picker_spans_its_panes_bottom_and_a_filling_one_its_rect() {
        let mut frame = offscreen::plain_frame(800, 600);
        let pane = Rect::new(100.0, 50.0, 500.0, 500.0);
        let mut pick = view(&["a", "b"]);
        pick.set_placement(PickerPlacement::DockedBottom(pane));
        draw(&mut pick, &mut frame);
        let docked = popup(&pick);
        assert_eq!((docked.x, docked.width), (pane.x, pane.width));
        assert_eq!(
            docked.y + docked.height,
            pane.y + pane.height,
            "on its bottom"
        );
        let card = Rect::new(200.0, 100.0, 300.0, 250.0);
        pick.set_placement(PickerPlacement::Filling(card));
        draw(&mut pick, &mut frame);
        assert_eq!(popup(&pick), card);
        assert!(pick.picker().view().rows.len() <= 2);
    }

    #[test]
    fn test_the_heading_moves_the_picker_and_the_grip_resizes_it() {
        // Room under the box for the row it grows to.
        let mut frame = offscreen::plain_frame(800, 800);
        let mut pick = view(&["a", "b"]);
        draw(&mut pick, &mut frame);
        let before = popup(&pick);
        let heading = pick.layout.as_ref().expect("drawn").heading;
        let (x, y) = (heading.x + 4.0, heading.y + 2.0);
        send(
            &mut pick,
            &[
                press(x, y),
                moved(x + 30.0, y + 20.0),
                release(x + 30.0, y + 20.0),
            ],
        );
        draw(&mut pick, &mut frame);
        let moved_box = popup(&pick);
        assert_eq!(
            (moved_box.x, moved_box.y),
            (before.x + 30.0, before.y + 20.0)
        );
        let grip = pick.layout.as_ref().expect("drawn").grip.expect("a grip");
        let (x, y) = (grip.x + 1.0, grip.y + 1.0);
        send(
            &mut pick,
            &[
                press(x, y),
                moved(x + 40.0, y + 60.0),
                release(x + 40.0, y + 60.0),
            ],
        );
        draw(&mut pick, &mut frame);
        let resized = popup(&pick);
        let slot = row_slot(Units::new(&frame, &Theme::dark(), LabelFont::Proportional));
        let asked = moved_box.height + 60.0;
        assert_eq!(resized.width, moved_box.width + 40.0);
        assert!(
            resized.height > asked && resized.height - asked < slot,
            "grown to the row that partly fit"
        );
        assert!(
            pick.picker().view().rows.len() <= 2,
            "only two rows to show however tall"
        );
    }

    #[test]
    fn test_clicking_the_header_close_button_closes_the_picker() {
        let mut frame = offscreen::plain_frame(800, 600);
        let mut pick = view(&["a", "b"]);
        draw(&mut pick, &mut frame);
        let close = pick
            .layout
            .as_ref()
            .expect("drawn")
            .close
            .expect("a close button");
        let reply = send(
            &mut pick,
            &[press(
                close.x + close.width / 2.0,
                close.y + close.height / 2.0,
            )],
        );
        assert_eq!(reply, [Reply::Close]);
        assert!(pick.grab.is_none(), "clicking close must not start a drag");

        let id = FocusId::new("picker");
        assert_eq!(
            pick.access_action(id, AccessAction::Click(id.child(CLOSE_NODE))),
            Reply::Close
        );
    }

    #[test]
    fn test_a_description_takes_its_color_runs_and_keeps_its_matches_lit() {
        let (red, blue) = (Rgb::new(255, 0, 0), Rgb::new(0, 0, 255));
        let styled = colored("let x", &[4], &[(3, red), (1, blue)], QUIET_COLOR);
        let runs: Vec<(&str, TextColor, bool)> = styled
            .spans()
            .iter()
            .map(|span| (span.text.as_str(), span.color, span.bold))
            .collect();
        assert_eq!(
            runs,
            [
                ("let", TextColor::Rgba(Rgba::from(red)), false),
                (" ", TextColor::Rgba(Rgba::from(blue)), false),
                ("x", MATCH_COLOR, false),
            ]
        );
    }

    #[test]
    fn test_room_past_the_rows_held_counts_in_rows_so_a_list_opens_full() {
        let rows = (0..3)
            .map(|i| Row::new(RowKey(i), format!("row {i}")).with_section("Files"))
            .collect();
        let source = FixedSource::<u64>::new("t", "T", rows, "Open", |key| Some(key.0));
        let mut session =
            PickerSession::<u64, ()>::synchronous(Box::new(source), PickerMemory::default());
        session.settle(std::time::Duration::ZERO);
        let view = session.view();
        assert_eq!(view.rows.len(), 3);
        let window = TestWindow::new(800, 600);
        let frame = window.frame();
        let theme = Theme::dark();
        let units = Units::new(&frame, &theme, LabelFont::Proportional);
        let slot = row_slot(units);
        let heading = section_heading_height(units, frame.scale_factor(), true);
        let room = heading + 20.0 * slot;
        assert_eq!(
            visible_rows_in_height(&view, room, units, frame.scale_factor()),
            20,
            "the three held and seventeen more, not three"
        );
    }

    #[test]
    fn test_rows_arriving_in_stages_fill_the_list_in_one_frame() {
        use crate::widgets::picker::harness::{self, FakeSource};
        let labels: Vec<String> = (0..60).map(|i| format!("file {i}")).collect();
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let theme = Theme::dark();
        let window = TestWindow::new(800, 600);
        let shown = |pick: &mut Picker<harness::FakeOutcome, String>| {
            pick.draw(
                &mut window.frame(),
                Rect::new(0.0, 0.0, 800.0, 600.0),
                &theme,
            );
            pick.picker().view().rows.len()
        };
        // All at once: how many rows fill the list.
        let (source, feed) = FakeSource::stream();
        feed.send_batch(harness::sectioned_batch("Files", &labels, 0, true));
        let mut whole = harness::open(source);
        whole.settle(std::time::Duration::ZERO);
        let mut whole = Picker::new(whole);
        let fits = shown(&mut whole);
        assert!(fits > 4 && fits < 60, "a list's worth: {fits}");
        // The first answer holds three; the rest come in the next.
        let (source, feed) = FakeSource::stream();
        feed.send_batch(harness::sectioned_batch("Files", &labels[..3], 0, false));
        let mut staged = harness::open(source);
        staged.settle(std::time::Duration::ZERO);
        let mut staged = Picker::new(staged);
        assert_eq!(shown(&mut staged), 3, "the first answer, drawn");
        feed.send_batch(harness::sectioned_batch("Files", &labels[3..], 3, true));
        let _ = staged.picker_mut().tick(Instant::now());
        assert_eq!(
            shown(&mut staged),
            fits,
            "full after one answer, not a few rows a frame"
        );
    }

    #[test]
    fn test_a_section_heading_keeps_its_case_in_the_section_color() {
        let heading = section_heading("Files", &Theme::dark());
        let span = &heading.spans()[0];
        assert_eq!(span.text, "Files");
        assert_eq!(span.color, SECTION_COLOR);
        assert_ne!(SECTION_COLOR, LABEL_COLOR, "apart from the rows' labels");
    }

    #[test]
    fn test_matched_runs_are_lit_and_the_rest_left_plain() {
        let styled = highlighted("picker", &[0, 1, 4], LABEL_COLOR);
        let runs: Vec<(&str, TextColor, bool)> = styled
            .spans()
            .iter()
            .map(|span| (span.text.as_str(), span.color, span.bold))
            .collect();
        assert_eq!(
            runs,
            [
                ("pi", MATCH_COLOR, false),
                ("ck", LABEL_COLOR, false),
                ("e", MATCH_COLOR, false),
                ("r", LABEL_COLOR, false),
            ],
            "lit by color alone, never bold"
        );
        assert_eq!(highlighted("é漢x", &[1], LABEL_COLOR).spans()[1].text, "漢");
        assert_eq!(highlighted("", &[], LABEL_COLOR).spans().len(), 1);
    }
}
