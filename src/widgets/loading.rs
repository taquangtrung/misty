//! [`LoadingIndicator`]: what a view shows while its data is on the way,
//! a spinning arc beside a muted message, centered in the room it is
//! given. Call its [`Widget::about_to_wait`] so each step of the turn is
//! drawn; while motion is reduced ([`Frame::reduced_motion`]) the arc
//! holds still. It takes no input.

use std::convert::Infallible;
use std::f32::consts::TAU;
use std::time::{Duration, Instant};

use accesskit::{Live, Node, Role};

use super::super::app::context::EventCx;
use super::super::app::control::{Control, MeasureCx};
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::widget::Widget;
use super::super::base::clock;
use super::super::base::geometry::{Point, Rect};
use super::super::base::motion::FRAME_INTERVAL;
use super::super::base::paint::{LineCap, Stroke};
use super::super::base::path::VectorPath;
use super::super::base::styled::{StyledText, TextColor};
use super::super::base::theme::{Theme, ThemeToken};
use super::super::input::event::Input;
use super::super::render::icon::logical;
use super::label::{draw_styled_label, label_space, styled_label_width};

// ========================================================================
// Constants
// ========================================================================

/// How long the arc takes to turn once.
const TURN: Duration = Duration::from_millis(900);

/// The share of the circle the arc covers.
const ARC_SHARE: f32 = 0.25;

/// Where the arc starts while motion is reduced, as a share of a turn
/// from the right: at the top.
const STILL_PHASE: f32 = 0.75;

/// The circle's diameter, as a share of a label's line.
const CIRCLE_SHARE: f32 = 0.8;

/// How thick the circle and the arc are, in logical pixels.
const STROKE_WIDTH: f32 = 2.0;

/// The gap between the circle and the message, in label spaces.
const GAP_SPACES: f32 = 1.0;

/// The color of the message.
const MESSAGE_COLOR: TextColor = TextColor::Token(ThemeToken::Muted);

// ========================================================================
// Data Structures
// ========================================================================

/// A loading indicator. The app owns it, sets its message, and draws it
/// each frame while its data is on the way.
#[derive(Clone, Debug)]
pub struct LoadingIndicator {
    /// What it says beside the arc; empty for the arc alone.
    message: String,
    /// When the turn drawn last wants its next frame; `None` while the
    /// arc is still.
    next_frame: Option<Instant>,
    /// Where it was drawn last, for screen readers.
    rect: Option<Rect>,
    /// When the arc started turning.
    started: Instant,
}

// ========================================================================
// LoadingIndicator Implementations
// ========================================================================

impl LoadingIndicator {
    /// An indicator saying `message`, its arc starting to turn now.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            next_frame: None,
            rect: None,
            started: clock::now(),
        }
    }

    /// Sets what it says beside the arc.
    pub fn set_message(&mut self, message: &str) {
        if self.message != message {
            self.message = message.to_owned();
        }
    }

    /// What it says beside the arc.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Describes it as last drawn to screen readers as `id`: a busy
    /// status named by its message, announced politely when it appears.
    /// Nothing before the first frame.
    pub fn access(&self, frame: &mut Frame, id: FocusId) {
        let Some(rect) = self.rect else {
            return;
        };
        let mut node = Node::new(Role::Status);
        node.set_label(self.message.as_str());
        node.set_busy();
        node.set_live(Live::Polite);
        frame.access(id, rect, node);
    }

    /// Draws it centered in `area` as of `now`: a faint circle with the
    /// accent arc turning on it, then the message, noting when the turn's
    /// next frame is due.
    pub(crate) fn draw_at(&mut self, frame: &mut Frame, area: Rect, theme: &Theme, now: Instant) {
        self.rect = Some(area);
        let scale_factor = frame.scale_factor();
        let line = frame.cell_metrics().height;
        let diameter = (line * CIRCLE_SHARE).round();
        let message = StyledText::plain(self.message.as_str(), MESSAGE_COLOR);
        let text_width = match self.message.is_empty() {
            true => 0.0,
            false => styled_label_width(frame, theme, &message),
        };
        let gap = match self.message.is_empty() {
            true => 0.0,
            false => (label_space(frame, theme) * GAP_SPACES).round(),
        };
        let width = (diameter + gap + text_width).min(area.width);
        let left = (area.x + (area.width - width) / 2.0).max(area.x).round();
        let top = (area.y + (area.height - line) / 2.0).max(area.y).round();
        let center = Point::new(left + diameter / 2.0, top + line / 2.0);
        let stroke_width = logical(STROKE_WIDTH, scale_factor);
        let radius = ((diameter - stroke_width) / 2.0).max(0.0);
        let stroke = Stroke::new(stroke_width).with_cap(LineCap::Round);
        frame.stroke_path(&VectorPath::circle(center, radius), &stroke, theme.control);
        let (phase, next) = match frame.reduced_motion() {
            true => (STILL_PHASE, None),
            false => (
                turned(now.saturating_duration_since(self.started)),
                Some(now + FRAME_INTERVAL),
            ),
        };
        let start = phase * TAU;
        // The pen starts where the arc does, or the builder's arc would
        // draw a line to it first.
        let arc = VectorPath::builder()
            .move_to(Point::new(
                center.x + radius * start.cos(),
                center.y + radius * start.sin(),
            ))
            .arc(center, radius, start, ARC_SHARE * TAU)
            .build();
        frame.stroke_path(&arc, &stroke, theme.accent);
        if !self.message.is_empty() {
            let origin = Point::new(left + diameter + gap, top);
            let clip = Rect::new(
                origin.x,
                top,
                (area.x + area.width - origin.x).max(0.0),
                line,
            );
            draw_styled_label(frame, theme, &message, origin, clip);
        }
        self.next_frame = next;
    }
}

impl Widget for LoadingIndicator {
    type Output = ();
    type Response = ();

    /// A loading indicator takes no input.
    fn handle(&mut self, _input: &Input, _cx: &mut EventCx<'_>) {}

    /// Draws it centered in `area`.
    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) {
        self.draw_at(frame, area, theme, clock::now());
    }

    /// Asks for the next frame of the turn, returning when it is due;
    /// `None` while the arc is still.
    fn about_to_wait(&mut self, cx: &mut EventCx<'_>) -> Option<Instant> {
        let next = self.next_frame?;
        cx.request_redraw_at(next);
        Some(next)
    }
}

impl Control for LoadingIndicator {
    type Props<'a> = &'a str;
    type Value = Infallible;

    /// Takes its message from `props`.
    fn sync(&mut self, message: &str) {
        self.set_message(message);
    }

    /// A row, whatever the width.
    fn measure(&self, _width: f32, cx: &MeasureCx) -> f32 {
        cx.cell.height
    }

    /// Never: it takes no input.
    fn changed(&self, _response: ()) -> Option<Infallible> {
        None
    }
}

// ========================================================================
// Functions
// ========================================================================

/// How far round the arc has turned `elapsed` after it started, as a share
/// of a turn: once every [`TURN`], from where it starts again.
fn turned(elapsed: Duration) -> f32 {
    (elapsed.as_secs_f32() / TURN.as_secs_f32()).fract()
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::access::find_node;
    use crate::app::offscreen;
    use crate::base::color::Rgba;
    use crate::testing::{TestWindow, ui_text};

    const AREA: Rect = Rect::new(0.0, 0.0, 300.0, 100.0);

    #[test]
    fn test_the_arc_turns_once_a_turn_and_starts_again() {
        assert_eq!(turned(Duration::ZERO), 0.0);
        assert!((turned(TURN / 2) - 0.5).abs() < 1e-6, "halfway round");
        assert!((turned(TURN + TURN / 4) - 0.25).abs() < 1e-4, "round again");
    }

    #[test]
    fn test_only_a_turning_arc_asks_for_another_frame() {
        let mut window = TestWindow::new(300, 100);
        let mut frame = window.frame();
        let theme = Theme::dark();
        let mut loading = LoadingIndicator::new("Reading");
        let now = Instant::now();
        let mut next = |loading: &mut LoadingIndicator, frame: &mut Frame| {
            loading.draw_at(frame, AREA, &theme, now);
            loading.about_to_wait(&mut window.cx())
        };
        assert_eq!(next(&mut loading, &mut frame), Some(now + FRAME_INTERVAL));
        frame.set_reduced_motion(true);
        assert_eq!(next(&mut loading, &mut frame), None);
    }

    #[test]
    fn test_screen_readers_hear_a_busy_status_named_by_its_message() {
        let window = TestWindow::new(300, 100);
        let mut frame = window.frame();
        let id = FocusId::new("loading");
        let mut loading = LoadingIndicator::new("Reading the board");
        loading.draw(&mut frame, AREA, &Theme::dark());
        loading.access(&mut frame, id);
        assert_eq!(
            ui_text(&frame, "t"),
            "Window \"t\" focused\n  Status \"Reading the board\"\n"
        );
        let update = frame.access.tree_update("t");
        let node = find_node(&update, id).expect("described");
        assert!(node.is_busy(), "busy");
        assert_eq!(node.live(), Some(Live::Polite), "announced");
    }

    #[test]
    fn test_the_arc_and_message_sit_in_the_middle_in_the_accent_and_muted_colors() {
        let theme = Theme::dark();
        let mut loading = LoadingIndicator::new("Reading the board");
        let Some(snapshot) = offscreen::render(300, 100, |frame| {
            frame.set_reduced_motion(true);
            frame.clear(Rgba::from(theme.background));
            loading.draw(frame, AREA, &theme);
        }) else {
            return;
        };
        let left = Rect::new(0.0, 0.0, 40.0, AREA.height);
        let right = Rect::new(AREA.width - 40.0, 0.0, 40.0, AREA.height);
        assert!(!snapshot.contains_color(left, theme.accent), "centered");
        assert!(!snapshot.contains_color(right, theme.muted), "centered");
        let middle = Rect::new(0.0, 30.0, AREA.width, 40.0);
        assert!(snapshot.contains_color(middle, theme.accent), "the arc");
        assert!(snapshot.contains_color(middle, theme.muted), "the message");
    }
}
