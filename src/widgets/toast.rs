//! [`Toasts`]: the cards of a [`Notifier`] stacked in a corner of the window
//! (the bottom right unless [`Toasts::with_corner`] says another): the
//! toasts its [`Routing`](crate::Routing) makes cards, newest
//! nearest the corner, and above them each task under way shown as a card,
//! its bar filling as it goes.
//!
//! The notifier keeps what is shown and for how long; the cards only draw
//! it, lent to them with [`Toasts::lend`], and hand it the pointer. A toast
//! the pointer is over stays while it does, and shows a close button at its
//! right end; a click on it dismisses the toast, and a click elsewhere on
//! the toast answers [`ToastsResponse::Opened`]. A task that may be stopped
//! shows a Cancel button, whose click answers [`ToastsResponse::Cancelled`]
//! for the app to stop the work and finish the task. Expiry runs on the
//! event loop's deadlines, not by polling: [`Toasts::about_to_wait`],
//! called from [`Application::about_to_wait`](crate::Application::about_to_wait),
//! drops the toasts whose time is up and returns when the next goes, or
//! when a bar whose task has no known length moves next.
//!
//! [`Toasts::access`] describes the cards to screen readers, which read a
//! toast out as it appears; [`Toasts::access_action`] answers their clicks.

use std::collections::HashMap;
use std::time::Instant;

use accesskit::{Action, Live, Node, Role as AccessRole};

use super::super::app::access::AccessAction;
use super::super::app::context::EventCx;
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::widget::{Lent, Response, Widget};
use super::super::base::box_style::BoxStyle;
use super::super::base::clock;
use super::super::base::color::{Rgb, Rgba};
use super::super::base::geometry::{Point, Rect};
use super::super::base::look::{Interaction, Role};
use super::super::base::strings::{self, Strings};
use super::super::base::styled::{Span, StyledText};
use super::super::base::theme::{Theme, ThemeToken};
use super::super::input::event::{Input, PointerButton};
use super::super::render::any_icon::AnyIcon;
use super::super::render::icon::{Icon, logical};
use super::label::{draw_label, draw_styled_label, label_space, label_width, styled_label_width};
use super::popup::Popup;
use super::progress::ProgressBar;
use crate::base::notice::{Notifier, ProgressId, Severity, Task, Toast, ToastId};

// ========================================================================
// Constants
// ========================================================================

/// The space between the stack and the window's edges, in logical pixels.
const MARGIN: f32 = 14.0;

/// The space between two cards, in logical pixels.
const GAP: f32 = 10.0;

/// The space at the left and right of a card's content, in logical pixels.
const PADDING_X: f32 = 14.0;

/// The space above and below a card's content, in logical pixels.
const PADDING_Y: f32 = 12.0;

/// The width of the severity bar at a card's left, in logical pixels.
const SEVERITY_BAR: f32 = 3.0;

/// The side length of a severity icon before a card's text, in logical pixels.
const SEVERITY_ICON_SIZE: f32 = 20.0;

/// The space between a severity icon and the card's text, in logical pixels.
const SEVERITY_ICON_GAP: f32 = 10.0;

/// The narrowest a card's text is, in [`label_space`] units.
const MIN_TEXT_SPACES: f32 = 28.0;

/// The widest a card's text is, in [`label_space`] units; a longer
/// message ends in an ellipsis.
const MAX_TEXT_SPACES: f32 = 64.0;

/// The cells a toast's close button takes at its right end.
const CLOSE_CELLS: usize = 2;

/// The space at each side of a task's Cancel button's label, and after
/// the button, in [`label_space`] units.
const CANCEL_PADDING_SPACES: f32 = 1.0;

/// What follows a card's source before its message.
const SOURCE_SEPARATOR: &str = ": ";

/// What stands between a task's title and its step.
const STEP_SEPARATOR: &str = " \u{00b7} ";

/// The child of the cards' node that the toasts' nodes are named under.
const TOAST_NODES: u64 = 0;

/// The child of the cards' node that the tasks' nodes are named under.
const TASK_NODES: u64 = 1;

/// The child of a card's node that is its button.
const BUTTON_NODE: u64 = 0;

/// The child of a task's node that is its bar.
const BAR_NODE: u64 = 1;

// ========================================================================
// Data Structures
// ========================================================================

/// A corner of the window the toasts stack in.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Corner {
    /// The bottom left corner.
    BottomLeft,
    /// The bottom right corner.
    BottomRight,
    /// The top left corner.
    TopLeft,
    /// The top right corner.
    TopRight,
}

/// The cards of a window's notifier. It keeps only what drawing them
/// needs: the corner, where each card was drawn, the one under the
/// pointer, and each task's bar.
#[derive(Clone, Debug)]
pub struct Toasts {
    /// Each task card's bar, by task.
    bars: HashMap<ProgressId, ProgressBar>,
    /// The corner the stack grows from.
    corner: Corner,
    /// Where each card was drawn last, nearest the corner first.
    drawn: Vec<DrawnCard>,
    /// The card under the pointer, if any.
    hovered: Option<Card>,
    /// The app's icons by severity, for [`SeverityMark::Icon`].
    icons: HashMap<Severity, AnyIcon>,
    /// How a card shows its severity.
    mark: SeverityMark,
}

/// How a [`Toasts`] card shows how serious it is.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum SeverityMark {
    /// A thin bar in the severity's color along the card's left edge. The
    /// default.
    #[default]
    Bar,
    /// An icon in the severity's color before the text: an information
    /// sign, a warning sign, a cross for an error, a slashed circle for a
    /// refusal. A task's card keeps the room empty, so the texts line up.
    Icon,
}

/// One card: a toast or a task.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Card {
    /// A task under way.
    Task(ProgressId),
    /// A toast.
    Toast(ToastId),
}

/// A card as last drawn, for the pointer and screen readers.
#[derive(Clone, Debug, PartialEq)]
struct DrawnCard {
    /// Its button: a toast's close, a task's Cancel; `None` for a task that
    /// cannot be stopped.
    button: Option<Rect>,
    /// What its button is called.
    button_name: String,
    /// What it shows.
    card: Card,
    /// Its box.
    rect: Rect,
    /// All it says, whole even where the card cuts it.
    said: String,
    /// How much it matters, when it is a toast.
    severity: Option<Severity>,
}

/// What became of an input offered to the [`Toasts`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ToastsResponse {
    /// The task's Cancel button was clicked: stop its work, then finish it
    /// on the notifier.
    Cancelled(ProgressId),
    /// The toast's close button was clicked, and it is gone.
    Closed(ToastId),
    /// The input was the cards' (the pointer moving over them).
    Handled,
    /// The input was not the cards'.
    Ignored,
    /// The toast was clicked outside its close button: show more of it,
    /// such as the notifications it is one of.
    Opened(ToastId),
}

/// What an input over the cards does to the notifier's toasts.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct ToastEffect {
    /// The toast whose close button was clicked, to dismiss.
    pub(crate) dismiss: Option<ToastId>,
    /// The toast to hold while the pointer is over it (`Some(None)`: hold
    /// none), when that changed.
    pub(crate) hold: Option<Option<ToastId>>,
}

/// A card as drawn: the toast or the task it shows.
#[derive(Clone, Copy, Debug)]
enum Shown<'a> {
    /// A task under way.
    Task(&'a Task),
    /// A toast.
    Toast(&'a Toast),
}

// ========================================================================
// Toasts Implementations
// ========================================================================

impl Toasts {
    /// Cards stacked from the bottom right corner.
    pub fn new() -> Self {
        Self {
            bars: HashMap::new(),
            corner: Corner::BottomRight,
            drawn: Vec::new(),
            hovered: None,
            icons: HashMap::new(),
            mark: SeverityMark::default(),
        }
    }

    /// Uses `icon` for `severity` when [`SeverityMark::Icon`] is set, drawn
    /// in the severity's color.
    pub fn with_icon(mut self, severity: Severity, icon: impl Into<AnyIcon>) -> Self {
        self.icons.insert(severity, icon.into());
        self
    }

    /// These cards showing their severity as `mark` says.
    pub fn with_severity_mark(self, mark: SeverityMark) -> Self {
        Self { mark, ..self }
    }

    /// These cards stacked from `corner`: down from a top corner, up from a
    /// bottom one.
    pub fn with_corner(self, corner: Corner) -> Self {
        Self { corner, ..self }
    }

    /// The cards lent `notifier`, whose toasts and tasks they draw and
    /// whose toasts they hold and dismiss, as a [`Widget`].
    pub fn lend<'a>(&'a mut self, notifier: &'a mut Notifier) -> Lent<'a, Self, &'a mut Notifier> {
        Lent::new(self, notifier)
    }

    /// The card drawn last at `point`, if any.
    fn card_at(&self, point: Point) -> Option<Card> {
        self.drawn
            .iter()
            .find(|drawn| drawn.rect.contains(point))
            .map(|drawn| drawn.card)
    }

    /// Follows `input` over the cards of `notifier`.
    fn handle_input(
        &mut self,
        notifier: &mut Notifier,
        input: &Input,
        cx: &mut EventCx<'_>,
    ) -> ToastsResponse {
        let (response, effect) = self.follow(input, cx);
        effect.apply(notifier, clock::now());
        response
    }

    /// Follows `input` over the cards as last drawn: what it answers, and
    /// what it does to the notifier's toasts, for the caller to apply to
    /// the notifier (the element tree applies it once the tree is
    /// dropped).
    pub(crate) fn follow(
        &mut self,
        input: &Input,
        cx: &mut EventCx<'_>,
    ) -> (ToastsResponse, ToastEffect) {
        let mut effect = ToastEffect::default();
        let response = match input {
            Input::PointerMoved(point) => {
                let hovered = self.card_at(*point);
                if hovered != self.hovered {
                    self.hovered = hovered;
                    effect.hold = Some(held_toast(hovered));
                    cx.request_redraw();
                }
                match hovered {
                    Some(_) => ToastsResponse::Handled,
                    None => ToastsResponse::Ignored,
                }
            }
            Input::PointerLeft => {
                if self.hovered.take().is_some() {
                    effect.hold = Some(None);
                    cx.request_redraw();
                }
                ToastsResponse::Ignored
            }
            Input::PointerButton(button)
                if button.button == PointerButton::Left && button.pressed =>
            {
                let pressed = self.drawn.iter().find(|drawn| {
                    drawn
                        .button
                        .is_some_and(|rect| rect.contains(button.position))
                });
                match pressed.map(|drawn| drawn.card) {
                    None => match self.card_at(button.position) {
                        Some(Card::Toast(toast)) => ToastsResponse::Opened(toast),
                        Some(Card::Task(_)) => ToastsResponse::Handled,
                        None => ToastsResponse::Ignored,
                    },
                    Some(card) => {
                        cx.request_redraw();
                        return self.press_button(card);
                    }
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
            | Input::Wheel(_) => ToastsResponse::Ignored,
        };
        (response, effect)
    }

    /// Presses the button of `card`: a task's Cancel asks to stop it, a
    /// toast's close dismisses it.
    fn press_button(&mut self, card: Card) -> (ToastsResponse, ToastEffect) {
        match card {
            Card::Task(task) => (ToastsResponse::Cancelled(task), ToastEffect::default()),
            Card::Toast(toast) => {
                self.hovered = None;
                let effect = ToastEffect {
                    dismiss: Some(toast),
                    hold: Some(None),
                };
                (ToastsResponse::Closed(toast), effect)
            }
        }
    }

    /// Describes the cards as last drawn to screen readers as `id`: a group
    /// of each toast, read out as it appears (an error at once, the rest
    /// when the reader is next silent), and each task with its bar, all
    /// with their buttons. Nothing while no card shows.
    pub fn access(&self, frame: &mut Frame, id: FocusId) {
        self.describe(frame, id, true);
    }

    /// Describes the cards as [`Toasts::access`] does, a toast itself
    /// taking clicks only when it `opens`.
    pub(crate) fn describe(&self, frame: &mut Frame, id: FocusId, opens: bool) {
        let Some(area) = self.cards_rect() else {
            return;
        };
        frame.enter_access(id, area, Node::new(AccessRole::Group));
        for drawn in &self.drawn {
            let card_id = drawn.card.node_id(id);
            let mut node = match drawn.severity {
                Some(Severity::Error) => {
                    let mut node = Node::new(AccessRole::Alert);
                    node.set_live(Live::Assertive);
                    node
                }
                Some(Severity::Info | Severity::Refusal | Severity::Warning) => {
                    let mut node = Node::new(AccessRole::Status);
                    node.set_live(Live::Polite);
                    node
                }
                None => Node::new(AccessRole::Group),
            };
            node.set_label(drawn.said.as_str());
            if opens && drawn.severity.is_some() {
                node.add_action(Action::Click);
            }
            frame.enter_access(card_id, drawn.rect, node);
            if let Card::Task(task) = drawn.card
                && let Some(bar) = self.bars.get(&task)
            {
                bar.access(frame, card_id.child(BAR_NODE));
            }
            if let Some(rect) = drawn.button {
                let mut button = Node::new(AccessRole::Button);
                button.set_label(drawn.button_name.as_str());
                button.add_action(Action::Click);
                // Not read out with the toast it closes.
                button.set_live(Live::Off);
                frame.access(card_id.child(BUTTON_NODE), rect, button);
            }
            frame.leave_access();
        }
        frame.leave_access();
    }

    /// Does what a screen reader's `action` on the cards described as `id`
    /// asks: a click on a toast's or a task's button, or on a toast itself,
    /// answers as the pointer's does, dismissing a toast closed from
    /// `notifier`. Ignored for other actions and nodes.
    pub fn access_action(
        &mut self,
        id: FocusId,
        action: AccessAction,
        notifier: &mut Notifier,
    ) -> ToastsResponse {
        let (response, effect) = self.follow_action(id, action);
        effect.apply(notifier, clock::now());
        response
    }

    /// What a screen reader's `action` answers, and what it does to the
    /// notifier's toasts, for the caller to apply as with
    /// [`Toasts::follow`].
    pub(crate) fn follow_action(
        &mut self,
        id: FocusId,
        action: AccessAction,
    ) -> (ToastsResponse, ToastEffect) {
        let ignored = (ToastsResponse::Ignored, ToastEffect::default());
        let AccessAction::Click(target) = action else {
            return ignored;
        };
        let button = |drawn: &&DrawnCard| {
            drawn.button.is_some() && drawn.card.node_id(id).child(BUTTON_NODE) == target
        };
        if let Some(card) = self.drawn.iter().find(button).map(|drawn| drawn.card) {
            return self.press_button(card);
        }
        self.drawn
            .iter()
            .find(|drawn| drawn.card.node_id(id) == target)
            .and_then(|drawn| held_toast(Some(drawn.card)))
            .map_or(ignored, |toast| {
                (ToastsResponse::Opened(toast), ToastEffect::default())
            })
    }

    /// The smallest rectangle around every card drawn last, or `None` when
    /// none was.
    pub(crate) fn cards_rect(&self) -> Option<Rect> {
        self.drawn.iter().map(|drawn| drawn.rect).reduce(|a, b| {
            let x = a.x.min(b.x);
            let y = a.y.min(b.y);
            let right = (a.x + a.width).max(b.x + b.width);
            let bottom = (a.y + a.height).max(b.y + b.height);
            Rect::new(x, y, right - x, bottom - y)
        })
    }

    /// Steps the task bars' sweeps, returning when one moves next.
    pub(crate) fn step_bars(&mut self, cx: &mut EventCx<'_>) -> Option<Instant> {
        self.bars
            .values_mut()
            .filter_map(|bar| bar.about_to_wait(cx))
            .min()
    }

    /// Draws `notifier`'s cards in the corner of `area`, in the overlay.
    pub(crate) fn draw_cards(
        &mut self,
        notifier: &Notifier,
        frame: &mut Frame,
        area: Rect,
        theme: &Theme,
    ) {
        let metrics = frame.cell_metrics();
        let scale_factor = frame.scale_factor();
        let padding_x = logical(PADDING_X, scale_factor);
        let padding_y = logical(PADDING_Y, scale_factor);
        let space = label_space(frame, theme);
        let icon_size = logical(SEVERITY_ICON_SIZE, scale_factor);
        let icon_gap = logical(SEVERITY_ICON_GAP, scale_factor);
        let inset = Popup::inset(&theme.shape, scale_factor);
        // The room the severity mark takes before the text's padding.
        let lead = match self.mark {
            SeverityMark::Bar => logical(SEVERITY_BAR, scale_factor),
            SeverityMark::Icon => icon_size + icon_gap,
        };
        let cards: Vec<Shown> = notifier
            .cards()
            .map(Shown::Toast)
            .chain(
                notifier
                    .tasks()
                    .iter()
                    .filter(|task| task.card)
                    .map(Shown::Task),
            )
            .collect();
        let line = metrics.height;
        let min_body_height = match self.mark {
            SeverityMark::Bar => 0.0,
            SeverityMark::Icon => icon_size,
        };
        let sizes: Vec<(f32, f32)> = cards
            .iter()
            .map(|shown| {
                let room = text_room(styled_label_width(frame, theme, &shown.line(theme)), space);
                let button = shown.button_width(frame, theme);
                let width = room + button + 2.0 * (padding_x + inset) + lead;
                let lines = shown.lines() as f32;
                let body_height = (lines * line).max(min_body_height);
                (width.ceil(), body_height + 2.0 * (padding_y + inset))
            })
            .collect();
        let rects = stack_rects(
            area,
            &sizes,
            self.corner,
            logical(MARGIN, scale_factor),
            logical(GAP, scale_factor),
        );
        self.bars
            .retain(|id, _| notifier.tasks().iter().any(|task| task.id == *id));
        self.drawn.clear();
        // Every card's shadow first, so it stays under the text of the card
        // next to it.
        let style = Popup::style(theme, scale_factor);
        let shadow_only = BoxStyle {
            border: None,
            fill: Rgba::new(0, 0, 0, 0),
            ..style
        };
        let card_style = BoxStyle {
            shadow: None,
            ..style
        };
        frame.overlay(|frame| {
            for rect in &rects {
                frame.draw_box(*rect, &shadow_only);
            }
        });
        for (shown, rect) in cards.iter().zip(rects) {
            let open = frame.overlay(|frame| frame.open_box(rect, &card_style));
            let popup = Popup::with_rect(rect);
            let content = popup.content(&theme.shape, scale_factor);
            let lines_height = shown.lines() as f32 * line;
            let origin_y = (content.y + (content.height - lines_height) / 2.0).round();
            let origin = Point::new(content.x + lead + padding_x, origin_y);
            let label = shown.line(theme);
            let room = text_room(styled_label_width(frame, theme, &label), space);
            let hovered = self.hovered == Some(shown.card());
            let button_width = shown.button_width(frame, theme);
            let button = shown.button_rect(rect, origin.y, button_width, (metrics.height, space));
            let color = shown.color(theme);
            let bars = &mut self.bars;
            let icons = &self.icons;
            let mark = self.mark;
            frame.overlay(|frame| {
                match (mark, shown.severity()) {
                    (SeverityMark::Bar, _) => {
                        frame.fill_rect(
                            Rect::new(content.x, content.y, lead, content.height),
                            color,
                        );
                    }
                    (SeverityMark::Icon, Some(severity)) => {
                        let own = || AnyIcon::from(Icon::of_severity(severity));
                        let icon = icons.get(&severity).cloned().unwrap_or_else(own);
                        let icon_y = (content.y + (content.height - icon_size) / 2.0).round();
                        let icon_rect =
                            Rect::new(content.x + padding_x, icon_y, icon_size, icon_size);
                        frame.draw_icon(icon, icon_rect, theme, color);
                    }
                    (SeverityMark::Icon, None) => {}
                }
                let at = origin;
                let clip = Rect::new(at.x, at.y, room, metrics.height);
                draw_styled_label(frame, theme, &label, at, clip);
                match shown {
                    Shown::Toast(_) => {
                        if let (true, Some(close)) = (hovered, button) {
                            let at = Rect::new(close.x, at.y, close.width, metrics.height);
                            frame.draw_button_icon(Icon::Close, at, theme.muted);
                        }
                    }
                    Shown::Task(task) => {
                        if let Some(cancel) = button {
                            let state = Interaction {
                                hover: f32::from(u8::from(hovered)),
                                ..Interaction::default()
                            };
                            let fill = theme.look(Role::Quiet, state, 1.0).over(theme.raised);
                            frame.fill_rect(cancel, fill);
                            let label_x = cancel.x + CANCEL_PADDING_SPACES * space;
                            let label = theme.strings.cancel.as_ref();
                            let label_at = Point::new(label_x, at.y);
                            draw_label(frame, theme, label, label_at, theme.foreground);
                        }
                        let track = Rect::new(
                            origin.x,
                            origin.y + line,
                            (content.x + content.width - padding_x - origin.x).max(0.0),
                            line,
                        );
                        let progress = bars.entry(task.id).or_default();
                        progress.set_fraction(task.fraction);
                        progress.draw(frame, track, theme);
                    }
                }
            });
            frame.close_box(open);
            self.drawn.push(DrawnCard {
                button,
                button_name: shown.button_name(&theme.strings).to_owned(),
                card: shown.card(),
                rect,
                said: label.words(),
                severity: shown.severity(),
            });
        }
    }
}

impl Response for ToastsResponse {
    fn is_ignored(&self) -> bool {
        matches!(self, Self::Ignored)
    }
}

impl Default for Toasts {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for Lent<'_, Toasts, &mut Notifier> {
    type Output = ();
    type Response = ToastsResponse;

    /// Follows the pointer over the cards: the toast under it stays while it
    /// does, a click on its close button dismisses it, and a click on a
    /// task's Cancel button answers [`ToastsResponse::Cancelled`].
    fn handle(&mut self, input: &Input, cx: &mut EventCx<'_>) -> ToastsResponse {
        self.widget.handle_input(self.model, input, cx)
    }

    /// Draws the cards in the corner of `area`, in the overlay.
    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) {
        self.widget.draw_cards(self.model, frame, area, theme);
    }

    /// Drops the lent notifier's toasts whose time is up, asking for a
    /// redraw when any went, steps the task bars' sweeps, and returns when
    /// the next toast goes or a bar moves next.
    fn about_to_wait(&mut self, cx: &mut EventCx<'_>) -> Option<Instant> {
        let notifier = &mut *self.model;
        if notifier.toasts_mut().expire(clock::now()) {
            cx.request_redraw();
        }
        let bars = self.widget.step_bars(cx);
        bars.into_iter()
            .chain(notifier.toasts().next_expiry())
            .min()
    }
}

// ========================================================================
// Card Implementations
// ========================================================================

impl Card {
    /// Its node's id among the cards described as `id`: its own for as long
    /// as it shows, wherever it moves in the stack.
    fn node_id(self, id: FocusId) -> FocusId {
        match self {
            Self::Task(task) => id.child(TASK_NODES).child(task.0),
            Self::Toast(toast) => id.child(TOAST_NODES).child(toast.0),
        }
    }
}

// ========================================================================
// ToastEffect Implementations
// ========================================================================

impl ToastEffect {
    /// Does to `notifier` what the input asked, at `now`.
    pub(crate) fn apply(&self, notifier: &mut Notifier, now: Instant) {
        if let Some(toast) = self.dismiss {
            notifier.toasts_mut().dismiss(toast);
        }
        if let Some(held) = self.hold {
            notifier.toasts_mut().hold(held, now);
        }
    }
}

// ========================================================================
// Shown Implementations
// ========================================================================

impl Shown<'_> {
    /// The card it is.
    fn card(&self) -> Card {
        match self {
            Self::Task(task) => Card::Task(task.id),
            Self::Toast(toast) => Card::Toast(toast.id),
        }
    }

    /// Who says it, if named.
    fn source(&self) -> Option<&str> {
        match self {
            Self::Task(task) => task.source.as_deref(),
            Self::Toast(toast) => toast.source.as_deref(),
        }
    }

    /// What it says after its source: a toast's text, counted in
    /// `strings`' words when it came more than once; a task's title and
    /// step.
    fn message(&self, strings: &Strings) -> String {
        match self {
            Self::Task(task) => match &task.step {
                Some(step) => format!("{}{STEP_SEPARATOR}{step}", task.title),
                None => task.title.clone(),
            },
            Self::Toast(toast) => strings::repeated(strings, &toast.text, toast.repeats),
        }
    }

    /// All it says as its label, in `theme`'s words and colors: its
    /// source muted, then its message, ending in an ellipsis when cut.
    fn line(&self, theme: &Theme) -> StyledText {
        let mut line = StyledText::new().with_ellipsis();
        if let Some(source) = self.source() {
            let lead = format!("{source}{SOURCE_SEPARATOR}");
            line.push(Span::new(lead, ThemeToken::Muted.into()));
        }
        let message = self.message(&theme.strings);
        line.push(Span::new(message, ThemeToken::Foreground.into()));
        line
    }

    /// The lines it takes: a task's second is its bar.
    fn lines(&self) -> usize {
        match self {
            Self::Task(_) => 2,
            Self::Toast(_) => 1,
        }
    }

    /// What its button is called, in `strings`' words.
    fn button_name<'s>(&self, strings: &'s Strings) -> &'s str {
        match self {
            Self::Task(_) => &strings.cancel,
            Self::Toast(_) => &strings.close,
        }
    }

    /// How wide its button at the right end is, in pixels: a Cancel label
    /// measured as it is drawn, padded on both sides; nothing for a task
    /// that cannot be cancelled.
    fn button_width(&self, frame: &Frame, theme: &Theme) -> f32 {
        match self {
            Self::Task(task) if task.cancellable => {
                let padding = 2.0 * CANCEL_PADDING_SPACES * label_space(frame, theme);
                (label_width(frame, theme, &theme.strings.cancel) + padding).ceil()
            }
            Self::Task(_) => 0.0,
            Self::Toast(_) => CLOSE_CELLS as f32 * frame.cell_metrics().width,
        }
    }

    /// Its button `width` wide in the card at `rect`, on the line starting
    /// at `top`, `line` tall, with [`label_space`] units of `space` pixels:
    /// a task's Cancel on its first line, a space short of the card's right
    /// end, a toast's close down its right end; `None` when it has none.
    fn button_rect(
        &self,
        rect: Rect,
        top: f32,
        width: f32,
        (line, space): (f32, f32),
    ) -> Option<Rect> {
        (width > 0.0).then(|| match self {
            Self::Task(_) => Rect::new(
                rect.x + rect.width - width - CANCEL_PADDING_SPACES * space,
                top,
                width,
                line,
            ),
            Self::Toast(_) => Rect::new(rect.x + rect.width - width, rect.y, width, rect.height),
        })
    }

    /// Its severity when it is a toast; `None` for a task, which has none.
    fn severity(&self) -> Option<Severity> {
        match self {
            Self::Task(_) => None,
            Self::Toast(toast) => Some(toast.severity),
        }
    }

    /// The color of its severity mark.
    fn color(&self, theme: &Theme) -> Rgb {
        match self {
            Self::Task(_) => theme.accent,
            Self::Toast(toast) => toast.severity.color(theme),
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The toast to keep on screen while the pointer is over `card`.
fn held_toast(card: Option<Card>) -> Option<ToastId> {
    match card {
        Some(Card::Toast(toast)) => Some(toast),
        Some(Card::Task(_)) | None => None,
    }
}

/// How wide the room for a card's text is, in pixels, when its label is
/// `width` wide, in [`label_space`] units of `space` pixels: the label's
/// width, held between [`MIN_TEXT_SPACES`] and [`MAX_TEXT_SPACES`].
fn text_room(width: f32, space: f32) -> f32 {
    width.clamp(MIN_TEXT_SPACES * space, MAX_TEXT_SPACES * space)
}

/// Boxes of `sizes` (width, height), the first in `corner` of `window` and
/// each next one stacked away from it, `margin` from the edges and `gap`
/// apart, aligned on the corner's side.
fn stack_rects(
    window: Rect,
    sizes: &[(f32, f32)],
    corner: Corner,
    margin: f32,
    gap: f32,
) -> Vec<Rect> {
    let left = window.x + margin;
    let right = window.x + window.width - margin;
    let (top, bottom) = (window.y + margin, window.y + window.height - margin);
    let mut along = 0.0;
    sizes
        .iter()
        .map(|&(width, height)| {
            let x = match corner {
                Corner::BottomLeft | Corner::TopLeft => left,
                Corner::BottomRight | Corner::TopRight => right - width,
            };
            let y = match corner {
                Corner::BottomLeft | Corner::BottomRight => bottom - along - height,
                Corner::TopLeft | Corner::TopRight => top + along,
            };
            along += height + gap;
            Rect::new(x, y, width, height)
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
    use crate::base::notice::Routing;
    use crate::base::notice::{Notice, Progress, Severity};
    use crate::input::event::ButtonInput;
    use crate::testing::{
        TestWindow, access_node, access_tree, drawn_text, node_named, own_icons, ui_text,
    };

    /// A left press at `point`.
    fn press(point: Point) -> Input {
        Input::PointerButton(ButtonInput::press(PointerButton::Left, point))
    }

    /// The middle of `rect`.
    fn middle(rect: Rect) -> Point {
        Point::new(rect.x + rect.width / 2.0, rect.y + rect.height / 2.0)
    }

    /// The button drawn on `card`.
    fn button(toasts: &Toasts, card: Card) -> Rect {
        toasts
            .drawn
            .iter()
            .find(|drawn| drawn.card == card)
            .and_then(|drawn| drawn.button)
            .expect("a button")
    }

    #[test]
    fn test_the_stack_grows_up_from_the_bottom_right_corner() {
        let window = Rect::new(0.0, 0.0, 800.0, 600.0);
        let sizes = [(200.0, 40.0), (300.0, 40.0)];
        let rects = stack_rects(window, &sizes, Corner::BottomRight, 12.0, 8.0);
        assert_eq!(rects[0], Rect::new(588.0, 548.0, 200.0, 40.0));
        assert_eq!(rects[1], Rect::new(488.0, 500.0, 300.0, 40.0));
        let rects = stack_rects(window, &sizes, Corner::TopLeft, 12.0, 8.0);
        assert_eq!(rects[0], Rect::new(12.0, 12.0, 200.0, 40.0));
        assert_eq!(
            rects[1],
            Rect::new(12.0, 60.0, 300.0, 40.0),
            "down from the top"
        );
    }

    #[test]
    fn test_a_card_makes_room_for_wide_characters_within_its_bounds() {
        let frame = crate::app::offscreen::plain_frame(400, 100);
        let metrics = frame.cell_metrics();
        let room = |text: &str| {
            let label = StyledText::plain(text, ThemeToken::Foreground.into());
            let width = styled_label_width(&frame, &Theme::dark().with_grid_look(), &label);
            text_room(width, metrics.width) / metrics.width
        };
        assert_eq!(room(&"x".repeat(80)), MAX_TEXT_SPACES);
        assert_eq!(room("hi"), MIN_TEXT_SPACES);
        assert_eq!(room(&"漢".repeat(20)), 40.0, "two cells each");
    }

    #[test]
    fn test_an_icon_marked_card_shows_its_severitys_icon_before_its_text() {
        let drawn = |mark: SeverityMark| {
            let mut notifier = Notifier::new();
            notifier.notify(Notice::error("push failed"));
            let mut toasts = Toasts::new().with_severity_mark(mark);
            let mut frame = offscreen::plain_frame(800, 600);
            let bounds = frame.bounds();
            toasts
                .lend(&mut notifier)
                .draw(&mut frame, bounds, &Theme::dark());
            own_icons(&frame)
        };
        assert_eq!(drawn(SeverityMark::Icon), [Icon::Error]);
        assert_eq!(drawn(SeverityMark::Bar), []);
    }

    #[test]
    fn test_only_the_toasts_routed_to_cards_and_the_carded_tasks_are_drawn() {
        let mut notifier = Notifier::new();
        notifier.notify(Notice::info("copied"));
        notifier.notify(Notice::error("push failed").from_source("git"));
        let now = Instant::now();
        notifier.start(Progress::new("Indexing"), now);
        notifier.start(Progress::new("Building").as_card(), now);
        let mut toasts = Toasts::new();
        let mut frame = offscreen::plain_frame(800, 600);
        let bounds = frame.bounds();
        toasts
            .lend(&mut notifier)
            .draw(&mut frame, bounds, &Theme::dark());
        let text = drawn_text(&frame).join("|");
        assert!(text.contains("push failed"), "{text}");
        assert!(text.contains("Building"), "{text}");
        assert!(!text.contains("copied"), "a status bar message: {text}");
        assert!(!text.contains("Indexing"), "a status bar task: {text}");
        assert!(
            toasts
                .lend(&mut notifier)
                .about_to_wait(&mut TestWindow::new(800, 600).cx())
                .is_some(),
            "a bar of unknown length sweeps"
        );
    }

    #[test]
    fn test_close_dismisses_a_toast_and_cancel_asks_to_stop_a_task() {
        let mut notifier = Notifier::new();
        notifier.notify(Notice::error("push failed"));
        let build = notifier.start(
            Progress::new("Building").cancellable().as_card(),
            Instant::now(),
        );
        let mut toasts = Toasts::new();
        let mut window = TestWindow::new(800, 600);
        let bounds = Rect::new(0.0, 0.0, 800.0, 600.0);
        toasts
            .lend(&mut notifier)
            .draw(&mut window.frame(), bounds, &Theme::dark());
        let cancel = button(&toasts, Card::Task(build));
        let answer = window.send(&press(middle(cancel)), |input, cx| {
            toasts.lend(&mut notifier).handle(input, cx)
        });
        assert_eq!(answer, ToastsResponse::Cancelled(build));
        let toast = notifier
            .cards()
            .next()
            .map(|toast| toast.id)
            .expect("the toast");
        let close = button(&toasts, Card::Toast(toast));
        let answer = window.send(&press(middle(close)), |input, cx| {
            toasts.lend(&mut notifier).handle(input, cx)
        });
        assert_eq!(answer, ToastsResponse::Closed(toast));
        assert_eq!(notifier.cards().count(), 0);
        notifier.notify(Notice::error("pull failed"));
        toasts
            .lend(&mut notifier)
            .draw(&mut window.frame(), bounds, &Theme::dark());
        let card = toasts.drawn[0].rect;
        let body = Point::new(card.x + 4.0, card.y + card.height / 2.0);
        let answer = window.send(&press(body), |input, cx| {
            toasts.lend(&mut notifier).handle(input, cx)
        });
        assert!(matches!(answer, ToastsResponse::Opened(_)), "{answer:?}");
    }

    #[test]
    fn test_a_toast_under_the_pointer_stays_past_its_time() {
        let mut notifier = Notifier::new();
        notifier.notify(Notice::error("push failed"));
        let mut toasts = Toasts::new();
        let mut window = TestWindow::new(800, 600);
        let bounds = Rect::new(0.0, 0.0, 800.0, 600.0);
        toasts
            .lend(&mut notifier)
            .draw(&mut window.frame(), bounds, &Theme::dark());
        let card = toasts.drawn[0].rect;
        window.send(&Input::PointerMoved(middle(card)), |input, cx| {
            toasts.lend(&mut notifier).handle(input, cx)
        });
        assert!(notifier.toasts().held().is_some());
        assert_eq!(notifier.toasts().next_expiry(), None, "held");
    }

    #[test]
    fn test_an_svg_icon_replaces_mistys_own_at_full_icon_size() {
        let svg = crate::Svg::parse(
            br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><rect width="16" height="16"/></svg>"#,
        )
        .expect("a valid svg");
        let mut notifier = Notifier::new();
        notifier.notify(Notice::warning(
            r#"keybindings.kdl: window: "none" is not a chord"#,
        ));
        let mut toasts = Toasts::new()
            .with_severity_mark(SeverityMark::Icon)
            .with_icon(Severity::Warning, svg);
        let mut frame = offscreen::plain_frame(800, 600);
        let bounds = frame.bounds();
        toasts
            .lend(&mut notifier)
            .draw(&mut frame, bounds, &Theme::dark());
        let text = drawn_text(&frame);
        assert_eq!(own_icons(&frame), [], "the app's icon replaces misty's");
        assert!(
            text.iter()
                .any(|segment| segment.contains(r#"window: "none" is not a chord"#)),
            "long warning fits without truncation: {text:?}"
        );
        assert_eq!(frame.overlay.pictures().len(), 1, "one svg icon drawn");
        let icon_rect = frame.overlay.pictures()[0].rect;
        assert_eq!(icon_rect.width, SEVERITY_ICON_SIZE);
        assert_eq!(icon_rect.height, SEVERITY_ICON_SIZE);
    }

    /// The cards' id in these tests.
    const CARDS: FocusId = FocusId::new("cards");

    /// What `toasts`, drawn from `notifier`, describe.
    fn described(toasts: &mut Toasts, notifier: &mut Notifier) -> Frame {
        let mut frame = offscreen::plain_frame(800, 600);
        let bounds = frame.bounds();
        toasts
            .lend(notifier)
            .draw(&mut frame, bounds, &Theme::dark());
        toasts.access(&mut frame, CARDS);
        frame
    }

    #[test]
    fn test_the_cards_are_described_with_their_whole_text_and_toasts_are_read_out() {
        let mut notifier = Notifier::new();
        notifier.set_routing(Routing {
            cards_from: Some(Severity::Info),
            status_bar: true,
        });
        let mut toasts = Toasts::new();
        let frame = described(&mut toasts, &mut notifier);
        assert_eq!(ui_text(&frame, "w"), "Window \"w\" focused\n", "no cards");
        let long = "x".repeat(200);
        notifier.notify(Notice::error(long.as_str()).from_source("git"));
        notifier.notify(Notice::info("saved"));
        let task = Progress::new("Building").cancellable().as_card();
        let task = notifier.start(task, Instant::now());
        notifier.set_fraction(task, Some(0.5));
        let frame = described(&mut toasts, &mut notifier);
        let expected = format!(
            "Window \"w\" focused\n  Group\n    Status \"saved\"\n      Button \"Close\"\n    \
             Alert \"git: {long}\"\n      Button \"Close\"\n    Group \"Building\"\n      \
             ProgressIndicator value=50\n      Button \"Cancel\"\n"
        );
        assert_eq!(ui_text(&frame, "w"), expected);
        let tree = access_tree(&frame, "w");
        let live = |name: &str| {
            let id = node_named(&frame, name).expect(name);
            access_node(&tree, id).and_then(Node::live)
        };
        assert_eq!(live("saved"), Some(Live::Polite));
        assert_eq!(live(&format!("git: {long}")), Some(Live::Assertive));
        assert_eq!(live("Building"), None, "a task's steps are not read out");
        assert_eq!(live("Close"), Some(Live::Off), "nor a toast's button");
    }

    #[test]
    fn test_a_screen_readers_click_on_a_card_answers_as_the_pointers() {
        let mut notifier = Notifier::new();
        notifier.notify(Notice::error("push failed"));
        let task = Progress::new("Building").cancellable().as_card();
        let task = notifier.start(task, Instant::now());
        let mut toasts = Toasts::new();
        let frame = described(&mut toasts, &mut notifier);
        let toast = notifier.cards().next().expect("the toast").id;
        let mut click = |name: &str| {
            let id = node_named(&frame, name).expect(name);
            toasts.access_action(CARDS, AccessAction::Click(id), &mut notifier)
        };
        assert_eq!(click("Cancel"), ToastsResponse::Cancelled(task));
        assert_eq!(click("Building"), ToastsResponse::Ignored);
        assert_eq!(click("push failed"), ToastsResponse::Opened(toast));
        assert_eq!(click("Close"), ToastsResponse::Closed(toast));
        assert_eq!(notifier.cards().count(), 0, "dismissed");
    }
}
