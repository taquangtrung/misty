//! A pager: what is shown (a day, a month, a page of results) between a
//! button back to the one before and a button on to the one after, joined
//! in one rounded box as a segmented control is.

use std::borrow::Cow;

use super::super::base::theme::{ControlSize, ThemeToken};
use super::super::widgets::button::ButtonVariant;
use super::controls::button;
use super::element::{Element, row, text};
use super::props::{Corners, Extent, Space};

// ========================================================================
// Constants
// ========================================================================

/// The space at the box's sides and between its parts, in text units, as
/// a segmented control has.
const INSET: f32 = 0.2;

/// The room at either side of what is shown, in text units, so it stands
/// clear of the buttons.
const SHOWN_INSET: f32 = 0.4;

// ========================================================================
// Data Structures
// ========================================================================

/// What a button runs, boxed for a pager to keep.
type Step<A> = Box<dyn Fn(&mut A)>;

/// What is shown between a step back and a step on, as an element. Made
/// by [`pager`].
pub struct Pager<'a, A> {
    /// What the button on says.
    next: Cow<'a, str>,
    /// What the button on runs; none disables it, at the last one.
    on_next: Option<Step<A>>,
    /// What the button back runs; none disables it, at the first one.
    on_previous: Option<Step<A>>,
    /// What the button back says.
    previous: Cow<'a, str>,
    /// What is shown now.
    shown: Cow<'a, str>,
}

// ========================================================================
// Pager Implementations
// ========================================================================

impl<A> Pager<'_, A> {
    /// What runs on the app's state when the user steps on, by a click,
    /// or Enter or Space on the button; without it the button is disabled.
    pub fn on_next(self, step: impl Fn(&mut A) + 'static) -> Self {
        Self {
            on_next: Some(Box::new(step)),
            ..self
        }
    }

    /// What runs on the app's state when the user steps back; without it
    /// the button is disabled.
    pub fn on_previous(self, step: impl Fn(&mut A) + 'static) -> Self {
        Self {
            on_previous: Some(Box::new(step)),
            ..self
        }
    }
}

impl<'a, A: 'static> From<Pager<'a, A>> for Element<'a, A> {
    fn from(pager: Pager<'a, A>) -> Self {
        let Pager {
            next,
            on_next,
            on_previous,
            previous,
            shown,
        } = pager;
        let step = |label: Cow<'a, str>, run: Option<Step<A>>| -> Element<'a, A> {
            let pressed = button(label)
                .compact()
                .variant(ButtonVariant::Ghost)
                .enabled(run.is_some());
            match run {
                Some(run) => pressed.on_click(run).into(),
                None => pressed.into(),
            }
        };
        row([
            step(previous, on_previous),
            Element::from(text(shown)).padding(SHOWN_INSET, 0.0),
            step(next, on_next),
        ])
        .width(Extent::Auto)
        .gap(Space::Text(INSET))
        .padding(INSET, 0.0)
        .bar_inset(ControlSize::Compact)
        .border(ThemeToken::Border)
        .corners(Corners::Control)
    }
}

// ========================================================================
// Functions
// ========================================================================

/// `shown` between a button saying `previous` and one saying `next`, both
/// disabled until given what they run; the labels are the app's, as
/// `"‹ Earlier"` and `"Later ›"`.
pub fn pager<'a, A>(
    previous: impl Into<Cow<'a, str>>,
    shown: impl Into<Cow<'a, str>>,
    next: impl Into<Cow<'a, str>>,
) -> Pager<'a, A> {
    Pager {
        next: next.into(),
        on_next: None,
        on_previous: None,
        previous: previous.into(),
        shown: shown.into(),
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use accesskit::Role;

    use super::super::super::base::theme::Theme;
    use super::super::super::platform::window_id::WindowId;
    use super::super::super::testing::TreeWindow;
    use super::super::app::App;
    use super::*;

    /// The days 0 to 2, one shown.
    struct Days {
        shown: u8,
        theme: Theme,
    }

    impl App for Days {
        fn view(&self, _window: WindowId) -> Element<'_, Self> {
            let mut shown = pager("‹ Earlier", format!("Day {}", self.shown), "Later ›");
            if self.shown > 0 {
                shown = shown.on_previous(|days: &mut Self| days.shown -= 1);
            }
            if self.shown < 2 {
                shown = shown.on_next(|days: &mut Self| days.shown += 1);
            }
            shown.into()
        }

        fn theme(&self) -> &Theme {
            &self.theme
        }
    }

    #[test]
    fn test_stepping_moves_both_ways_and_stops_at_the_ends() {
        let days = Days {
            shown: 1,
            theme: Theme::dark(),
        };
        let mut window = TreeWindow::new(days, "pager", 400, 100);
        window.click(Role::Button, "Later ›");
        assert_eq!(window.app().shown, 2);
        window.click(Role::Button, "Later ›");
        assert_eq!(window.app().shown, 2, "no step past the last day");
        assert!(window.drawn_text().iter().any(|drawn| drawn == "Day 2"));
        window.click(Role::Button, "‹ Earlier");
        window.click(Role::Button, "‹ Earlier");
        assert_eq!(window.app().shown, 0);
        window.click(Role::Button, "‹ Earlier");
        assert_eq!(window.app().shown, 0, "no step before the first day");
    }
}
