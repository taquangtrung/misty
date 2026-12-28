//! A titled card: a bordered box with a heading band (a small capitalized
//! title, an optional icon, and controls at its right) over its body, as
//! the panels of a dashboard are.

use std::borrow::Cow;

use super::super::base::theme::ThemeToken;
use super::super::render::any_icon::AnyIcon;
use super::super::render::layout::Align;
use super::custom::canvas;
use super::element::{Element, column, row, text};
use super::props::{Corners, Extent, Space};

// ========================================================================
// Constants
// ========================================================================

/// The side of the heading's icon, in logical pixels.
const ICON_PX: f32 = 14.0;

/// The scale of the heading's title against the label font.
const TITLE_SCALE: f32 = 0.9;

/// The space between the heading's parts, in text units.
const HEADING_GAP: f32 = 0.75;

/// The blank space inside the heading band, in text units across and down.
const HEADING_PADDING: (f32, f32) = (1.0, 0.5);

/// The blank space around the body, in text units across and down.
const BODY_PADDING: (f32, f32) = (0.5, 0.25);

// ========================================================================
// Data Structures
// ========================================================================

/// A bordered box titled in a heading band over its body, as an element.
/// Made by [`card`].
pub struct Card<'a, A> {
    /// What shows under the heading.
    body: Option<Element<'a, A>>,
    /// The icon left of the title, if any.
    icon: Option<AnyIcon>,
    /// What the heading says, before it is capitalized.
    title: Cow<'a, str>,
    /// The controls at the heading's right, left to right.
    trailing: Vec<Element<'a, A>>,
}

// ========================================================================
// Card Implementations
// ========================================================================

impl<'a, A: 'static> Card<'a, A> {
    /// This card showing `body` under its heading, taking the room the
    /// card has below it.
    pub fn body(self, body: impl Into<Element<'a, A>>) -> Self {
        Self {
            body: Some(body.into()),
            ..self
        }
    }

    /// This card with `icon` left of its title, drawn in
    /// the accent.
    pub fn icon(self, icon: impl Into<AnyIcon>) -> Self {
        Self {
            icon: Some(icon.into()),
            ..self
        }
    }

    /// This card with `control` at its heading's right, after any given
    /// before: a market switch, a link, a count.
    pub fn trailing(mut self, control: impl Into<Element<'a, A>>) -> Self {
        self.trailing.push(control.into());
        self
    }
}

impl<'a, A: 'static> From<Card<'a, A>> for Element<'a, A> {
    fn from(card: Card<'a, A>) -> Self {
        let Card {
            body,
            icon,
            title,
            trailing,
        } = card;
        let mut heading: Vec<Element<'a, A>> = Vec::new();
        if let Some(icon) = icon {
            heading.push(
                Element::from(canvas(move |frame, area, theme| {
                    frame.draw_icon(&icon, area, theme, theme.color(ThemeToken::Accent));
                }))
                .width(Extent::Px(ICON_PX))
                .height(Extent::Px(ICON_PX)),
            );
        }
        heading.push(
            text(title.to_uppercase())
                .emphasized()
                .scale(TITLE_SCALE)
                .color(ThemeToken::SectionHeading)
                .into(),
        );
        heading.push(row(Vec::new()).grow(1.0));
        heading.extend(trailing);
        let heading = row(heading)
            .align(Align::Center)
            .gap(Space::Text(HEADING_GAP))
            .padding(HEADING_PADDING.0, HEADING_PADDING.1);
        let mut parts = vec![
            heading,
            column(Vec::new())
                .height(Extent::Hairline)
                .background(ThemeToken::Border)
                .corners(Corners::Square),
        ];
        if let Some(body) = body {
            parts.push(
                column([body.grow(1.0)])
                    .padding(BODY_PADDING.0, BODY_PADDING.1)
                    .grow(1.0),
            );
        }
        column(parts)
            .gap(Space::Text(0.0))
            .background(ThemeToken::Surface)
            .border(ThemeToken::Border)
            .corners(Corners::Box)
    }
}

// ========================================================================
// Functions
// ========================================================================

/// A card titled `title`, shown in capitals in its heading band; give it a
/// body, an icon, and controls at the heading's right.
pub fn card<'a, A>(title: impl Into<Cow<'a, str>>) -> Card<'a, A> {
    Card {
        body: None,
        icon: None,
        title: title.into(),
        trailing: Vec::new(),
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
    use super::super::controls::button;
    use super::*;

    /// A card with a button in its heading over a line of text.
    struct Demo {
        refreshed: bool,
        theme: Theme,
    }

    impl App for Demo {
        fn view(&self, _window: WindowId) -> Element<'_, Self> {
            card("Market movers")
                .trailing(button("Refresh").on_click(|demo: &mut Self| demo.refreshed = true))
                .body(text("Gainers"))
                .into()
        }

        fn theme(&self) -> &Theme {
            &self.theme
        }
    }

    #[test]
    fn test_the_heading_shows_its_title_in_capitals_over_the_body_with_working_controls() {
        let demo = Demo {
            refreshed: false,
            theme: Theme::dark(),
        };
        let mut window = TreeWindow::new(demo, "card", 400, 200);
        let drawn = window.drawn_text();
        let title = drawn
            .iter()
            .position(|line| line.contains("MARKET MOVERS"))
            .expect("the title is drawn in capitals");
        let body = drawn
            .iter()
            .position(|line| line.contains("Gainers"))
            .expect("the body is drawn");
        assert!(title < body, "the heading is over the body");
        window.click(Role::Button, "Refresh");
        assert!(window.app().refreshed);
    }
}
