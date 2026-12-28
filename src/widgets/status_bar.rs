//! [`StatusBar`]: the one-line bar along the bottom of a window, showing
//! what the app hands it each frame in a [`StatusLine`], and the messages
//! and tasks of the window's [`Notifier`].
//!
//! From the left: a [`ModeBadge`] when the app is in a mode worth naming,
//! the keys of a pending sequence or count, the left segments (a project, a
//! branch), then the primary text (a location, a title), the one part that
//! is cut, with an ellipsis, when room runs out, and the segments that follow
//! it ([`StatusLine::with_after_primary`]), never cut. A prompt being typed into
//! the bar ([`StatusLine::with_prompt`]) takes the primary text's place,
//! its caret drawn where it is, in the frame's label font as the rest.
//! The right segments (counts, a position) sit at the right edge and are never cut: when they do not all fit, the leftmost go first.
//! A right segment ([`StatusSegment`]) may show an icon before its text,
//! which is any [`AnyIcon`]. A segment marked stale ([`StatusSegment::with_stale`]), what it
//! says perhaps out of date, is drawn dimmed. One given an id is clickable: it lights
//! under the pointer, and a click on it answers
//! [`StatusBarResponse::Clicked`] with its id, for the app to act on (open
//! a picker of branches, cycle the line endings). One only named
//! ([`StatusSegment::with_name`]) neither lights nor takes clicks: the app
//! reads which it is under the pointer, for its tooltip.
//!
//! Everything on the bar is set upright at the regular weight, its color
//! alone telling one part from another: what the app hands it as bold or
//! italic is drawn plain, and its own messages, prompt label, and mode
//! badge are never stressed.
//!
//! The notifier's newest toast its routing puts on the status bar takes
//! the primary text's place while it lasts; the line is passed in on every
//! draw, so nothing the app changed under it is lost. While tasks run,
//! their item shows where the app put [`StatusSegment::progress`], on
//! either side or after the primary text, and nowhere if it put none: a
//! spinner, the oldest task's title and step, and how far it has come, or
//! how many run; a click on it
//! answers [`StatusBarResponse::Progress`], for the app to show the tasks
//! as cards ([`Notifier::show_task_cards`]). While the oldest task may be
//! stopped, a stop button (a cross) follows the item, and a click on it
//! answers [`StatusBarResponse::CancelTask`] with the task, for the app to
//! stop its work as a card's Cancel button does. The spinner turns on the event
//! loop's deadlines: the lent bar's [`Widget::about_to_wait`] returns when
//! it turns next, and it stands still while motion is reduced
//! ([`Frame::reduced_motion`]).
//!
//! [`StatusBar::access`] describes the bar to screen readers, which read
//! the notifier's messages out as they come and the rest only when asked;
//! [`StatusBar::access_action`] answers their clicks.

use std::borrow::Cow;
use std::time::Instant;

use accesskit::{Action, Live, Node, Role as AccessRole};

use super::super::app::access::AccessAction;
use super::super::app::context::EventCx;
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::widget::{Lent, Response, Widget};
use super::super::base::clock;
use super::super::base::color::Rgb;
use super::super::base::geometry::{Point, Rect};
use super::super::base::look::{Interaction, Role};
use super::super::base::spinner;
use super::super::base::strings;
use super::super::base::styled::{Span, StyledText};
use super::super::base::text;
use super::super::base::theme::{Theme, ThemeToken};
use super::super::input::event::{Input, PointerButton};
use super::super::render::any_icon::{AnyIcon, IconPaint};
use super::super::render::font::CellMetrics;
use super::super::render::icon::{Icon, logical, spinner_frame};
use super::super::render::image::Svg;
use super::super::widgets::label::{draw_styled_label, label_space, styled_label_width};
use crate::base::notice::{Notifier, ProgressId, Severity, Task, Toast, ToastId};

// ========================================================================
// Constants
// ========================================================================

/// The space above and below the bar's text, in logical pixels.
const PADDING_Y: f32 = 3.0;

/// The thickness of the line along the bar's top, in logical pixels.
const STROKE: f32 = 1.0;

/// The space at each end of the bar, in [`label_space`] units.
const EDGE_SPACES: f32 = 1.0;

/// The space between two parts on the left, in [`label_space`] units.
const LEFT_GAP_SPACES: f32 = 2.0;

/// The space between two right segments, in [`label_space`] units.
const RIGHT_GAP_SPACES: f32 = 2.0;

/// The thickness of a prompt's caret, in logical pixels.
const CARET: f32 = 2.0;

/// The space at each side of a mode badge's label, in [`label_space`]
/// units.
const BADGE_PADDING_SPACES: f32 = 1.0;

/// The space between a segment's icon and its text, in [`label_space`]
/// units; a segment with no text has none.
const ICON_GAP_SPACES: f32 = 0.5;

/// The icon's side as a share of the cell height.
const ICON_SHARE: f32 = 0.75;

/// The id of the progress item's segment, which no app segment takes.
const PROGRESS_SEGMENT: &str = StatusSegment::PROGRESS_ID;
const CANCEL_TASK_SEGMENT: &str = StatusSegment::CANCEL_TASK_ID;

/// What stands between a task's title and its step on the progress item.
const STEP_SEPARATOR: &str = " \u{00b7} ";

/// How many percent a whole task is.
const PERCENT: f32 = 100.0;

/// The opacity a stale segment's icon in its own colors is drawn at; a
/// tinted icon takes the muted color instead.
const STALE_ICON_OPACITY: f32 = 0.5;

/// The child of the bar's node that its clickable segments' nodes are named
/// under; far past the parts' own places, which name the rest.
const BUTTON_NODES: u64 = 1 << 32;

/// The child of the bar's node that the notifier's messages are named
/// under.
const MESSAGE_NODES: u64 = BUTTON_NODES + 1;

// ========================================================================
// Data Structures
// ========================================================================

/// A window's status bar. The app owns it and draws it with the frame's
/// [`StatusLine`] and the window's [`Notifier`], offering it the window's
/// pointer input for its clickable segments.
#[derive(Clone, Debug, Default)]
pub struct StatusBar {
    /// The theme color the bar is filled with, or `None` for the bars'
    /// surface color.
    background: Option<ThemeToken>,
    /// The bar as last drawn, or `None` before the first frame.
    bar: Option<Rect>,
    /// The task the stop button stood for in the last frame drawn, or
    /// `None` while the oldest task may not be stopped.
    cancellable: Option<ProgressId>,
    /// Each clickable segment shown in the last frame drawn, by id, with
    /// where it is.
    clickable: Vec<(&'static str, Rect)>,
    /// Each segment only named shown in the last frame drawn, by name, with
    /// where it is.
    named: Vec<(&'static str, Rect)>,
    /// Each part shown in the last frame drawn, left to right, for screen
    /// readers.
    parts: Vec<Part>,
    /// The segment under the pointer, clickable or named, by id.
    hovered: Option<&'static str>,
    /// The clickable segment pressed and not yet released, by id.
    pressed: Option<&'static str>,
}

/// A part of the bar as last drawn, for screen readers.
#[derive(Clone, Debug, PartialEq)]
struct Part {
    /// What it is.
    kind: PartKind,
    /// Where it is.
    rect: Rect,
    /// All it says, whole even where the bar cuts it; empty for an icon
    /// alone.
    said: String,
}

/// What a [`Part`] is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PartKind {
    /// The clickable segment with this id.
    Button(&'static str),
    /// This message of the notifier.
    Message(ToastId, Severity),
    /// The segment only named so.
    Named(&'static str),
    /// Any other text.
    Text,
}

/// What became of an input offered to a [`StatusBar`].
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[non_exhaustive]
pub enum StatusBarResponse {
    /// The segment with this id was clicked: do what it stands for.
    Clicked(&'static str),
    /// The progress item was clicked: show the tasks as cards.
    Progress,
    /// The stop button after the progress item was clicked: stop this
    /// task's work.
    CancelTask(ProgressId),
    /// The bar used the event; the app should not act on it again.
    Handled,
    /// The event is not the bar's; the app handles it as usual.
    Ignored,
}

/// What the bar shows in one frame, built fresh by the app from its state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StatusLine {
    /// The segments right after the primary text, left to right, never
    /// cut.
    after: Vec<StatusSegment>,
    /// The mode named at the left, or `None` in the app's default mode.
    mode: Option<ModeBadge>,
    /// The segments at the left, after the mode and the pending keys, left
    /// to right, never cut.
    left: Vec<StatusSegment>,
    /// The keys typed so far of a pending sequence or count, or `None`.
    pending: Option<String>,
    /// The text cut to fit the room the rest leaves.
    primary: StyledText,
    /// A prompt being typed into the bar, in the primary text's place.
    prompt: Option<StatusPrompt>,
    /// The segments at the right edge, left to right, never cut.
    right: Vec<StatusSegment>,
}

/// A prompt typed into a [`StatusLine`]: what it asks, what is typed, and
/// where the caret is. Made with [`StatusLine::with_prompt`] and read back
/// with [`StatusLine::prompt`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StatusPrompt {
    /// The caret, in characters into `text`.
    caret: usize,
    /// What it asks (`Rename:`).
    label: String,
    /// What is typed.
    text: String,
}

/// One segment of a [`StatusLine`], at the left or the right: its text, the
/// icon before it, and the id a click on it answers with.
#[derive(Clone, Debug, PartialEq)]
pub struct StatusSegment {
    /// The icon before its text, or `None`.
    icon: Option<SegmentIcon>,
    /// What a click on it answers with, or the name the app knows it by
    /// under the pointer, or `None` for neither.
    id: Option<&'static str>,
    /// Whether a click on it answers with its id, and the pointer lights
    /// it.
    pressable: bool,
    /// How much it matters: short of room, the right side leaves out its
    /// least important segments first, the leftmost of equals.
    priority: u32,
    /// Whether it only marks where the notifier's progress item goes, and
    /// whether that item shows its details.
    progress: Option<ProgressMark>,
    /// A shorter text shown in its place when the right side does not fit
    /// whole, before any segment is left out.
    short: Option<StyledText>,
    /// Whether what it says may be out of date, drawn dimmed.
    stale: bool,
    /// The text shown.
    text: StyledText,
}

/// Where a [`StatusLine`] puts the notifier's progress item, made with
/// [`StatusSegment::progress`].
#[derive(Clone, Copy, Debug, PartialEq)]
struct ProgressMark {
    /// Whether the item shows the oldest task's step after its title.
    details: bool,
}

/// The icon before a [`StatusSegment`]'s text.
#[derive(Clone, Debug, PartialEq)]
enum SegmentIcon {
    /// One given to the segment.
    Given(AnyIcon),
    /// A frame of the spinner, as tall as the line, as text beside it is.
    Spinner(&'static Svg),
}

/// A mode's name on a colored badge, such as `INSERT` on the accent color.
#[derive(Clone, Debug, PartialEq)]
pub struct ModeBadge {
    /// The badge's color; the label is drawn in the background color.
    color: ThemeToken,
    /// The name shown.
    label: String,
}

/// Where each part of a line goes, in pixels from the bar's left end.
#[derive(Clone, Debug, PartialEq)]
struct StatusLayout {
    /// Each segment after the primary text, by index, with its start.
    after: Vec<(usize, f32)>,
    /// The badge's start and width, padding included.
    badge: Option<(f32, f32)>,
    /// Each left segment, by index, with its start.
    left: Vec<(usize, f32)>,
    /// The pending keys' start and width.
    pending: Option<(f32, f32)>,
    /// The primary text's start and the room it may take.
    primary: (f32, f32),
    /// Each right segment shown, by index, with its start; the segments
    /// left out are not listed.
    right: Vec<(usize, f32)>,
}

// ========================================================================
// StatusBar Implementations
// ========================================================================

impl StatusBar {
    /// A bar in the bars' surface color.
    pub fn new() -> Self {
        Self::default()
    }

    /// This bar filled with the theme color `background` rather than the
    /// bars' surface color: [`ThemeToken::Background`] for a bar that
    /// reads as part of the content above it, as a terminal's does.
    pub fn with_background(self, background: ThemeToken) -> Self {
        Self {
            background: Some(background),
            ..self
        }
    }

    /// The bar lent `line`, what it shows this frame, and `notifier`, whose
    /// message and tasks it shows, as a [`Widget`].
    pub fn lend<'a>(
        &'a mut self,
        line: &'a StatusLine,
        notifier: &'a Notifier,
    ) -> Lent<'a, Self, (&'a StatusLine, &'a Notifier)> {
        Lent::new(self, (line, notifier))
    }

    /// Where the clickable or named segment `id` was last drawn, for a
    /// tooltip hung over it; `None` when it was not drawn.
    pub fn segment_rect(&self, id: &str) -> Option<Rect> {
        self.clickable
            .iter()
            .chain(&self.named)
            .find(|(segment, _)| *segment == id)
            .map(|(_, rect)| *rect)
    }

    /// The clickable or named segment under the pointer, by id, for a
    /// tooltip the app shows for it.
    pub fn hovered(&self) -> Option<&'static str> {
        self.hovered
    }

    /// The height of the bar in a window whose cells are `metrics` in size
    /// on a display scaled by `scale_factor`, for an app laying out what
    /// sits above it.
    pub fn height(metrics: CellMetrics, scale_factor: f64) -> f32 {
        (logical(STROKE, scale_factor) + metrics.height + 2.0 * logical(PADDING_Y, scale_factor))
            .round()
    }

    /// Draws `line` along the bottom of `area` in `theme`'s colors,
    /// `notifier`'s message in place of its primary text and its tasks'
    /// item where the line marks it, and returns the part of `area` above
    /// the bar, which is the app's to draw content in.
    fn draw_line(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        line: &StatusLine,
        notifier: &Notifier,
        theme: &Theme,
    ) -> Rect {
        let now = (!frame.reduced_motion()).then(Instant::now);
        let tasks = notifier.tasks();
        self.cancellable = tasks
            .first()
            .filter(|task| task.cancellable)
            .map(|task| task.id);
        let left = with_progress(&line.left, tasks, now);
        let after = with_progress(&line.after, tasks, now);
        let right = with_progress(&line.right, tasks, now);
        let metrics = frame.cell_metrics();
        let scale_factor = frame.scale_factor();
        let height = Self::height(metrics, scale_factor).min(area.height);
        let bar = Rect::new(area.x, area.y + area.height - height, area.width, height);
        let fill = self
            .background
            .map_or(theme.surface, |token| theme.color(token));
        frame.fill_rect(bar, fill);
        let stroke = logical(STROKE, scale_factor);
        let interior_y = bar.y + stroke;
        let interior_h = (bar.height - stroke).max(0.0);
        let top = interior_y + ((interior_h - metrics.height) / 2.0).round();
        let at = |x: f32| Point::new(bar.x + x, top);
        let space = label_space(frame, theme);
        // Measured as they are drawn, in whole pixels, whatever the label
        // font.
        let measure = |segment: &StatusSegment| segment.width(frame, theme);
        let label = |text: &StyledText| styled_label_width(frame, theme, text).ceil();
        let left_widths: Vec<f32> = left.iter().map(measure).collect();
        let after_widths: Vec<f32> = after.iter().map(measure).collect();
        let badge = line.mode.as_ref().map(|mode| mode.width(frame, theme));
        let pending = line
            .pending
            .as_deref()
            .map(|pending| label(&pending_label(pending)));
        let primary = primary_text(line, notifier, theme);
        let primary_width = label(&primary);
        let lay_out = |right: &[StatusSegment]| {
            let widths: Vec<f32> = right.iter().map(measure).collect();
            let weighed: Vec<(f32, u32)> = right
                .iter()
                .zip(&widths)
                .map(|(segment, &width)| (width, segment.priority))
                .collect();
            let layout =
                StatusLayout::new(bar.width, space, badge, pending, &left_widths, &weighed)
                    .with_after(primary_width, &after_widths, space);
            (layout, widths)
        };
        // Short of room, the segments take their short texts before any is
        // left out.
        let (mut layout, mut right_widths) = lay_out(&right);
        let mut right = right;
        if layout.right.len() < right.len() {
            right = right.into_iter().map(StatusSegment::shortened).collect();
            (layout, right_widths) = lay_out(&right);
        }
        self.parts.clear();
        if let (Some(mode), Some((x, width))) = (&line.mode, layout.badge) {
            let origin = at(x);
            let badge = Rect::new(origin.x, bar.y, width, bar.height);
            frame.fill_rect(badge, theme.color(mode.color));
            let label = mode.styled_label();
            let padding = BADGE_PADDING_SPACES * space;
            draw_styled_label(frame, theme, &label, at(x + padding), bar);
            self.parts.push(Part::text(badge, mode.label.as_str()));
        }
        if let (Some(pending), Some((x, width))) = (&line.pending, layout.pending) {
            draw_styled_label(frame, theme, &pending_label(pending), at(x), bar);
            let rect = Rect::new(at(x).x, bar.y, width, bar.height);
            self.parts.push(Part::text(rect, pending.as_str()));
        }
        let (start, room) = layout.primary;
        let clip = Rect::new(at(start).x, bar.y, room, bar.height);
        draw_styled_label(frame, theme, &primary, at(start), clip);
        self.parts.push(Part {
            kind: match status_message(line, notifier) {
                Some(toast) => PartKind::Message(toast.id, toast.severity),
                None => PartKind::Text,
            },
            ..Part::text(clip, primary.words())
        });
        if let Some(prompt) = &line.prompt {
            // The caret after what the line holds before it, measured in
            // the font the line is set in.
            let typed: String = prompt.text.chars().take(prompt.caret).collect();
            // Cut without the ellipsis the line ends in when it is cut.
            let whole = primary
                .spans()
                .iter()
                .cloned()
                .fold(StyledText::new(), StyledText::with);
            let before = whole.fit(text::width(&prompt.label) + 1 + text::width(&typed));
            let x = at(start).x + styled_label_width(frame, theme, &before);
            if x < clip.x + clip.width {
                let caret = Rect::new(x, top, logical(CARET, scale_factor), metrics.height);
                frame.fill_rect_over_text(caret, theme.foreground);
            }
        }
        self.bar = Some(bar);
        self.clickable.clear();
        self.named.clear();
        let mut segments: Vec<(&StatusSegment, f32, f32)> = Vec::new();
        for &(index, x) in &layout.left {
            segments.push((&left[index], x, left_widths[index]));
        }
        for &(index, x) in &layout.after {
            segments.push((&after[index], x, after_widths[index]));
        }
        for &(index, x) in &layout.right {
            segments.push((&right[index], x, right_widths[index]));
        }
        for (segment, x, width) in segments {
            let origin = at(x);
            self.parts.push(Part {
                kind: match segment.id {
                    Some(id) if segment.pressable => PartKind::Button(id),
                    Some(id) => PartKind::Named(id),
                    None => PartKind::Text,
                },
                rect: Rect::new(origin.x, bar.y, width, bar.height),
                said: match segment.id {
                    Some(CANCEL_TASK_SEGMENT) => theme.strings.cancel.to_string(),
                    _ => segment.text.words(),
                },
            });
            if let Some(id) = segment.id {
                // Half a space either side, so the light does not touch the
                // text.
                let half = (space / 2.0).round();
                let rect = Rect::new(origin.x - half, bar.y, width + 2.0 * half, bar.height);
                match segment.pressable {
                    true => {
                        // A segment fills the bar's height, square, as the
                        // window's buttons do.
                        let state = Interaction {
                            hover: f32::from(u8::from(self.hovered == Some(id))),
                            pressed: self.pressed == Some(id),
                            ..Interaction::default()
                        };
                        let mut look = theme.look(Role::Quiet, state, frame.scale_factor());
                        look.corner_radius = 0.0;
                        frame.draw_look(rect, &look);
                        self.clickable.push((id, rect));
                    }
                    false => self.named.push((id, rect)),
                }
            }
            let mut text_origin = origin;
            if let Some(icon) = &segment.icon {
                let size = (metrics.height * ICON_SHARE).round();
                text_origin.x += size + segment.icon_gap(space);
                let y = (interior_y + (interior_h - size) / 2.0).round();
                let rect = Rect::new(origin.x, y, size, size);
                let tint = segment.color(theme);
                match icon {
                    SegmentIcon::Given(icon) => {
                        if let Some(icon) = frame.find_icon(icon, theme) {
                            let opacity = match segment.stale && icon.paint != IconPaint::Beside {
                                true => STALE_ICON_OPACITY,
                                false => 1.0,
                            };
                            frame.with_opacity(opacity, |frame| {
                                frame.draw_found_icon(&icon, rect, theme, tint);
                            });
                        }
                    }
                    SegmentIcon::Spinner(svg) => {
                        let line = Rect::new(rect.x, text_origin.y, size, metrics.height);
                        frame.draw_tinted_svg(svg, line, tint);
                    }
                }
            }
            draw_styled_label(frame, theme, &segment.shown_text(), text_origin, bar);
        }
        // Read in the order seen, not the order drawn.
        self.parts.sort_by(|a, b| a.rect.x.total_cmp(&b.rect.x));
        // Last, so the badge's and a hovered segment's fills leave it whole.
        frame.fill_rect_over_text(Rect::new(bar.x, bar.y, bar.width, stroke), theme.border);
        Rect::new(area.x, area.y, area.width, (area.height - height).max(0.0))
    }

    /// What a click on the clickable segment `id` answers.
    fn click(&self, id: &'static str) -> StatusBarResponse {
        match id {
            PROGRESS_SEGMENT => StatusBarResponse::Progress,
            CANCEL_TASK_SEGMENT => self
                .cancellable
                .map_or(StatusBarResponse::Handled, StatusBarResponse::CancelTask),
            id => StatusBarResponse::Clicked(id),
        }
    }

    /// Describes the bar as last drawn to screen readers as `id`: a status
    /// bar of its parts, left to right, the clickable segments as buttons,
    /// one showing only an icon named by its id. A message of the
    /// notifier's is read out as it comes (an error at once, the rest when
    /// the reader is next silent); the line's own text is not, since it may
    /// change with every key. Nothing before the first frame.
    pub fn access(&self, frame: &mut Frame, id: FocusId) {
        self.describe(frame, id, |_| None);
    }

    /// Describes the bar as [`StatusBar::access`] does, the segments that
    /// have `help` by their id with it: as the name of an icon alone, and
    /// as more about one with a text.
    pub(crate) fn describe<'h>(
        &self,
        frame: &mut Frame,
        id: FocusId,
        help: impl Fn(&str) -> Option<&'h str>,
    ) {
        let Some(bar) = self.bar else {
            return;
        };
        frame.enter_access(id, bar, Node::new(AccessRole::Status));
        for (index, part) in self.parts.iter().enumerate() {
            let said = part.said.trim();
            let help = part.kind.segment().and_then(&help);
            let (name, more) = match (said.is_empty(), help, part.kind) {
                (false, more, _) => (said, more),
                (true, Some(help), _) => (help, None),
                (true, None, PartKind::Button(segment)) => (segment, None),
                (true, None, _) => continue,
            };
            let mut node = Node::new(part.kind.role());
            match part.kind {
                PartKind::Button(_) => {
                    node.set_label(name);
                    node.add_action(Action::Click);
                }
                PartKind::Message(_, severity) => {
                    node.set_label(name);
                    node.set_live(match severity {
                        Severity::Error => Live::Assertive,
                        Severity::Info | Severity::Refusal | Severity::Warning => Live::Polite,
                    });
                }
                PartKind::Named(_) | PartKind::Text => node.set_value(name),
            }
            if let Some(more) = more {
                node.set_description(more);
            }
            frame.access(part.kind.node_id(id, index), part.rect, node);
        }
        frame.leave_access();
    }

    /// Does what a screen reader's `action` on the bar described as `id`
    /// asks: a click on a clickable segment answers as the pointer's does.
    /// Ignored for other actions and nodes.
    pub fn access_action(&mut self, id: FocusId, action: AccessAction) -> StatusBarResponse {
        let AccessAction::Click(target) = action else {
            return StatusBarResponse::Ignored;
        };
        self.clickable
            .iter()
            .find(|(segment, _)| PartKind::Button(segment).node_id(id, 0) == target)
            .map_or(StatusBarResponse::Ignored, |(segment, _)| {
                self.click(segment)
            })
    }

    /// The clickable segment at `point` as last drawn, by id.
    fn segment_at(&self, point: Point) -> Option<&'static str> {
        self.clickable
            .iter()
            .find(|(_, rect)| rect.contains(point))
            .map(|(id, _)| *id)
    }

    /// The clickable or named segment at `point` as last drawn, by id.
    fn part_at(&self, point: Point) -> Option<&'static str> {
        self.clickable
            .iter()
            .chain(&self.named)
            .find(|(_, rect)| rect.contains(point))
            .map(|(id, _)| *id)
    }

    /// Reacts to `input`: the light under the pointer, and a click on a
    /// clickable segment.
    fn handle_input(&mut self, input: &Input, cx: &mut EventCx<'_>) -> StatusBarResponse {
        match input {
            Input::PointerMoved(point) => {
                let hovered = self.part_at(*point);
                if hovered != self.hovered {
                    self.hovered = hovered;
                    cx.request_redraw();
                }
                match self.bar.is_some_and(|bar| bar.contains(*point)) {
                    true => StatusBarResponse::Handled,
                    false => StatusBarResponse::Ignored,
                }
            }
            Input::PointerLeft => {
                if self.hovered.take().is_some() {
                    cx.request_redraw();
                }
                StatusBarResponse::Ignored
            }
            Input::PointerButton(button) if button.button == PointerButton::Left => {
                let over = self.segment_at(button.position);
                match (button.pressed, self.pressed.take()) {
                    (true, _) => {
                        self.pressed = over;
                        if over.is_some() {
                            cx.request_redraw();
                            return StatusBarResponse::Handled;
                        }
                        StatusBarResponse::Ignored
                    }
                    (false, Some(pressed)) => {
                        cx.request_redraw();
                        match over == Some(pressed) {
                            true => self.click(pressed),
                            false => StatusBarResponse::Handled,
                        }
                    }
                    (false, None) => StatusBarResponse::Ignored,
                }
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
            | Input::Wheel(_) => StatusBarResponse::Ignored,
        }
    }
}

impl Widget for Lent<'_, StatusBar, (&StatusLine, &Notifier)> {
    type Output = Rect;
    type Response = StatusBarResponse;

    /// Reacts to the pointer over the clickable segments as last drawn:
    /// the one under it lights, and a left press and release on the same
    /// one answers [`StatusBarResponse::Clicked`].
    fn handle(&mut self, input: &Input, cx: &mut EventCx<'_>) -> StatusBarResponse {
        self.widget.handle_input(input, cx)
    }

    /// Draws the lent line along the bottom of `area` in `theme`'s colors,
    /// the notifier's message in place of its primary text and its tasks'
    /// item where the line marks it, and returns the part of `area` above the bar,
    /// which is the app's to draw content in.
    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) -> Rect {
        let (line, notifier) = self.model;
        self.widget.draw_line(frame, area, line, notifier, theme)
    }

    /// Asks for a redraw while the lent notifier has tasks running and the
    /// line shows their item, and returns when its spinner turns next;
    /// `None` while none runs, the line marks no place for it, or motion is
    /// reduced, when the spinner stands still.
    fn about_to_wait(&mut self, cx: &mut EventCx<'_>) -> Option<Instant> {
        let (line, notifier) = self.model;
        if !line.shows_progress() {
            return None;
        }
        let task = notifier.tasks().first()?;
        if cx.reduced_motion() {
            return None;
        }
        // A frame when the spinner next turns, never at once.
        let next = spinner::next_turn(task.started, clock::now());
        cx.request_redraw_at(next);
        Some(next)
    }
}

// ========================================================================
// Part Implementations
// ========================================================================

impl Part {
    /// A part in `rect` saying `said`, and no more.
    fn text(rect: Rect, said: impl Into<String>) -> Self {
        Self {
            kind: PartKind::Text,
            rect,
            said: said.into(),
        }
    }
}

impl PartKind {
    /// Its node's id in the bar described as `id`, where it is the
    /// `index`th part: a clickable segment's and a message's their own
    /// wherever they are, so a new message is a new node, read out.
    fn node_id(self, id: FocusId, index: usize) -> FocusId {
        match self {
            Self::Button(segment) => id.child(BUTTON_NODES).child(FocusId::new(segment).get()),
            Self::Message(toast, _) => id.child(MESSAGE_NODES).child(toast.0),
            Self::Named(_) | Self::Text => id.child(index as u64),
        }
    }

    /// What it is to a screen reader.
    fn role(self) -> AccessRole {
        match self {
            Self::Button(_) => AccessRole::Button,
            Self::Message(_, Severity::Error) => AccessRole::Alert,
            Self::Message(..) => AccessRole::Status,
            Self::Named(_) | Self::Text => AccessRole::Label,
        }
    }

    /// The id or the name of the segment it is, if it has one.
    fn segment(self) -> Option<&'static str> {
        match self {
            Self::Button(segment) | Self::Named(segment) => Some(segment),
            Self::Message(..) | Self::Text => None,
        }
    }
}

// ========================================================================
// StatusLine Implementations
// ========================================================================

impl StatusLine {
    /// A line showing `primary` and nothing else.
    pub fn new(primary: impl Into<StyledText>) -> Self {
        Self {
            primary: primary.into().upright(),
            ..Self::default()
        }
    }

    /// This line with `mode` named at its left.
    pub fn with_mode(self, mode: ModeBadge) -> Self {
        Self {
            mode: Some(mode),
            ..self
        }
    }

    /// This line showing `keys`, the keys typed so far of a pending
    /// sequence or count, after the mode. Empty keys show nothing.
    pub fn with_pending(self, keys: impl Into<String>) -> Self {
        let keys = keys.into();
        Self {
            pending: (!keys.is_empty()).then_some(keys),
            ..self
        }
    }

    /// This line with `segment` added at the right end of its left
    /// segments, after the mode and the pending keys.
    pub fn with_left(mut self, segment: StatusSegment) -> Self {
        self.left.push(segment);
        self
    }

    /// This line with `segment` added at the right end of the segments
    /// right after its primary text, which is cut before they are.
    pub fn with_after_primary(mut self, segment: StatusSegment) -> Self {
        self.after.push(segment);
        self
    }

    /// This line with a prompt in its primary text's place: `label` (what
    /// it asks, drawn in the accent), then `text`, what is typed, its caret
    /// `caret` characters into it. The app edits the text; the bar draws it.
    pub fn with_prompt(
        self,
        label: impl Into<String>,
        text: impl Into<String>,
        caret: usize,
    ) -> Self {
        Self {
            prompt: Some(StatusPrompt {
                caret,
                label: label.into(),
                text: text.into(),
            }),
            ..self
        }
    }

    /// This line with `text` added at the right end of its right
    /// segments, neither clickable nor with an icon.
    pub fn with_right(self, text: impl Into<StyledText>) -> Self {
        self.with_segment(StatusSegment::new(text))
    }

    /// This line with `segment` added at the right end of its right
    /// segments.
    pub fn with_segment(mut self, segment: StatusSegment) -> Self {
        self.right.push(segment);
        self
    }

    /// The text cut to fit the room the rest leaves, as given to
    /// [`StatusLine::new`].
    pub fn primary(&self) -> &StyledText {
        &self.primary
    }

    /// The mode named at the left, or `None` in the app's default mode.
    pub fn mode(&self) -> Option<&ModeBadge> {
        self.mode.as_ref()
    }

    /// The keys of a pending sequence or count, or `None`.
    pub fn pending(&self) -> Option<&str> {
        self.pending.as_deref()
    }

    /// The prompt in the primary text's place, or `None`.
    pub fn prompt(&self) -> Option<&StatusPrompt> {
        self.prompt.as_ref()
    }

    /// The segments at the left, left to right.
    pub fn left(&self) -> &[StatusSegment] {
        &self.left
    }

    /// The segments right after the primary text, left to right.
    pub fn after_primary(&self) -> &[StatusSegment] {
        &self.after
    }

    /// The segments at the right, left to right.
    pub fn right(&self) -> &[StatusSegment] {
        &self.right
    }

    /// Whether any of its segments marks where the progress item goes.
    fn shows_progress(&self) -> bool {
        self.left
            .iter()
            .chain(&self.after)
            .chain(&self.right)
            .any(|segment| segment.progress.is_some())
    }
}

// ========================================================================
// StatusPrompt Implementations
// ========================================================================

impl StatusPrompt {
    /// What it asks (`Rename:`).
    pub fn label(&self) -> &str {
        &self.label
    }

    /// What is typed.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The caret, in characters into [`StatusPrompt::text`].
    pub fn caret(&self) -> usize {
        self.caret
    }
}

impl Response for StatusBarResponse {
    fn is_ignored(&self) -> bool {
        matches!(self, Self::Ignored)
    }
}

// ========================================================================
// StatusSegment Implementations
// ========================================================================

impl StatusSegment {
    /// The id the progress item answers to under the pointer, for a
    /// tooltip the app shows for it.
    pub const PROGRESS_ID: &'static str = "misty.status-bar.progress";

    /// The id the stop button after a task that may be stopped answers to
    /// under the pointer, for a tooltip the app shows for it.
    pub const CANCEL_TASK_ID: &'static str = "misty.status-bar.cancel-task";

    /// The place the notifier's progress item goes: shown here while tasks
    /// run, a click on it answering [`StatusBarResponse::Progress`], and
    /// left out while none does. It says what runs (a spinner, the oldest
    /// task's title, how far it has come, how many more run), then the
    /// task's step, its details, unless [`StatusSegment::with_details`]
    /// leaves them out.
    pub fn progress() -> Self {
        Self {
            progress: Some(ProgressMark { details: true }),
            ..Self::new(StyledText::new())
        }
    }

    /// This progress item showing the oldest task's step after the rest, or
    /// not; a segment that is no progress item is left as it is.
    pub fn with_details(self, details: bool) -> Self {
        Self {
            progress: self.progress.map(|_| ProgressMark { details }),
            ..self
        }
    }

    /// A segment showing `text`, neither clickable nor with an icon.
    pub fn new(text: impl Into<StyledText>) -> Self {
        Self {
            icon: None,
            id: None,
            pressable: false,
            priority: 0,
            progress: None,
            short: None,
            stale: false,
            text: text.into().upright(),
        }
    }

    /// This segment with `icon` before its text, in place of any icon given
    /// before.
    pub fn with_icon(self, icon: impl Into<AnyIcon>) -> Self {
        Self {
            icon: Some(SegmentIcon::Given(icon.into())),
            ..self
        }
    }

    /// This segment marked stale (`true`): what it says may be out of
    /// date, such as a figure whose refresh failed. Its text is drawn in
    /// the theme's muted color, as misty dims secondary and disabled
    /// items, its tinted icon too, and an icon in its own colors faded.
    pub fn with_stale(self, stale: bool) -> Self {
        Self { stale, ..self }
    }

    /// This segment clickable, a click on it answering
    /// [`StatusBarResponse::Clicked`] with `id`.
    pub fn with_id(self, id: &'static str) -> Self {
        Self {
            id: Some(id),
            pressable: true,
            ..self
        }
    }

    /// This segment known to the app as `name` while the pointer is over
    /// it, for a tooltip, and no more: it neither lights nor takes clicks.
    pub fn with_name(self, name: &'static str) -> Self {
        Self {
            id: Some(name),
            pressable: false,
            ..self
        }
    }

    /// This segment with `short` shown in its place when the right side
    /// does not fit whole: a quota as `3%` rather than `3% of 5h, resets
    /// 20:39`.
    pub fn with_short(self, short: impl Into<StyledText>) -> Self {
        Self {
            short: Some(short.into().upright()),
            ..self
        }
    }

    /// This segment kept over those of a lower `priority` when the right
    /// side does not fit; all are 0 unless given one.
    pub fn with_priority(self, priority: u32) -> Self {
        Self { priority, ..self }
    }

    /// The text shown.
    pub fn text(&self) -> &StyledText {
        &self.text
    }

    /// The shorter text shown in its place short of room, or `None`.
    pub fn short(&self) -> Option<&StyledText> {
        self.short.as_ref()
    }

    /// The id a click on it answers with, or the name it is known by under
    /// the pointer; `None` for neither.
    pub fn id(&self) -> Option<&'static str> {
        self.id
    }

    /// How much it matters when the right side is short of room.
    pub fn priority(&self) -> u32 {
        self.priority
    }

    /// Its icon, or `None` when it has none.
    pub fn icon(&self) -> Option<&AnyIcon> {
        match &self.icon {
            Some(SegmentIcon::Given(icon)) => Some(icon),
            Some(SegmentIcon::Spinner(_)) | None => None,
        }
    }

    /// Whether it is marked stale, drawn dimmed.
    pub fn is_stale(&self) -> bool {
        self.stale
    }

    /// The text as drawn: in the muted color when stale.
    fn shown_text(&self) -> Cow<'_, StyledText> {
        if !self.stale {
            return Cow::Borrowed(&self.text);
        }
        let muted = self
            .text
            .spans()
            .iter()
            .map(|span| Span {
                color: ThemeToken::Muted.into(),
                ..span.clone()
            })
            .fold(StyledText::new(), StyledText::with);
        Cow::Owned(muted)
    }

    /// This segment with its short text in place of its text, if it has
    /// one.
    fn shortened(self) -> Self {
        match self.short {
            Some(short) => Self {
                short: None,
                text: short,
                ..self
            },
            None => self,
        }
    }

    /// The whole pixels it takes as drawn in `theme`'s label font, its
    /// icon and the gap after it included.
    fn width(&self, frame: &Frame, theme: &Theme) -> f32 {
        let icon = match self.icon {
            Some(_) => {
                let size = (frame.cell_metrics().height * ICON_SHARE).round();
                size + self.icon_gap(label_space(frame, theme))
            }
            None => 0.0,
        };
        icon + styled_label_width(frame, theme, &self.text).ceil()
    }

    /// The pixels between its icon and its text, a [`label_space`] of
    /// `space` pixels; none when it has no text, so an icon alone takes
    /// only its own width.
    fn icon_gap(&self, space: f32) -> f32 {
        match self.text.width() {
            0 => 0.0,
            _ => (ICON_GAP_SPACES * space).round(),
        }
    }

    /// The color a tinted icon takes: the muted color when stale, else its
    /// text's first color, or the theme's foreground.
    fn color(&self, theme: &Theme) -> Rgb {
        if self.stale {
            return theme.muted;
        }
        self.text
            .spans()
            .first()
            .map_or(theme.foreground, |span| span.color.resolve(theme))
    }
}

// ========================================================================
// ModeBadge Implementations
// ========================================================================

impl ModeBadge {
    /// A badge naming the mode `label` on the theme's `color`.
    pub fn new(label: impl Into<String>, color: ThemeToken) -> Self {
        Self {
            color,
            label: label.into(),
        }
    }

    /// The mode's name shown.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// The badge's color.
    pub fn color(&self) -> ThemeToken {
        self.color
    }

    /// The whole pixels the badge takes as drawn in `theme`'s label font,
    /// its padding included.
    fn width(&self, frame: &Frame, theme: &Theme) -> f32 {
        let padding = BADGE_PADDING_SPACES * label_space(frame, theme);
        styled_label_width(frame, theme, &self.styled_label()).ceil() + 2.0 * padding
    }

    /// The badge's label: its mode on the badge's color.
    fn styled_label(&self) -> StyledText {
        StyledText::plain(&self.label, ThemeToken::Background.into())
    }
}

// ========================================================================
// StatusLayout Implementations
// ========================================================================

impl StatusLayout {
    /// The layout of a bar `width` pixels wide, its gaps counted in
    /// [`label_space`] units of `space` pixels, holding a badge `badge`
    /// wide, pending keys `pending` wide, and right segments of `right`
    /// widths. The badge and the pending keys come first; the right
    /// segments that fit sit at the right end, dropped leftmost first; the
    /// primary text gets the room between.
    fn new(
        width: f32,
        space: f32,
        badge: Option<f32>,
        pending: Option<f32>,
        left: &[f32],
        right: &[(f32, u32)],
    ) -> Self {
        let edge = EDGE_SPACES * space;
        let left_gap = LEFT_GAP_SPACES * space;
        let right_gap = RIGHT_GAP_SPACES * space;
        let mut next = edge;
        let mut place = |width: f32| {
            let start = next;
            next += width + left_gap;
            (start, width)
        };
        let badge = badge.map(&mut place);
        let pending = pending.map(&mut place);
        let left = left
            .iter()
            .enumerate()
            .map(|(index, &width)| (index, place(width).0))
            .collect();
        let primary_start = next;
        let end = (width - edge).max(0.0);
        // The right segments that fit: short of room, the least important
        // go first, the leftmost of equals.
        let room = (end - primary_start).max(0.0);
        let mut kept: Vec<usize> = (0..right.len()).collect();
        let span = |kept: &[usize]| -> f32 {
            let widths: f32 = kept.iter().map(|&index| right[index].0).sum();
            widths + right_gap * kept.len().saturating_sub(1) as f32
        };
        while !kept.is_empty() && span(&kept) > room {
            let drop = kept
                .iter()
                .enumerate()
                .min_by_key(|(_, index)| right[**index].1)
                .map(|(at, _)| at)
                .unwrap_or(0);
            kept.remove(drop);
        }
        let mut shown = Vec::new();
        let mut left_edge = end;
        for &index in kept.iter().rev() {
            let gap = match shown.is_empty() {
                true => 0.0,
                false => right_gap,
            };
            left_edge = (left_edge - right[index].0 - gap).max(0.0);
            shown.push((index, left_edge));
        }
        shown.reverse();
        let primary_end = match shown.is_empty() {
            true => end,
            false => (left_edge - right_gap).max(0.0),
        };
        Self {
            after: Vec::new(),
            badge,
            left,
            pending,
            primary: (primary_start, (primary_end - primary_start).max(0.0)),
            right: shown,
        }
    }

    /// This layout with segments of `after` widths right after a primary
    /// text `primary` wide, which keeps only the room they leave it, its
    /// gaps counted in [`label_space`] units of `space` pixels. With none,
    /// the primary text keeps all the room between.
    fn with_after(self, primary: f32, after: &[f32], space: f32) -> Self {
        if after.is_empty() {
            return self;
        }
        let gap = LEFT_GAP_SPACES * space;
        let (start, room) = self.primary;
        let span: f32 = after.iter().map(|width| width + gap).sum();
        let kept = primary.min((room - span).max(0.0));
        let mut next = match kept > 0.0 {
            true => start + kept + gap,
            false => start,
        };
        let after = after
            .iter()
            .enumerate()
            .map(|(index, &width)| {
                let start = next;
                next += width + gap;
                (index, start)
            })
            .collect();
        Self {
            after,
            primary: (start, kept),
            ..self
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The pending keys `pending` as their label, in the accent color.
fn pending_label(pending: &str) -> StyledText {
    StyledText::plain(pending, ThemeToken::Accent.into())
}

/// The message of `notifier`'s that `line` shows in its primary text's
/// place, if any: none while a prompt is typed there.
fn status_message<'a>(line: &StatusLine, notifier: &'a Notifier) -> Option<&'a Toast> {
    match &line.prompt {
        Some(_) => None,
        None => notifier.status_message(),
    }
}

/// What `line` shows as its primary text: `notifier`'s message while it
/// lasts and no prompt is typed, the prompt with its label, or the line's
/// own text, with an ellipsis when cut.
fn primary_text(line: &StatusLine, notifier: &Notifier, theme: &Theme) -> StyledText {
    let primary = match status_message(line, notifier) {
        Some(toast) => {
            let color = match toast.severity {
                Severity::Error => ThemeToken::Danger,
                Severity::Info => ThemeToken::Foreground,
                Severity::Refusal | Severity::Warning => ThemeToken::Warning,
            };
            let said = match &toast.source {
                Some(source) => format!("{source}: {}", toast.text),
                None => toast.text.clone(),
            };
            let text = strings::repeated(&theme.strings, &said, toast.repeats);
            StyledText::from(Span::new(text, color.into()))
        }
        None => match &line.prompt {
            Some(prompt) => StyledText::new()
                .with(Span::new(
                    format!("{} ", prompt.label),
                    ThemeToken::Accent.into(),
                ))
                .with(Span::new(
                    prompt.text.as_str(),
                    ThemeToken::Foreground.into(),
                )),
            None => line.primary.clone(),
        },
    };
    primary.with_ellipsis()
}

/// `segments` with the progress item for `tasks` at `now` in place of any
/// segment marking it, and those left out while no task runs.
fn with_progress(
    segments: &[StatusSegment],
    tasks: &[Task],
    now: Option<Instant>,
) -> Vec<StatusSegment> {
    segments
        .iter()
        .flat_map(|segment| match segment.progress {
            Some(mark) => progress_segment(tasks, now, mark.details)
                .into_iter()
                .chain(cancel_task_segment(tasks))
                .collect(),
            None => vec![segment.clone()],
        })
        .collect()
}

/// The stop button after the progress item while the oldest of `tasks`
/// may be stopped, or `None`.
fn cancel_task_segment(tasks: &[Task]) -> Option<StatusSegment> {
    tasks.first().filter(|task| task.cancellable)?;
    Some(StatusSegment {
        icon: Some(SegmentIcon::Given(Icon::Close.into())),
        ..StatusSegment::new(StyledText::new()).with_id(CANCEL_TASK_SEGMENT)
    })
}

/// The progress item for `tasks` at `now`, or `None` while none runs: a
/// spinner turning from the oldest's start (standing at its first frame
/// for no `now`, while motion is reduced), its title, how far it has come,
/// and how many more run, then with `details` its step.
fn progress_segment(tasks: &[Task], now: Option<Instant>, details: bool) -> Option<StatusSegment> {
    let task = tasks.first()?;
    let now = now.unwrap_or(task.started);
    let spinner = spinner_frame(spinner::glyph_at(task.started, now));
    let mut text = task.title.clone();
    if let Some(fraction) = task.fraction {
        text.push_str(&format!(" {:.0}%", fraction * PERCENT));
    }
    if tasks.len() > 1 {
        text.push_str(&format!(" +{}", tasks.len() - 1));
    }
    if let Some(step) = task.step.as_ref().filter(|_| details) {
        text.push_str(STEP_SEPARATOR);
        text.push_str(step);
    }
    let text = StyledText::plain(text, ThemeToken::Foreground.into());
    Some(StatusSegment {
        icon: spinner.map(SegmentIcon::Spinner),
        ..StatusSegment::new(text).with_id(PROGRESS_SEGMENT)
    })
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::offscreen;
    use crate::base::color::Rgba;
    use crate::base::notice::{Notice, Progress, Routing};
    use crate::base::theme::LabelFont;
    use crate::input::event::ButtonInput;
    use crate::render::draw::PictureSource;
    use crate::testing::{TestWindow, access_tree, node_named, ui_text};

    /// A press, or a release when not `pressed`, of the left button at `x`, `y`.
    fn left(pressed: bool, x: f32, y: f32) -> Input {
        let press = ButtonInput::press(PointerButton::Left, Point::new(x, y));
        Input::PointerButton(ButtonInput { pressed, ..press })
    }

    /// `text` in the foreground color.
    fn plain(text: &str) -> StyledText {
        StyledText::plain(text, ThemeToken::Foreground.into())
    }

    /// A red square, as an app's own icon.
    fn red_square() -> AnyIcon {
        Svg::parse(RED_SQUARE).expect("a valid svg").into()
    }

    #[test]
    fn test_nothing_on_the_bar_is_bold_or_italic_whatever_it_was_handed() {
        let badge = ModeBadge::new("NORMAL", ThemeToken::Accent);
        assert!(!badge.styled_label().spans()[0].bold, "the mode badge");
        let stressed = || {
            StyledText::from(
                Span::new("main", ThemeToken::Foreground.into())
                    .bold()
                    .italic(),
            )
        };
        let line = StatusLine::new(stressed())
            .with_segment(StatusSegment::new(stressed()).with_short(stressed()));
        let segment = &line.right()[0];
        for text in [
            line.primary(),
            segment.text(),
            segment.short().expect("short"),
        ] {
            let span = &text.spans()[0];
            assert!(!span.bold && !span.italic, "{span:?}");
        }
    }

    #[test]
    fn test_a_segment_with_an_id_answers_a_click_with_it_and_lights_under_the_pointer() {
        let mut window = TestWindow::new(400, 100);
        let mut bar = StatusBar::new();
        let notifier = Notifier::new();
        let line = StatusLine::new(plain("file"))
            .with_segment(
                StatusSegment::new(plain("main"))
                    .with_icon("branch")
                    .with_id("branch"),
            )
            .with_right(plain("1:1"));
        let area = Rect::new(0.0, 0.0, 400.0, 100.0);
        bar.lend(&line, &notifier)
            .draw(&mut window.frame(), area, &Theme::dark());
        let [(id, rect)] = bar.clickable[..] else {
            panic!("one clickable segment: {:?}", bar.clickable);
        };
        assert_eq!(id, "branch");
        assert_eq!(bar.segment_rect("branch"), Some(rect));
        assert_eq!(bar.segment_rect("nothing"), None);
        let frame = window.frame();
        let theme = Theme::dark();
        let space = label_space(&frame, &theme);
        let icon = (frame.cell_metrics().height * ICON_SHARE).round();
        let text = styled_label_width(&frame, &theme, &plain("main")).ceil();
        // "main", its icon and the gap between, and half a space either side.
        let gap = (ICON_GAP_SPACES * space).round();
        assert_eq!(rect.width, text + icon + gap + 2.0 * (space / 2.0).round());
        let (x, y) = (rect.x + 2.0, rect.y + 2.0);
        let mut send = |input: Input, bar: &mut StatusBar| {
            window.send(&input, |input, cx| {
                bar.lend(&line, &notifier).handle(input, cx)
            })
        };
        assert_eq!(
            send(Input::PointerMoved(Point::new(x, y)), &mut bar),
            StatusBarResponse::Handled
        );
        assert_eq!(bar.hovered, Some("branch"));
        send(left(true, x, y), &mut bar);
        assert_eq!(
            send(left(false, x, y), &mut bar),
            StatusBarResponse::Clicked("branch")
        );
        send(left(true, x, y), &mut bar);
        assert_eq!(
            send(left(false, 1.0, y), &mut bar),
            StatusBarResponse::Handled,
            "released off the segment"
        );
        assert_eq!(
            send(left(true, 1.0, 10.0), &mut bar),
            StatusBarResponse::Ignored,
            "above the bar"
        );
    }

    #[test]
    fn test_the_bar_is_described_and_only_its_messages_are_read_out() {
        const BAR: FocusId = FocusId::new("bar");
        let window = TestWindow::new(900, 100);
        let mut bar = StatusBar::new();
        let mut notifier = Notifier::new();
        let line = StatusLine::new(plain("notes.txt"))
            .with_mode(ModeBadge::new("NORMAL", ThemeToken::Accent))
            .with_left(
                StatusSegment::new(plain("main"))
                    .with_icon("branch")
                    .with_id("branch"),
            )
            .with_segment(
                StatusSegment::new(StyledText::new())
                    .with_icon(red_square())
                    .with_id("sync"),
            )
            .with_segment(StatusSegment::progress())
            .with_right(plain("1:1"));
        let area = Rect::new(0.0, 0.0, 900.0, 100.0);
        let draw = |bar: &mut StatusBar, notifier: &Notifier| {
            let mut frame = window.frame();
            bar.lend(&line, notifier)
                .draw(&mut frame, area, &Theme::dark());
            bar.access(&mut frame, BAR);
            frame
        };
        let click =
            |frame: &Frame, name: &str| AccessAction::Click(node_named(frame, name).expect(name));
        let frame = draw(&mut bar, &notifier);
        assert_eq!(
            ui_text(&frame, "w"),
            "Window \"w\" focused\n  Status\n    Label value=\"NORMAL\"\n    Button \"main\"\n    \
             Label value=\"notes.txt\"\n    Button \"sync\"\n    Label value=\"1:1\"\n"
        );
        let lives = |frame: &Frame| -> Vec<(FocusId, String, Live)> {
            access_tree(frame, "w")
                .nodes
                .iter()
                .filter_map(|(id, node)| {
                    let name = node.label()?.to_owned();
                    Some((FocusId::from_raw(id.0), name, node.live()?))
                })
                .collect()
        };
        assert_eq!(lives(&frame), [], "the line's own text is not read out");
        assert_eq!(
            bar.access_action(BAR, click(&frame, "main")),
            StatusBarResponse::Clicked("branch")
        );
        assert_eq!(
            bar.access_action(BAR, AccessAction::Click(BAR)),
            StatusBarResponse::Ignored
        );
        notifier.set_routing(Routing {
            cards_from: None,
            status_bar: true,
        });
        notifier.notify(Notice::info("saved"));
        let first = lives(&draw(&mut bar, &notifier));
        assert!(
            matches!(&first[..], [(_, name, Live::Polite)] if name == "saved"),
            "{first:?}"
        );
        notifier.notify(Notice::error("disk full"));
        let second = lives(&draw(&mut bar, &notifier));
        assert!(
            matches!(&second[..], [(_, name, Live::Assertive)] if name == "disk full"),
            "{second:?}"
        );
        assert_ne!(first[0].0, second[0].0, "a new message is a new node");
        let task = notifier.start(Progress::new("Building").cancellable(), Instant::now());
        let frame = draw(&mut bar, &notifier);
        assert_eq!(
            bar.access_action(BAR, click(&frame, "Building")),
            StatusBarResponse::Progress
        );
        assert_eq!(
            bar.access_action(BAR, click(&frame, "Cancel")),
            StatusBarResponse::CancelTask(task)
        );
    }

    #[test]
    fn test_a_task_that_may_be_stopped_has_a_stop_button_that_answers_with_it() {
        let mut window = TestWindow::new(400, 100);
        let mut bar = StatusBar::new();
        let mut notifier = Notifier::new();
        let now = Instant::now();
        let line = StatusLine::new(plain("file")).with_segment(StatusSegment::progress());
        let area = Rect::new(0.0, 0.0, 400.0, 100.0);
        let indexing = notifier.start(Progress::new("Indexing"), now);
        bar.lend(&line, &notifier)
            .draw(&mut window.frame(), area, &Theme::dark());
        assert_eq!(
            bar.segment_rect(CANCEL_TASK_SEGMENT),
            None,
            "it may not be stopped"
        );
        notifier.finish(indexing, None, now, 0);
        let build = notifier.start(Progress::new("Building").cancellable(), now);
        bar.lend(&line, &notifier)
            .draw(&mut window.frame(), area, &Theme::dark());
        let stop = bar
            .segment_rect(CANCEL_TASK_SEGMENT)
            .expect("a stop button");
        let item = bar.segment_rect(PROGRESS_SEGMENT).expect("the item");
        assert!(item.x + item.width <= stop.x, "after the item");
        let (x, y) = (stop.x + 2.0, stop.y + 2.0);
        let mut send = |input: Input| {
            window.send(&input, |input, cx| {
                bar.lend(&line, &notifier).handle(input, cx)
            })
        };
        send(left(true, x, y));
        assert_eq!(
            send(left(false, x, y)),
            StatusBarResponse::CancelTask(build)
        );
    }

    #[test]
    fn test_a_named_segment_is_found_under_the_pointer_but_takes_no_click() {
        let mut window = TestWindow::new(400, 100);
        let mut bar = StatusBar::new();
        let notifier = Notifier::new();
        let line = StatusLine::new(plain("file"))
            .with_segment(StatusSegment::new(plain("main")).with_name("branch"));
        let area = Rect::new(0.0, 0.0, 400.0, 100.0);
        bar.lend(&line, &notifier)
            .draw(&mut window.frame(), area, &Theme::dark());
        assert!(bar.clickable.is_empty(), "not clickable");
        let rect = bar.segment_rect("branch").expect("found by its name");
        let (x, y) = (rect.x + 2.0, rect.y + 2.0);
        let mut send = |input: Input, bar: &mut StatusBar| {
            window.send(&input, |input, cx| {
                bar.lend(&line, &notifier).handle(input, cx)
            })
        };
        send(Input::PointerMoved(Point::new(x, y)), &mut bar);
        assert_eq!(bar.hovered(), Some("branch"), "for its tooltip");
        assert_eq!(send(left(true, x, y), &mut bar), StatusBarResponse::Ignored);
        assert_eq!(
            send(left(false, x, y), &mut bar),
            StatusBarResponse::Ignored
        );
    }

    #[test]
    fn test_a_segment_in_the_proportional_font_takes_its_measured_width_not_whole_cells() {
        let frame = offscreen::plain_frame(400, 100);
        let theme = Theme {
            label_font: LabelFont::Proportional,
            ..Theme::dark()
        };
        let cell = frame.cell_metrics().width;
        for text in ["WWWWWW", "iiiiii"] {
            let segment = StatusSegment::new(plain(text));
            let measured = styled_label_width(&frame, &theme, &segment.text);
            let width = segment.width(&frame, &theme);
            assert_eq!(width, measured.ceil(), "{text}: whole pixels that hold it");
        }
        let narrow = StatusSegment::new(plain("iiiiii")).width(&frame, &theme);
        assert!(
            narrow < 6.0 * cell,
            "narrow glyphs take less than their cells"
        );
    }

    #[test]
    fn test_an_icon_takes_its_width_and_a_gap_before_text_and_alone_no_more() {
        let frame = offscreen::plain_frame(400, 100);
        let theme = Theme::dark();
        let icon = (frame.cell_metrics().height * ICON_SHARE).round();
        let gap = (ICON_GAP_SPACES * label_space(&frame, &theme)).round();
        let text = StatusSegment::new(plain("main"));
        let with_icon = text.clone().with_icon("bell").width(&frame, &theme);
        assert_eq!(with_icon - text.width(&frame, &theme), icon + gap);
        let alone = StatusSegment::new(plain("")).with_icon("bell");
        assert_eq!(alone.width(&frame, &theme), icon, "no gap with no text");
    }

    #[test]
    fn test_left_parts_stack_and_right_segments_sit_at_the_right_end() {
        // With a 1 px space: 1 edge, an 8 px badge at 1, keys at 11, primary from 15.
        let layout = StatusLayout::new(60.0, 1.0, Some(8.0), Some(2.0), &[], &[(5.0, 0), (3.0, 0)]);
        assert_eq!(layout.badge, Some((1.0, 8.0)));
        assert_eq!(layout.pending, Some((11.0, 2.0)));
        // The last segment ends at 59, the edge; the first 2 px before it.
        assert_eq!(layout.right, [(0, 49.0), (1, 56.0)]);
        assert_eq!(layout.primary, (15.0, 32.0));
    }

    #[test]
    fn test_right_segments_that_do_not_fit_are_dropped_leftmost_first_never_cut() {
        let layout =
            StatusLayout::new(20.0, 1.0, None, None, &[], &[(10.0, 0), (4.0, 0), (6.0, 0)]);
        // 6 at 13..19, 4 at 7..11; 10 more would start before the left.
        assert_eq!(layout.right, [(1, 7.0), (2, 13.0)]);
        assert_eq!(layout.primary, (1.0, 4.0));
        let narrow = StatusLayout::new(4.0, 1.0, None, None, &[], &[(6.0, 0)]);
        assert!(narrow.right.is_empty());
        assert_eq!(narrow.primary, (1.0, 2.0));
    }

    #[test]
    fn test_the_progress_item_names_the_oldest_task_how_far_how_many_more_then_its_step() {
        let now = Instant::now();
        let mut notifier = Notifier::new();
        let build = notifier.start(Progress::new("Building"), now);
        notifier.set_step(build, Some("3/10".into()));
        notifier.set_fraction(build, Some(0.4));
        notifier.start(Progress::new("Indexing"), now);
        let text = |details: bool| -> String {
            let segment = progress_segment(notifier.tasks(), Some(now), details).expect("an item");
            assert_eq!(segment.id, Some(PROGRESS_SEGMENT));
            segment
                .text
                .spans()
                .iter()
                .map(|span| span.text.as_str())
                .collect()
        };
        let full = text(true);
        assert!(full.ends_with("Building 40% +1 \u{00b7} 3/10"), "{full}");
        let brief = text(false);
        assert!(brief.ends_with("Building 40% +1"), "{brief}");
        assert_eq!(progress_segment(&[], Some(now), true), None);
    }

    #[test]
    fn test_with_motion_reduced_the_spinner_stands_still_and_asks_no_frames() {
        let started = Instant::now()
            .checked_sub(spinner::FRAME * 3)
            .expect("a clock past three frames");
        let mut notifier = Notifier::new();
        notifier.start(Progress::new("Building"), started);
        let line = StatusLine::new(plain("f")).with_after_primary(StatusSegment::progress());
        let mut bar = StatusBar::new();
        let mut window = TestWindow::new(400, 100);
        let area = Rect::new(0.0, 0.0, 400.0, 100.0);
        let turning = bar.lend(&line, &notifier).about_to_wait(&mut window.cx());
        assert!(turning.is_some(), "a running task's spinner turns");
        window.set_reduced_motion(true);
        let still = bar.lend(&line, &notifier).about_to_wait(&mut window.cx());
        assert_eq!(still, None);
        let mut frame = window.frame();
        bar.lend(&line, &notifier)
            .draw(&mut frame, area, &Theme::dark().with_grid_look());
        let first = spinner_frame(spinner::glyph_at(started, started)).expect("a frame");
        let [picture] = frame.draw.pictures() else {
            panic!("the spinner: {:?}", frame.draw.pictures());
        };
        assert_eq!(
            picture.source,
            PictureSource::Svg(first.clone()),
            "its first frame"
        );
    }

    #[test]
    fn test_segments_after_the_primary_text_follow_it_and_cut_it_first() {
        let layout = StatusLayout::new(60.0, 1.0, None, None, &[], &[(5.0, 0)]);
        // The primary text from 1, 51 px to the gap before the right segment at 54.
        let short = layout.clone().with_after(10.0, &[4.0, 6.0], 1.0);
        assert_eq!(short.primary, (1.0, 10.0));
        assert_eq!(short.after, [(0, 13.0), (1, 19.0)]);
        // Too long to fit beside them: cut to the 51 less their 14 px.
        let long = layout.clone().with_after(80.0, &[4.0, 6.0], 1.0);
        assert_eq!(long.primary, (1.0, 37.0));
        assert_eq!(long.after, [(0, 40.0), (1, 46.0)]);
        // An empty primary text leaves no gap before them.
        assert_eq!(
            layout.clone().with_after(0.0, &[4.0], 1.0).after,
            [(0, 1.0)]
        );
        assert_eq!(
            layout.clone().with_after(80.0, &[], 1.0).primary,
            (1.0, 51.0)
        );
    }

    #[test]
    fn test_the_progress_item_shows_only_where_the_line_marks_it() {
        let mut notifier = Notifier::new();
        notifier.start(Progress::new("Building"), Instant::now());
        let drawn = |line: &StatusLine, notifier: &Notifier| {
            let mut bar = StatusBar::new();
            let window = TestWindow::new(600, 100);
            let mut frame = window.frame();
            let area = Rect::new(0.0, 0.0, 600.0, 100.0);
            bar.lend(line, notifier)
                .draw(&mut frame, area, &Theme::dark().with_grid_look());
            let shown = crate::testing::drawn_text(&frame).concat();
            (shown, bar.segment_rect(PROGRESS_SEGMENT))
        };
        let unmarked = StatusLine::new(plain("main.rs"));
        let (shown, rect) = drawn(&unmarked, &notifier);
        assert!(!shown.contains("Building") && rect.is_none(), "{shown}");
        let marked = unmarked.with_after_primary(StatusSegment::progress());
        let (shown, rect) = drawn(&marked, &notifier);
        let primary_end = shown.find("main.rs").expect("the primary text") + "main.rs".len();
        let item = shown.find("Building").expect("the item");
        assert!(rect.is_some() && primary_end <= item, "{shown}");
        let (shown, rect) = drawn(&marked, &Notifier::new());
        assert!(!shown.contains("Building") && rect.is_none(), "{shown}");
    }

    #[test]
    fn test_left_segments_follow_the_badge_and_push_the_primary_text_right() {
        // A 1 px edge, the badge at 1 (8 px), the segments at 11 and 17.
        let layout = StatusLayout::new(60.0, 1.0, Some(8.0), None, &[4.0, 6.0], &[(5.0, 0)]);
        assert_eq!(layout.left, [(0, 11.0), (1, 17.0)]);
        assert_eq!(layout.primary.0, 25.0);
    }

    #[test]
    fn test_a_prompt_takes_the_primary_texts_place_with_its_caret_where_it_is() {
        let theme = Theme::dark();
        let mut bar = StatusBar::new();
        let notifier = Notifier::new();
        let line = StatusLine::new(plain("hidden")).with_prompt("Rename:", "abcd", 2);
        let area = Rect::new(0.0, 0.0, 400.0, 100.0);
        let mut above = Rect::default();
        let mut caret_x = 0.0;
        let Some(snapshot) = offscreen::render(400, 100, |frame| {
            frame.clear(Rgba::from(theme.background));
            above = bar.lend(&line, &notifier).draw(frame, area, &theme);
            // The edge, then `Rename:`, a space, and two characters, measured
            // in the proportional font the line is set in.
            let before = StyledText::new()
                .with(Span::new("Rename: ", ThemeToken::Accent.into()))
                .with(Span::new("ab", ThemeToken::Foreground.into()));
            caret_x = frame.cell_metrics().width + styled_label_width(frame, &theme, &before);
        }) else {
            return;
        };
        let metrics = snapshot.metrics();
        let middle = above.height + (100.0 - above.height) / 2.0;
        snapshot.assert_pixel(caret_x + 0.5, middle, theme.foreground, "the caret");
        let primary = Rect::new(metrics.width, above.height, 300.0, 100.0 - above.height);
        assert!(snapshot.contains_color(primary, theme.accent), "the label");
    }

    #[test]
    fn test_short_of_room_segments_take_their_short_texts_before_any_is_left_out() {
        let notifier = Notifier::new();
        let line = StatusLine::new(plain("f"))
            .with_segment(StatusSegment::new(plain("wide-quota")).with_short(plain("q")))
            .with_segment(StatusSegment::new(plain("tail")));
        let drawn = |width: u32| {
            let mut bar = StatusBar::new();
            let mut frame = offscreen::plain_frame(width, 100);
            let cols = frame.cell_metrics().cols_in(width as f32);
            let area = Rect::new(0.0, 0.0, width as f32, 100.0);
            bar.lend(&line, &notifier)
                .draw(&mut frame, area, &Theme::dark().with_grid_look());
            (cols, crate::testing::drawn_text(&frame).join("|"))
        };
        let (_, wide) = drawn(800);
        assert!(
            wide.contains("wide-quota") && wide.contains("tail"),
            "{wide}"
        );
        // An edge, the primary text, then 10 + 2 + 4 cells and an edge do not
        // fit 16 cells; the short text does.
        let metrics = offscreen::plain_frame(800, 100).cell_metrics();
        let narrow = (16.0 * metrics.width) as u32;
        let (cols, text) = drawn(narrow);
        assert!(cols < 1 + 1 + 1 + 10 + 2 + 4 + 1, "{cols} cells");
        assert!(!text.contains("wide-quota"), "{text}");
        assert!(text.contains('q') && text.contains("tail"), "{text}");
    }

    #[test]
    fn test_short_of_room_the_least_important_segment_goes_first_wherever_it_sits() {
        // 20 px hold two 6 px segments and a gap, not three.
        let layout = StatusLayout::new(20.0, 1.0, None, None, &[], &[(6.0, 2), (6.0, 0), (6.0, 1)]);
        let kept: Vec<usize> = layout.right.iter().map(|(index, _)| *index).collect();
        assert_eq!(kept, [0, 2], "the middle one, least important, went");
        let equal = StatusLayout::new(20.0, 1.0, None, None, &[], &[(6.0, 0), (6.0, 0), (6.0, 0)]);
        let kept: Vec<usize> = equal.right.iter().map(|(index, _)| *index).collect();
        assert_eq!(kept, [1, 2], "the leftmost of equals goes first");
    }

    /// A 16 pixel square SVG document filled red.
    const RED_SQUARE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="red"/></svg>"#;

    /// `line` drawn by `bar` on a plain frame 400 by 100 in the dark theme.
    fn draw_plain(bar: &mut StatusBar, line: &StatusLine) -> Frame {
        let mut frame = offscreen::plain_frame(400, 100);
        let area = Rect::new(0.0, 0.0, 400.0, 100.0);
        bar.lend(line, &Notifier::new())
            .draw(&mut frame, area, &Theme::dark());
        frame
    }

    /// The color the text run saying `text` was drawn in, in `frame`.
    fn run_color(frame: &Frame, text: &str) -> Option<Rgb> {
        frame
            .draw
            .text()
            .iter()
            .flat_map(|segment| &segment.runs)
            .find(|run| run.text.contains(text))
            .map(|run| run.color)
    }

    #[test]
    fn test_a_line_and_its_segments_read_back_what_they_were_built_with() {
        let segment = StatusSegment::new(plain("42%"))
            .with_short(plain("4"))
            .with_id("quota")
            .with_priority(3)
            .with_stale(true)
            .with_icon(red_square().colored());
        let line = StatusLine::new(plain("/query"))
            .with_mode(ModeBadge::new("INSERT", ThemeToken::Warning))
            .with_pending("2d")
            .with_prompt("Rename:", "abc", 1)
            .with_left(StatusSegment::new(plain("main")).with_icon("branch"))
            .with_segment(segment);
        assert_eq!(line.primary(), &plain("/query"));
        let mode = line.mode().expect("a mode");
        assert_eq!(
            (mode.label(), mode.color()),
            ("INSERT", ThemeToken::Warning)
        );
        assert_eq!(line.pending(), Some("2d"));
        let prompt = line.prompt().expect("a prompt");
        assert_eq!(
            (prompt.label(), prompt.text(), prompt.caret()),
            ("Rename:", "abc", 1)
        );
        let [left] = line.left() else {
            panic!("one left segment: {:?}", line.left());
        };
        assert_eq!(left.icon(), Some(&"branch".into()));
        assert!(!left.is_stale());
        let [right] = line.right() else {
            panic!("one right segment: {:?}", line.right());
        };
        assert_eq!(right.text(), &plain("42%"));
        assert_eq!(right.short(), Some(&plain("4")));
        assert_eq!(right.id(), Some("quota"));
        assert_eq!(right.priority(), 3);
        assert!(right.is_stale());
        assert_ne!(
            right.icon(),
            Some(&"quota".into()),
            "the later icon took the earlier one's place"
        );
    }

    #[test]
    fn test_a_stale_segment_is_drawn_in_the_muted_color() {
        let theme = Theme::dark();
        assert_ne!(theme.muted, theme.foreground);
        let line = StatusLine::new(plain("f"))
            .with_segment(StatusSegment::new(plain("fresh")))
            .with_segment(StatusSegment::new(plain("stale")).with_stale(true));
        let frame = draw_plain(&mut StatusBar::new(), &line);
        assert_eq!(run_color(&frame, "fresh"), Some(theme.foreground));
        assert_eq!(run_color(&frame, "stale"), Some(theme.muted));
    }

    #[test]
    fn test_a_stale_segments_icon_is_faded_in_its_own_colors_and_muted_otherwise() {
        let theme = Theme::dark();
        let drawn = |icon: AnyIcon, stale: bool| {
            let segment = StatusSegment::new(plain("logo"))
                .with_icon(icon)
                .with_stale(stale);
            let line = StatusLine::new(plain("f")).with_segment(segment);
            let frame = draw_plain(&mut StatusBar::new(), &line);
            let [picture] = frame.draw.pictures() else {
                panic!("one picture: {}", frame.draw.pictures().len());
            };
            (picture.tint, picture.opacity)
        };
        let colored = red_square().colored();
        assert_eq!(drawn(colored.clone(), false), (None, 1.0));
        assert_eq!(drawn(colored, true), (None, STALE_ICON_OPACITY));
        assert_eq!(drawn(red_square(), true), (Some(theme.muted), 1.0));
    }

    #[test]
    fn test_with_pending_ignores_an_empty_prefix() {
        assert_eq!(
            StatusLine::new(StyledText::new()).with_pending("").pending,
            None
        );
    }

    #[test]
    fn test_a_bar_given_a_background_is_filled_with_it() {
        let theme = Theme::dark();
        let mut bar = StatusBar::new().with_background(ThemeToken::Background);
        let notifier = Notifier::new();
        let line = StatusLine::new(Span::new("", ThemeToken::Foreground.into()));
        let area = Rect::new(0.0, 0.0, 400.0, 100.0);
        let mut above = Rect::default();
        let Some(snapshot) = offscreen::render(400, 100, |frame| {
            frame.clear(Rgba::from(theme.raised));
            above = bar.lend(&line, &notifier).draw(frame, area, &theme);
        }) else {
            return;
        };
        snapshot.assert_pixel(1.0, above.height + 2.0, theme.background, "the bar");
    }

    #[test]
    fn test_the_bar_paints_its_badge_and_a_message_over_the_primary_text() {
        let theme = Theme::dark();
        let mut bar = StatusBar::new();
        let mut notifier = Notifier::new();
        notifier.set_routing(Routing {
            cards_from: None,
            status_bar: true,
        });
        notifier.notify(Notice::error("failed"));
        let line = StatusLine::new(Span::new("MMMM", ThemeToken::Accent.into()))
            .with_mode(ModeBadge::new("INSERT", ThemeToken::Warning));
        let area = Rect::new(0.0, 0.0, 400.0, 100.0);
        let mut above = Rect::default();
        let Some(snapshot) = offscreen::render(400, 100, |frame| {
            frame.clear(Rgba::from(theme.background));
            above = bar.lend(&line, &notifier).draw(frame, area, &theme);
        }) else {
            return;
        };
        let measure = offscreen::plain_frame(400, 100);
        let space = label_space(&measure, &theme);
        let badge = ModeBadge::new("INSERT", ThemeToken::Warning).width(&measure, &theme);
        let top = above.height;
        snapshot.assert_pixel(1.0, top, theme.border, "the top border");
        snapshot.assert_pixel(1.0, top + 2.0, theme.surface, "the bar's left edge");
        snapshot.assert_pixel(space + 1.0, top + 2.0, theme.warning, "the badge");
        snapshot.assert_pixel(1.0, top - 1.0, theme.background, "above the bar");
        // The primary text starts after the edge, the badge, and a gap.
        let primary = Rect::new(2.0 * space + badge, top, 200.0, 100.0 - top);
        assert!(
            snapshot.contains_color(primary, theme.danger),
            "the message"
        );
        assert!(
            !snapshot.contains_color(primary, theme.accent),
            "the hidden text"
        );
    }

    #[test]
    fn test_status_bar_text_is_vertically_centered_below_the_border() {
        let theme = Theme::dark();
        let grid = Theme::dark().with_grid_look();
        let mut bar = StatusBar::new();
        let notifier = Notifier::new();
        let line = StatusLine::new(plain("")).with_prompt("Rename:", "abcd", 2);
        let area = Rect::new(0.0, 0.0, 400.0, 100.0);
        let mut above = Rect::default();
        let Some(snapshot) = offscreen::render(400, 100, |frame| {
            frame.clear(Rgba::from(theme.background));
            above = bar.lend(&line, &notifier).draw(frame, area, &grid);
        }) else {
            return;
        };
        let metrics = snapshot.metrics();
        let caret_x = 11.0 * metrics.width + 0.5;
        let interior_top = above.height + logical(STROKE, 1.0);
        let pad = logical(PADDING_Y, 1.0);
        assert_eq!(
            100.0 - interior_top,
            metrics.height + 2.0 * pad,
            "equal top and bottom padding below the border"
        );
        // Just inside the top and bottom padding is background; just inside
        // the text line's bounds is the caret.
        snapshot.assert_pixel(caret_x, interior_top + pad - 1.0, theme.surface, "top pad");
        snapshot.assert_pixel(
            caret_x,
            interior_top + pad + 0.5,
            theme.foreground,
            "caret top",
        );
        snapshot.assert_pixel(caret_x, 100.0 - pad - 0.5, theme.foreground, "caret bottom");
        snapshot.assert_pixel(caret_x, 100.0 - pad + 0.5, theme.surface, "bottom pad");

        let prop_line = StatusLine::new(plain("HHHH"));
        let mut prop_above = Rect::default();
        if let Some(prop_snap) = offscreen::render(400, 100, |frame| {
            frame.clear(Rgba::from(theme.background));
            frame.with_font(&crate::Font::new(13.5), |frame| {
                prop_above = bar.lend(&prop_line, &notifier).draw(frame, area, &theme);
            });
        }) {
            let mut min_y = 100u32;
            let mut max_y = 0u32;
            for y in (prop_above.height as u32 + 1)..100 {
                for x in 0..100 {
                    let p = prop_snap.pixel(x as f32 + 0.5, y as f32 + 0.5);
                    if p != theme.surface {
                        min_y = min_y.min(y);
                        max_y = max_y.max(y);
                    }
                }
            }
            let top_gap = min_y as f32 - (prop_above.height + logical(STROKE, 1.0));
            let bottom_gap = 99.0 - max_y as f32;
            assert_eq!(top_gap, bottom_gap, "min_y={min_y}, max_y={max_y}");
        }
    }
}
