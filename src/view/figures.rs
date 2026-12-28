//! [`figures`]: a row of labelled values, each a muted label before its
//! value, for the numbers a page leads with: a server's load and uptime, a
//! file's size and lines.

use std::borrow::Cow;

use super::super::base::styled::TextColor;
use super::super::base::theme::ThemeToken;
use super::super::render::any_icon::AnyIcon;
use super::super::render::layout::Align;
use super::custom::canvas;
use super::element::{Element, row, text};
use super::props::{Extent, Space};

// ========================================================================
// Constants
// ========================================================================

/// The space between two figures, in text units.
const GAP: f32 = 2.0;

/// The side of a figure's icon, in logical pixels.
const ICON_PX: f32 = 14.0;

/// The space between a figure and its icon, in text units.
const ICON_GAP: f32 = 0.5;

// ========================================================================
// Data Structures
// ========================================================================

/// A labelled value. Made by [`figure`].
pub struct Figure<'a> {
    /// The color of the value.
    color: TextColor,
    /// The icon before it.
    icon: Option<(AnyIcon, ThemeToken)>,
    /// What the value is.
    label: Cow<'a, str>,
    /// The value.
    value: Cow<'a, str>,
}

// ========================================================================
// Figure Implementations
// ========================================================================

impl<'a> Figure<'a> {
    /// This figure's value in `color`, saying how it reads, rather than
    /// the foreground's.
    pub fn color(self, color: impl Into<TextColor>) -> Self {
        Self {
            color: color.into(),
            ..self
        }
    }

    /// This figure after `icon`, drawn in `tone`.
    pub fn icon(self, icon: impl Into<AnyIcon>, tone: ThemeToken) -> Self {
        Self {
            icon: Some((icon.into(), tone)),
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
        icon: None,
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
            let words: Element<'a, A> = text(label)
                .muted()
                .then(figure.value)
                .color(figure.color)
                .into();
            let Some((icon, tone)) = figure.icon else {
                return words;
            };
            let icon = canvas(move |frame, area, theme| {
                frame.draw_icon(&icon, area, theme, theme.color(tone));
            });
            let icon = Element::from(icon)
                .width(Extent::Px(ICON_PX))
                .height(Extent::Px(ICON_PX));
            row([icon, words])
                .gap(Space::Text(ICON_GAP))
                .align(Align::Center)
                .grow(0.0)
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
    use crate::render::image::Svg;

    /// A filled square.
    const DOT: &[u8] =
        b"<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 8 8'><path d='M0 0h8v8H0z'/></svg>";

    /// A server whose uptime may not be known.
    struct Server {
        icon: Svg,
        theme: Theme,
        uptime: &'static str,
    }

    impl App for Server {
        fn view(&self, _window: WindowId) -> Element<'_, Self> {
            figures([
                figure("", "web-1").icon(&self.icon, ThemeToken::Accent),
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
            icon: Svg::parse(DOT).expect("an icon"),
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
