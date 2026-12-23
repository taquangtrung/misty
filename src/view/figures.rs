//! [`figures`]: a row of labelled values, each a muted label before its
//! value, for the numbers a page leads with: a server's load and uptime, a
//! file's size and lines.

use std::borrow::Cow;

use super::super::base::styled::TextColor;
use super::super::base::theme::ThemeToken;
use super::element::{Element, row, text};
use super::props::Space;

// ========================================================================
// Constants
// ========================================================================

/// The space between two figures, in text units.
const GAP: f32 = 2.0;

// ========================================================================
// Data Structures
// ========================================================================

/// A labelled value. Made by [`figure`].
pub struct Figure<'a> {
    /// The color of the value.
    color: TextColor,
    /// What the value is.
    label: Cow<'a, str>,
    /// The value.
    value: Cow<'a, str>,
}

// ========================================================================
// Figure Implementations
// ========================================================================

impl Figure<'_> {
    /// This figure's value in `color`, saying how it reads, rather than
    /// the foreground's.
    pub fn color(self, color: impl Into<TextColor>) -> Self {
        Self {
            color: color.into(),
            ..self
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// `value` named by `label`, for [`figures`]; an empty `label` leaves the
/// value to speak for itself.
pub fn figure<'a>(label: impl Into<Cow<'a, str>>, value: impl Into<Cow<'a, str>>) -> Figure<'a> {
    Figure {
        color: ThemeToken::Foreground.into(),
        label: label.into(),
        value: value.into(),
    }
}

/// `figures` side by side on one line, in order. One whose value is empty
/// is left out, so an app hands over every figure it may know and shows
/// those it does.
pub fn figures<'a, A: 'static>(figures: impl IntoIterator<Item = Figure<'a>>) -> Element<'a, A> {
    let shown = figures
        .into_iter()
        .filter(|figure| !figure.value.is_empty())
        .map(|figure| {
            let label = match figure.label.is_empty() {
                true => Cow::Borrowed(""),
                false => Cow::Owned(format!("{} ", figure.label)),
            };
            text(label)
                .muted()
                .then(figure.value)
                .color(figure.color)
                .into()
        });
    row(shown).gap(Space::Text(GAP))
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::super::super::base::theme::Theme;
    use super::super::super::platform::window_id::WindowId;
    use super::super::super::testing::TreeWindow;
    use super::super::app::App;
    use super::*;

    /// A server whose uptime may not be known.
    struct Server {
        theme: Theme,
        uptime: &'static str,
    }

    impl App for Server {
        fn view(&self, _window: WindowId) -> Element<'_, Self> {
            figures([
                figure("", "web-1"),
                figure("Load", "0.42"),
                figure("Uptime", self.uptime),
            ])
        }

        fn theme(&self) -> &Theme {
            &self.theme
        }
    }

    #[test]
    fn test_a_figure_shows_with_its_label_only_while_it_has_a_value() {
        let server = Server {
            theme: Theme::dark(),
            uptime: "",
        };
        let mut window = TreeWindow::new(server, "figures", 600, 100);
        let drawn = |window: &TreeWindow<Server>| window.drawn_text().join("|");
        assert_eq!(drawn(&window), "web-1|Load 0.42");
        window.update(|server| server.uptime = "3d");
        assert_eq!(drawn(&window), "web-1|Load 0.42|Uptime 3d");
    }
}
