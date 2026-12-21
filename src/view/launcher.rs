//! A box drawn as a search field that opens a search when pressed, such as
//! a quick pick, rather than taking typed text itself: a sidebar's or a
//! title bar's way into finding something.

use super::super::base::look::Role;
use super::super::base::theme::ThemeToken;
use super::super::render::layout::Align;
use super::super::widgets::text_field::search_icon;
use super::custom::canvas;
use super::element::{Element, row, text};
use super::props::{Corners, Extent, Space};

// ========================================================================
// Constants
// ========================================================================

/// The side of the magnifying glass, in logical pixels.
const ICON_PX: f32 = 14.0;

/// The space between the glass and the words, in text units.
const ICON_GAP: f32 = 0.6;

/// The blank space inside the box, in text units across and down.
const PADDING: (f32, f32) = (0.75, 0.35);

// ========================================================================
// Functions
// ========================================================================

/// A box as wide as its container, drawn as a search field holding
/// `placeholder` muted after a magnifying glass, that runs `open` when
/// pressed by the pointer, Enter, Space, or a screen reader, which call it
/// by `placeholder`.
pub fn search_launcher<'a, A: 'static>(
    placeholder: &'a str,
    open: impl Fn(&mut A) + 'static,
) -> Element<'a, A> {
    let glass = Element::from(canvas(|frame, area, theme| {
        if let Some(icon) = search_icon() {
            frame.draw_icon(icon, area, theme.color(ThemeToken::Muted));
        }
    }))
    .width(Extent::Px(ICON_PX))
    .height(Extent::Px(ICON_PX));
    row([glass, text(placeholder).muted().into()])
        .align(Align::Center)
        .gap(Space::Text(ICON_GAP))
        .padding(PADDING.0, PADDING.1)
        .width(Extent::Fraction(1.0))
        .border(ThemeToken::Border)
        .corners(Corners::Control)
        .role(Role::Control)
        .access_name(placeholder)
        .on_press(move |state: &mut A, _| open(state))
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use accesskit::Role as AccessRole;

    use super::super::super::base::theme::Theme;
    use super::super::super::platform::window_id::WindowId;
    use super::super::super::testing::TreeWindow;
    use super::super::app::App;
    use super::super::element::column;
    use super::*;

    /// A launcher counting how often it opened.
    struct Demo {
        opened: usize,
        theme: Theme,
    }

    impl App for Demo {
        fn view(&self, _window: WindowId) -> Element<'_, Self> {
            column([search_launcher("Search…", |demo: &mut Self| {
                demo.opened += 1
            })])
        }

        fn theme(&self) -> &Theme {
            &self.theme
        }
    }

    #[test]
    fn test_the_launcher_opens_from_the_pointer_and_the_keyboard() {
        let demo = Demo {
            opened: 0,
            theme: Theme::dark(),
        };
        let mut window = TreeWindow::new(demo, "launcher", 300, 100);
        window.click(AccessRole::Button, "Search…");
        assert_eq!(window.app().opened, 1);
        window.press("<tab> <cr>");
        assert_eq!(
            window.app().opened,
            2,
            "Enter pressed it with the keyboard on it"
        );
    }
}
