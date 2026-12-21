//! A segmented control: a row of options on one rounded track filled with
//! the control color, the chosen one a pill tinted as a selected row with
//! its label in the accent, for switching between a few views or scopes in
//! place, as a market switch or a page's view switch is.

use std::rc::Rc;

use super::super::base::theme::{ControlSize, ThemeToken};
use super::super::widgets::button::ButtonVariant;
use super::controls::{Callback, button};
use super::element::{Element, row};
use super::props::{Corners, Extent, Space};

// ========================================================================
// Constants
// ========================================================================

/// The space at the box's sides and between its options, in text units;
/// above and below them it has a compact bar's inset, so it stands as
/// tall as a bar of compact controls.
const INSET: f32 = 0.2;

// ========================================================================
// Data Structures
// ========================================================================

/// Options of which the user picks one, joined in a box, as an element.
/// Made by [`segmented`].
pub struct Segmented<'a, A, T> {
    /// The value of the chosen option.
    chosen: T,
    /// What choosing an option runs, with its value.
    on_change: Option<Callback<A, T>>,
    /// The options, left to right: what each hands back, and what it says.
    options: Vec<(T, &'a str)>,
}

// ========================================================================
// Segmented Implementations
// ========================================================================

impl<A, T> Segmented<'_, A, T> {
    /// What runs on the app's state with an option's value when the user
    /// chooses it, by a click, or Enter or Space on it.
    pub fn on_change(self, apply: impl Fn(&mut A, T) + 'static) -> Self {
        Self {
            on_change: Some(Rc::new(apply)),
            ..self
        }
    }
}

impl<'a, A: 'static, T: Clone + PartialEq + 'static> From<Segmented<'a, A, T>> for Element<'a, A> {
    fn from(segmented: Segmented<'a, A, T>) -> Self {
        let Segmented {
            chosen,
            on_change,
            options,
        } = segmented;
        let options = options.into_iter().map(|(value, label)| {
            let is_chosen = value == chosen;
            let pressed = button(label)
                .compact()
                .variant(ButtonVariant::Segment)
                .toggle(is_chosen);
            match &on_change {
                Some(apply) => {
                    let apply = Rc::clone(apply);
                    pressed
                        .on_click(move |state: &mut A| apply(state, value.clone()))
                        .into()
                }
                None => pressed.into(),
            }
        });
        row(options)
            .width(Extent::Auto)
            .gap(Space::Text(INSET))
            .padding(INSET, 0.0)
            .bar_inset(ControlSize::Compact)
            .background(ThemeToken::Control)
            .corners(Corners::Control)
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Options left to right in one box, each a value and what it says; the
/// option whose value is `chosen` is pressed in (a value no option has
/// leaves none pressed).
pub fn segmented<'a, A, T: Clone>(
    options: impl IntoIterator<Item = (T, &'a str)>,
    chosen: &T,
) -> Segmented<'a, A, T> {
    Segmented {
        chosen: chosen.clone(),
        on_change: None,
        options: options.into_iter().collect(),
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

    /// Which of three markets shows.
    struct Demo {
        shown: &'static str,
        theme: Theme,
    }

    impl App for Demo {
        fn view(&self, _window: WindowId) -> Element<'_, Self> {
            segmented(["VN", "US", "EU"].map(|name| (name, name)), &self.shown)
                .on_change(|demo: &mut Self, shown| demo.shown = shown)
                .into()
        }

        fn theme(&self) -> &Theme {
            &self.theme
        }
    }

    #[test]
    fn test_choosing_an_option_hands_back_its_value_by_pointer_and_keyboard() {
        let demo = Demo {
            shown: "VN",
            theme: Theme::dark(),
        };
        let mut window = TreeWindow::new(demo, "segmented", 300, 100);
        window.click(Role::Button, "US");
        assert_eq!(window.app().shown, "US");
        window.press("<tab> <space>");
        assert_eq!(window.app().shown, "EU", "the keyboard moved on and chose");
    }
}
