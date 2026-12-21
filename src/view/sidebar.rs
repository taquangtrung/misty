//! A page's sidebar: a column of entries choosing what the page shows, the
//! one shown lit and marked with the accent, each entry an icon and a name,
//! under an optional header such as a search button.

use std::borrow::Cow;
use std::rc::Rc;

use super::super::base::look::Role;
use super::super::base::theme::ThemeToken;
use super::super::render::image::Svg;
use super::super::render::layout::Align;
use super::controls::Callback;
use super::custom::canvas;
use super::element::{Element, column, row, text};
use super::props::{Corners, Extent, Space};

// ========================================================================
// Constants
// ========================================================================

/// How wide the bar marking the shown entry is, in logical pixels.
const MARK_PX: f32 = 2.0;

/// The blank space inside an entry, in text units across and down.
const ENTRY_PADDING: (f32, f32) = (1.0, 0.45);

/// The space between two entries, in text units.
const ENTRY_GAP: f32 = 0.2;

/// The side of an entry's icon, in logical pixels.
const ICON_PX: f32 = 16.0;

/// The space between an entry's icon and its name, in text units.
const ICON_GAP: f32 = 1.0;

/// The space under the header, in text units.
const HEADER_GAP: f32 = 0.5;

// ========================================================================
// Data Structures
// ========================================================================

/// A column of entries choosing what a page shows, as an element. Made by
/// [`sidebar`].
pub struct Sidebar<'a, A> {
    /// The entries, top to bottom.
    entries: Vec<SidebarEntry<'a>>,
    /// What shows over the entries, if anything.
    header: Option<Element<'a, A>>,
    /// What choosing an entry runs, with its index.
    on_choose: Callback<A, usize>,
    /// The index of the entry shown.
    shown: usize,
}

/// An entry of a [`Sidebar`]: its name, and the icon left of it.
pub struct SidebarEntry<'a> {
    /// The one-color icon left of the name, if any.
    icon: Option<&'a Svg>,
    /// What it says.
    name: Cow<'a, str>,
}

// ========================================================================
// Sidebar Implementations
// ========================================================================

impl<'a, A: 'static> Sidebar<'a, A> {
    /// This sidebar with `header` over its entries, as wide as they are: a
    /// button opening a search, the app's name.
    pub fn header(self, header: impl Into<Element<'a, A>>) -> Self {
        Self {
            header: Some(header.into()),
            ..self
        }
    }
}

impl<'a, A: 'static> From<Sidebar<'a, A>> for Element<'a, A> {
    fn from(sidebar: Sidebar<'a, A>) -> Self {
        let Sidebar {
            entries,
            header,
            on_choose,
            shown,
        } = sidebar;
        let entries = entries
            .into_iter()
            .enumerate()
            .map(|(index, entry)| entry.view(index == shown, index, Rc::clone(&on_choose)));
        let mut parts: Vec<Element<'a, A>> = Vec::new();
        if let Some(header) = header {
            parts.push(row([header.grow(1.0)]).width(Extent::Fraction(1.0)));
            parts.push(column(Vec::new()).height(Extent::Text(HEADER_GAP)));
        }
        parts.extend(entries);
        column(parts).gap(Space::Text(ENTRY_GAP)).padding(1.0, 0.5)
    }
}

// ========================================================================
// SidebarEntry Implementations
// ========================================================================

impl<'a> SidebarEntry<'a> {
    /// An entry saying `name`, with no icon.
    pub fn new(name: impl Into<Cow<'a, str>>) -> Self {
        Self {
            icon: None,
            name: name.into(),
        }
    }

    /// This entry with `icon`, a one-color SVG, left of its name: drawn in
    /// the accent while the entry is shown, muted otherwise.
    pub fn icon(self, icon: &'a Svg) -> Self {
        Self {
            icon: Some(icon),
            ..self
        }
    }

    /// The entry as the `index`th of a sidebar, lit when `is_shown`,
    /// running `on_choose` when pressed.
    fn view<A: 'static>(
        self,
        is_shown: bool,
        index: usize,
        on_choose: Callback<A, usize>,
    ) -> Element<'a, A> {
        let (mark, tint) = match is_shown {
            true => (ThemeToken::Accent, ThemeToken::Accent),
            false => (ThemeToken::Surface, ThemeToken::Muted),
        };
        let label = match is_shown {
            true => text(self.name),
            false => text(self.name).muted(),
        };
        let mut parts = vec![
            rule(mark)
                .width(Extent::Px(MARK_PX))
                .height(Extent::Fraction(1.0)),
        ];
        if let Some(icon) = self.icon {
            parts.push(
                Element::from(canvas(move |frame, area, theme| {
                    frame.draw_icon(icon, area, theme.color(tint));
                }))
                .width(Extent::Px(ICON_PX))
                .height(Extent::Px(ICON_PX)),
            );
        }
        parts.push(label.into());
        let entry = row(parts)
            .align(Align::Center)
            .gap(Space::Text(ICON_GAP))
            .padding(ENTRY_PADDING.0, ENTRY_PADDING.1)
            .corners(Corners::Control)
            .role(Role::Item)
            .on_press(move |state: &mut A, _| on_choose(state, index));
        // The entry shown rests on the cursor line, the pointer's light over
        // it as over the others.
        match is_shown {
            true => entry.background(ThemeToken::CursorLine),
            false => entry,
        }
    }
}

impl<'a> From<&'a str> for SidebarEntry<'a> {
    fn from(name: &'a str) -> Self {
        Self::new(name)
    }
}

impl From<String> for SidebarEntry<'_> {
    fn from(name: String) -> Self {
        Self::new(name)
    }
}

impl<'a> From<Cow<'a, str>> for SidebarEntry<'a> {
    fn from(name: Cow<'a, str>) -> Self {
        Self::new(name)
    }
}

// ========================================================================
// Functions
// ========================================================================

/// A column of `entries` for a page's sidebar, names or
/// [`SidebarEntry`]s with icons, the `shown`th lit and marked with the
/// accent; pressing one runs `on_choose` with its index.
pub fn sidebar<'a, A: 'static, E: Into<SidebarEntry<'a>>>(
    entries: impl IntoIterator<Item = E>,
    shown: usize,
    on_choose: impl Fn(&mut A, usize) + 'static,
) -> Sidebar<'a, A> {
    Sidebar {
        entries: entries.into_iter().map(Into::into).collect(),
        header: None,
        on_choose: Rc::new(on_choose),
        shown,
    }
}

/// A bar as tall as its row in the theme's `token` color.
fn rule<'a, A: 'static>(token: ThemeToken) -> Element<'a, A> {
    column(Vec::new())
        .background(token)
        .corners(Corners::Square)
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

    /// A square icon.
    const SQUARE: &[u8] =
        br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><rect width="8" height="8"/></svg>"#;

    /// A sidebar of two entries with icons under a search button.
    struct Demo {
        icon: Svg,
        searched: bool,
        shown: usize,
        theme: Theme,
    }

    impl App for Demo {
        fn view(&self, _window: WindowId) -> Element<'_, Self> {
            let entries = ["Home", "Settings"].map(|name| SidebarEntry::new(name).icon(&self.icon));
            sidebar(entries, self.shown, |demo: &mut Self, at| demo.shown = at)
                .header(button("Search").on_click(|demo: &mut Self| demo.searched = true))
                .into()
        }

        fn theme(&self) -> &Theme {
            &self.theme
        }
    }

    fn window() -> TreeWindow<Demo> {
        let demo = Demo {
            icon: Svg::parse(SQUARE).expect("a valid svg"),
            searched: false,
            shown: 0,
            theme: Theme::dark(),
        };
        TreeWindow::new(demo, "sidebar", 400, 300)
    }

    #[test]
    fn test_the_header_sits_over_the_entries_and_keeps_its_own_press() {
        let mut window = window();
        let header = window.center(Role::Button, "Search");
        let first = window.center(Role::Button, "Home");
        assert!(header.y < first.y, "the header is above the entries");
        window.click(Role::Button, "Search");
        assert!(window.app().searched);
        assert_eq!(window.app().shown, 0, "the header chose no entry");
    }

    #[test]
    fn test_an_entry_with_an_icon_is_chosen_by_its_name() {
        let mut window = window();
        window.click(Role::Button, "Settings");
        assert_eq!(window.app().shown, 1);
    }
}
