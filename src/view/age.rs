//! [`age`]: how long ago something happened, kept true as time passes, as
//! an element over the [`AgeLabel`] widget: when a page's data was read, or
//! a file was saved.

use std::borrow::Cow;
use std::convert::Infallible;
use std::time::SystemTime;

use super::super::app::access::AccessAction;
use super::super::app::focus::FocusId;
use super::super::app::frame::Frame;
use super::super::app::widget::Widget;
use super::super::base::geometry::Rect;
use super::super::base::theme::Theme;
use super::super::widgets::age_label::{AgeLabel, AgeLabelProps, age_width};
use super::element::{Element, Kind};
use super::node::{Call, Drawn, Spec};

// ========================================================================
// Data Structures
// ========================================================================

/// A muted label saying how long ago a moment was, as an element. Made by
/// [`age`].
pub struct Age<'a> {
    /// The moment.
    since: SystemTime,
    /// What it says before the age.
    subject: Cow<'a, str>,
}

// ========================================================================
// Age Implementations
// ========================================================================

impl<A: 'static> Spec<A> for Age<'_> {
    type Widget = AgeLabel;

    const KIND: &'static str = "age";

    fn create(&self) -> AgeLabel {
        AgeLabel::new(self.subject.as_ref(), self.since)
    }

    fn props<'b>(&'b self, _name: Option<&'b str>) -> AgeLabelProps<'b> {
        AgeLabelProps {
            since: self.since,
            subject: &self.subject,
        }
    }

    fn call(&self, value: Infallible) -> Option<Call<A>> {
        match value {}
    }

    fn draw(&self, widget: &mut AgeLabel, frame: &mut Frame, rect: Rect, theme: &Theme) -> Drawn {
        widget.draw(frame, rect, theme);
        rect.into()
    }

    fn describe(&self, widget: &AgeLabel, frame: &mut Frame, id: FocusId) {
        widget.access(frame, id);
    }

    fn act(&self, _widget: &mut AgeLabel, _id: FocusId, _action: AccessAction) -> Option<()> {
        None
    }

    fn is_focusable(&self) -> bool {
        false
    }

    fn natural_width(&self, frame: &Frame, theme: &Theme) -> Option<f32> {
        Some(age_width(frame, theme, &self.subject, self.since))
    }
}

impl<'a, A: 'static> From<Age<'a>> for Element<'a, A> {
    fn from(age: Age<'a>) -> Self {
        Element::new(Kind::Control(Box::new(age)))
    }
}

// ========================================================================
// Functions
// ========================================================================

/// `subject` (`"Updated"`, or nothing when empty) and how long ago `since`
/// was, as `Updated 2m ago`, in the theme's muted color, its words changing
/// as time passes with nothing for the app to do. The words of the age are
/// the theme's ([`Strings`](crate::Strings)); the exact time goes in an
/// [`Element::tooltip`](crate::Element::tooltip).
pub fn age<'a>(subject: impl Into<Cow<'a, str>>, since: SystemTime) -> Age<'a> {
    Age {
        since,
        subject: subject.into(),
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::super::super::platform::window_id::WindowId;
    use super::super::super::testing::TreeWindow;
    use super::super::app::App;
    use super::super::element::row;
    use super::*;

    /// A page read at one moment.
    struct Read {
        at: SystemTime,
        theme: Theme,
    }

    impl App for Read {
        fn view(&self, _window: WindowId) -> Element<'_, Self> {
            row([age("Updated", self.at).into()])
        }

        fn theme(&self) -> &Theme {
            &self.theme
        }
    }

    #[test]
    fn test_its_words_follow_the_time_and_a_newer_moment() {
        let read = Read {
            at: SystemTime::now(),
            theme: Theme::dark(),
        };
        let mut window = TreeWindow::new(read, "age", 400, 100);
        let says = |window: &TreeWindow<Read>, words: &str| {
            window.drawn_text().iter().any(|drawn| drawn == words)
        };
        assert!(says(&window, "Updated just now"));
        let next = window.advance(Duration::from_secs(30));
        let wait = next.expect("a next minute") - window.now();
        assert!(wait <= Duration::from_secs(30), "it wakes on the minute");
        window.advance(Duration::from_secs(95));
        assert!(says(&window, "Updated 2m ago"), "with no rebuild asked");
        window.update(|read| read.at += Duration::from_secs(120));
        assert!(says(&window, "Updated just now"), "read again");
    }
}
