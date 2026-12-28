//! What every widget makes of an icon it is given ([`AnyIcon`]): one of
//! misty's, a document of the app's, and a name in the app's set, in a
//! light theme and a dark one, and in a window laid out from right to left.

use misty::picker::{FixedSource, PickerMemory, PickerSession, Row, RowKey};
use misty::testing::{TestWindow, TreeWindow, drawn_icons, missing_icons};
use misty::view::{
    SidebarEntry, card, column, figure, figures, icon_button, picker, sidebar, status_bar, tab,
    tab_strip,
};
use misty::widgets::{
    Breadcrumb, Button, Crumb, SeverityMark, StatusLine, StatusSegment, TabBadge, TabStrip, Tile,
    TileGrid, TileSource, TitleBar, TitleBarButton, Toasts, ToolButton, Toolbar,
};
use misty::{
    AnyIcon, App, Element, Frame, Icon, IconSet, LayoutDirection, Notice, Notifier, Rect, Severity,
    StyledText, Svg, Theme, ThemeToken, Widget, WindowId,
};

// ========================================================================
// Constants
// ========================================================================

/// The window's size.
const WIDTH: u32 = 800;
const HEIGHT: u32 = 600;

/// The app's icon, as its set names it.
const LOGO: &str = "logo";

/// A name the app's set lacks.
const MISSPELLED: &str = "lgoo";

// ========================================================================
// Data Structures
// ========================================================================

/// A window whose elements each show `icon`.
struct Shelf {
    icon: AnyIcon,
    icons: IconSet,
    picking: bool,
    theme: Theme,
}

/// A grid's only tile.
struct OneTile(Tile);

// ========================================================================
// OneTile Implementations
// ========================================================================

impl TileSource for OneTile {
    fn tile_count(&self) -> usize {
        1
    }

    fn tile(&self, _index: usize) -> Tile {
        self.0.clone()
    }
}

// ========================================================================
// Shelf Implementations
// ========================================================================

impl App for Shelf {
    fn view(&self, _window: WindowId) -> Element<'_, Self> {
        let open = || {
            let row = Row::new(RowKey(1), "row").with_icon(&self.icon);
            let source = FixedSource::new("rows", "Open", vec![row], "Open", |key| Some(key.0));
            PickerSession::<u64>::synchronous(Box::new(source), PickerMemory::default())
        };
        let line = StatusLine::new(StyledText::new()).with_segment(
            StatusSegment::new(StyledText::plain("status", ThemeToken::Foreground.into()))
                .with_icon(&self.icon),
        );
        column([
            tab_strip([tab(1, "tab").icon(&self.icon)], Some(&1)).into(),
            icon_button(&self.icon, "button").into(),
            card("card").icon(&self.icon).into(),
            figures([figure("figure", "1").icon(&self.icon, ThemeToken::Accent)]),
            sidebar([SidebarEntry::new("entry").icon(&self.icon)], 0, |_, _| {}).into(),
            status_bar(line).into(),
        ])
        .overlay_if(self.picking, picker(open))
    }

    fn theme(&self) -> &Theme {
        &self.theme
    }

    fn icons(&self) -> Option<&IconSet> {
        Some(&self.icons)
    }
}

// ========================================================================
// Functions
// ========================================================================

/// A document, each parse of which is an icon of its own.
fn svg() -> Svg {
    Svg::parse(b"<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 8 8'><rect width='8' height='8'/></svg>")
        .expect("a valid svg")
}

/// A set naming one icon [`LOGO`].
fn set() -> IconSet {
    let mut icons = IconSet::new();
    icons.insert(LOGO, svg());
    icons
}

/// The names of the icons on `frame`, in order, but the tab's close button's.
fn names(frame: &Frame) -> Vec<Option<String>> {
    let names = drawn_icons(frame).into_iter().map(|icon| icon.name);
    names
        .filter(|name| name.as_deref() != Some(Icon::Close.name()))
        .collect()
}

/// Opens the picker of `window`, its rows taken in.
fn open_picker(window: &mut TreeWindow<Shelf>) {
    window.update(|app| app.picking = true);
    window.about_to_wait();
}

/// How many icons on `frame` go by `name`.
fn count(frame: &Frame, name: Option<&str>) -> usize {
    let shown = names(frame);
    shown
        .iter()
        .filter(|shown| shown.as_deref() == name)
        .count()
}

/// A window of a [`Shelf`] showing `icon`.
fn shelf(icon: AnyIcon) -> TreeWindow<Shelf> {
    let app = Shelf {
        icon,
        icons: set(),
        picking: false,
        theme: Theme::dark(),
    };
    TreeWindow::new(app, "shelf", WIDTH, HEIGHT)
}

/// `icon` in each widget that takes one but that no element of [`Shelf`]
/// shows, with the widget's name.
fn widgets_showing(icon: &AnyIcon) -> Vec<(&'static str, Frame)> {
    let theme = Theme::dark();
    let window = TestWindow::new(WIDTH, HEIGHT);
    let drawn = |draw: &mut dyn FnMut(&mut Frame, Rect)| {
        let mut frame = window.frame();
        frame.set_icons(&set());
        draw(&mut frame, Rect::new(0.0, 0.0, 400.0, 40.0));
        frame
    };
    let mut button = Button::new("button").with_icon(icon);
    let mut crumbs = Breadcrumb::new(vec![Crumb::new("crumb").with_icon(icon)]);
    let mut toolbar = Toolbar::new(vec![ToolButton::new("tool").with_icon(icon).into()]);
    let mut strip = TabStrip::new();
    let tab = strip.push("tab");
    strip.set_badge(tab, Some(TabBadge::new(icon, "badge")));
    let mut title =
        TitleBar::new("title").with_app_buttons(vec![TitleBarButton::icon(icon, "help")]);
    let mut tiles = TileGrid::new();
    let source = OneTile(Tile::new("tile").with_icon(icon));
    let mut notifier = Notifier::new();
    notifier.notify(Notice::warning("toast"));
    let mut toasts = Toasts::new()
        .with_severity_mark(SeverityMark::Icon)
        .with_icon(Severity::Warning, icon);
    let whole = Rect::new(0.0, 0.0, WIDTH as f32, HEIGHT as f32);
    vec![
        (
            "tile",
            drawn(&mut |frame, _| {
                tiles.lend(&source).draw(frame, whole, &theme);
            }),
        ),
        (
            "toast",
            drawn(&mut |frame, _| {
                toasts.lend(&mut notifier).draw(frame, whole, &theme);
            }),
        ),
        (
            "button",
            drawn(&mut |frame, area| {
                button.draw(frame, area, &theme);
            }),
        ),
        (
            "breadcrumb",
            drawn(&mut |frame, area| {
                crumbs.draw(frame, area, &theme);
            }),
        ),
        (
            "toolbar",
            drawn(&mut |frame, area| {
                toolbar.draw(frame, area, &theme);
            }),
        ),
        (
            "tab badge",
            drawn(&mut |frame, area| {
                strip.draw(frame, area, &theme);
            }),
        ),
        (
            "title bar",
            drawn(&mut |frame, area| {
                title.draw(frame, area, &theme);
            }),
        ),
    ]
}

// ========================================================================
// Tests
// ========================================================================

#[test]
fn test_every_element_and_widget_shows_each_kind_of_icon() {
    let kinds: [(AnyIcon, Option<&str>); 3] = [
        (Icon::Save.into(), Some("save")),
        (svg().into(), None),
        (LOGO.into(), Some(LOGO)),
    ];
    for (icon, name) in kinds {
        for (widget, frame) in widgets_showing(&icon) {
            assert_eq!(count(&frame, name), 1, "{widget}: {:?}", names(&frame));
        }
        let mut window = shelf(icon);
        assert_eq!(
            count(window.frame(), name),
            6,
            "the tab, the button, the card, the figure, the entry, and the segment: {:?}",
            names(window.frame())
        );
        open_picker(&mut window);
        assert_eq!(count(window.frame(), name), 7, "and the picker's row");
        assert_eq!(missing_icons(window.frame()), Vec::<String>::new());
    }
}

#[test]
fn test_icons_changed_while_shown_and_a_new_theme_reach_every_element() {
    let mut window = shelf(LOGO.into());
    open_picker(&mut window);
    // Marked by another name, since both documents go by the icon's own.
    let light = svg();
    window.update(|app| {
        app.icons.insert_light(LOGO, light.clone());
        app.icons.insert("a light one", light.clone());
    });
    assert_eq!(count(window.frame(), Some(LOGO)), 7, "still dark");
    window.update(|app| app.theme = Theme::light());
    assert_eq!(count(window.frame(), Some("a light one")), 7);
    assert_eq!(count(window.frame(), Some(LOGO)), 0);
    // Taken out of the set, it is missed everywhere, none keeping a copy.
    window.update(|app| app.icons = IconSet::new());
    assert_eq!(names(window.frame()).into_iter().flatten().count(), 0);
}

#[test]
fn test_a_name_the_set_lacks_draws_nothing_and_is_listed() {
    let window = shelf(MISSPELLED.into());
    assert_eq!(names(window.frame()), Vec::<Option<String>>::new());
    assert_eq!(missing_icons(window.frame()), [MISSPELLED]);
    let own = shelf(Icon::Save.name().into());
    assert_eq!(
        missing_icons(own.frame()),
        ["save"],
        "misty's icons are not found by name unasked"
    );
}

#[test]
fn test_only_mistys_own_icon_turns_around_from_right_to_left() {
    let shown = |icon: AnyIcon| {
        let mut window = shelf(icon);
        window.update(|app| {
            app.icons = IconSet::new().with_misty_icons();
            app.theme.direction = LayoutDirection::RightToLeft;
        });
        let mut shown = names(window.frame());
        shown.dedup();
        shown
    };
    let right = [Some("arrow-right".to_owned())];
    let left = [Some("arrow-left".to_owned())];
    assert_eq!(shown(Icon::ArrowLeft.into()), right);
    assert_eq!(shown("arrow-left".into()), left);
    assert_eq!(shown(Icon::ArrowLeft.svg().into()), left);
}
