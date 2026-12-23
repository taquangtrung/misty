//! [`AgeLabel`]: how long ago something happened (`Updated 2m ago`), kept
//! true as time passes: call its [`Widget::about_to_wait`] and it asks to
//! be drawn again each time its words change. It takes no input.

use std::convert::Infallible;
use std::time::{Duration, Instant, SystemTime};

use accesskit::{Node, Role};

use super::super::app::context::EventCx;
use super::super::app::control::{Control, MeasureCx};
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::widget::Widget;
use super::super::base::clock;
use super::super::base::geometry::{Point, Rect};
use super::super::base::strings::{Strings, fill};
use super::super::base::styled::{StyledText, TextColor};
use super::super::base::theme::{Theme, ThemeToken};
use super::super::input::event::Input;
use super::label::{draw_styled_label, styled_label_width};

// ========================================================================
// Constants
// ========================================================================

/// The seconds in a minute, an hour, and a day.
const MINUTE: u64 = 60;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;

// ========================================================================
// Data Structures
// ========================================================================

/// A muted label saying how long ago a moment was. The app owns it, sets
/// its moment, and draws it.
#[derive(Clone, Debug)]
pub struct AgeLabel {
    /// Where it was drawn last, for screen readers.
    rect: Option<Rect>,
    /// The moment.
    since: SystemTime,
    /// What it says before the age, such as `Updated`; empty for nothing.
    subject: String,
    /// What it said when drawn last, for screen readers.
    text: String,
}

/// What an [`AgeLabel`] shows, as its element hands it over.
#[derive(Clone, Copy, Debug)]
pub struct AgeLabelProps<'a> {
    /// The moment.
    pub since: SystemTime,
    /// What it says before the age.
    pub subject: &'a str,
}

// ========================================================================
// AgeLabel Implementations
// ========================================================================

impl AgeLabel {
    /// A label saying `subject` (`Updated`, or nothing when empty) and how
    /// long ago `since` was.
    pub fn new(subject: impl Into<String>, since: SystemTime) -> Self {
        Self {
            rect: None,
            since,
            subject: subject.into(),
            text: String::new(),
        }
    }

    /// Describes it as last drawn to screen readers as `id`; nothing
    /// before the first frame.
    pub fn access(&self, frame: &mut Frame, id: FocusId) {
        let Some(rect) = self.rect else {
            return;
        };
        let mut node = Node::new(Role::Label);
        node.set_value(self.text.as_str());
        frame.access(id, rect, node);
    }
}

impl Widget for AgeLabel {
    type Output = ();
    type Response = ();

    /// An age label takes no input.
    fn handle(&mut self, _input: &Input, _cx: &mut EventCx<'_>) {}

    /// Draws it at the left of `area`, centered down it.
    fn draw(&mut self, frame: &mut Frame, area: Rect, theme: &Theme) {
        self.text = age_text(&self.subject, self.since, &theme.strings);
        self.rect = Some(area);
        let line = frame.cell_metrics().height;
        let top = (area.y + (area.height - line) / 2.0).max(area.y).round();
        let clip = Rect::new(area.x, top, area.width, line);
        draw_styled_label(
            frame,
            theme,
            &styled(&self.text),
            Point::new(area.x, top),
            clip,
        );
    }

    /// Asks to be drawn again when its age next passes a whole minute.
    fn about_to_wait(&mut self, cx: &mut EventCx<'_>) -> Option<Instant> {
        let next = clock::now() + until_next_minute(elapsed(self.since));
        cx.request_redraw_at(next);
        Some(next)
    }
}

impl Control for AgeLabel {
    type Props<'a> = AgeLabelProps<'a>;
    type Value = Infallible;

    /// Takes its moment and what it says before the age from `props`.
    fn sync(&mut self, props: AgeLabelProps<'_>) {
        self.since = props.since;
        if self.subject != props.subject {
            props.subject.clone_into(&mut self.subject);
        }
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

/// How wide a label of `subject` and the age of `since` is now, in pixels.
pub(crate) fn age_width(frame: &Frame, theme: &Theme, subject: &str, since: SystemTime) -> f32 {
    let text = age_text(subject, since, &theme.strings);
    styled_label_width(frame, theme, &styled(&text)).ceil()
}

/// `text` in the label's color, cut with an ellipsis where it runs out of
/// room.
fn styled(text: &str) -> StyledText {
    StyledText::plain(text, TextColor::Token(ThemeToken::Muted)).with_ellipsis()
}

/// How long ago `since` was; nothing when it is still ahead, as a clock
/// set back makes it.
fn elapsed(since: SystemTime) -> Duration {
    clock::system_now()
        .duration_since(since)
        .unwrap_or_default()
}

/// How long until an age of `elapsed` passes a whole minute, the only
/// times its words change.
fn until_next_minute(elapsed: Duration) -> Duration {
    let minute = Duration::from_secs(MINUTE);
    let into = Duration::new(elapsed.as_secs() % MINUTE, elapsed.subsec_nanos());
    minute - into
}

/// `subject` and the age of `since`, as `strings` write them.
fn age_text(subject: &str, since: SystemTime, strings: &Strings) -> String {
    let age = age_words(elapsed(since), strings);
    match subject.is_empty() {
        true => age,
        false => format!("{subject} {age}"),
    }
}

/// An age of `elapsed` in its largest whole unit, as `strings` write it.
fn age_words(elapsed: Duration, strings: &Strings) -> String {
    let seconds = elapsed.as_secs();
    let (template, unit) = match seconds {
        0..MINUTE => return strings.age_now.to_string(),
        MINUTE..HOUR => (&strings.age_minutes, MINUTE),
        HOUR..DAY => (&strings.age_hours, HOUR),
        DAY.. => (&strings.age_days, DAY),
    };
    fill(template, &[&(seconds / unit).to_string()])
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_an_age_is_told_in_its_largest_whole_unit() {
        let strings = Strings::english();
        let words = |seconds| age_words(Duration::from_secs(seconds), &strings);
        assert_eq!(words(MINUTE - 1), "just now");
        assert_eq!(words(MINUTE), "1m ago");
        assert_eq!(words(HOUR - 1), "59m ago");
        assert_eq!(words(HOUR), "1h ago");
        assert_eq!(words(DAY - 1), "23h ago");
        assert_eq!(words(3 * DAY + HOUR), "3d ago");
    }

    #[test]
    fn test_it_waits_for_the_next_whole_minute_never_for_no_time() {
        assert_eq!(
            until_next_minute(Duration::from_millis(90_500)),
            Duration::from_millis(29_500)
        );
        assert_eq!(
            until_next_minute(Duration::from_secs(MINUTE)),
            Duration::from_secs(MINUTE),
            "a wait of no time would redraw without end"
        );
    }
}
