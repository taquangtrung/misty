//! Every box misty draws keeps its shape whatever it holds: its corners
//! round, its border whole, and the lines inside it meeting its edges.

use std::time::Instant;

use crate::app::frame::Frame;
use crate::app::offscreen::{self, Snapshot};
use crate::app::widget::Widget;
use crate::base::color::{Rgb, Rgba};
use crate::base::geometry::Rect;
use crate::base::notice::{Notice, Notifier, Progress};
use crate::base::styled::StyledText;
use crate::base::theme::{Shape, Theme, ThemeToken};
use crate::render::paragraph::Paragraph;
use crate::testing::TreeWindow;
use crate::view::{Extent, canvas, card, column, page, text};
use crate::widgets::completion_list::POPUP_CORNER_RADIUS;
use crate::widgets::picker::{FixedSource, Picker, PickerMemory, PickerSession, Row, RowKey};
use crate::widgets::{
    ActionMenu, ActionMenuCommand, ActionMenuSwitch, CompletionList, CompletionRow, Dialog,
    DialogButton, DropList, DropRow, InfoCard, Menu, MenuItem, PopupSide, SeverityMark, Toasts,
};
use crate::{App, Element, WindowId};

// ========================================================================
// Constants
// ========================================================================

/// The size of the window each box is drawn in, in logical pixels.
const WINDOW: (u32, u32) = (800, 440);

/// The scales boxes are drawn at, whole and not.
const SCALES: [f64; 2] = [1.0, 1.5];

/// A border color nothing else is drawn in, so a box is found by it.
const BORDER: Rgb = Rgb::new(255, 0, 255);

/// How round the boxes are, in logical pixels: rounder than any theme's, so
/// a square part inside one shows past the curve.
const RADIUS: u16 = 14;

/// What a popup opens beside, in logical pixels.
const ANCHOR: Rect = Rect::new(100.0, 100.0, 60.0, 20.0);

// ========================================================================
// Data Structures
// ========================================================================

/// An app showing one element built from nothing but a theme.
struct Shown {
    /// What it shows.
    build: fn() -> Element<'static, Self>,
    /// The colors it is drawn in.
    theme: Theme,
}

// ========================================================================
// Shown Implementations
// ========================================================================

impl App for Shown {
    fn view(&self, _window: WindowId) -> Element<'_, Self> {
        (self.build)()
    }

    fn theme(&self) -> &Theme {
        &self.theme
    }
}

// ========================================================================
// Functions
// ========================================================================

/// A theme hard on boxes: round corners, headers filled, highlights across
/// the whole row, and no shadow, so what is beside a box is one color.
fn hard_theme() -> Theme {
    Theme {
        border: BORDER,
        filled_headers: true,
        shape: Shape {
            control_radius: 0,
            corner_radius: RADIUS,
            highlight_inset: 0,
            shadow: None,
            ..Shape::MODERN
        },
        ..Theme::dark()
    }
}

/// The smallest rectangle around every pixel of `BORDER` in `snapshot`.
fn bordered(snapshot: &Snapshot, what: &str) -> Rect {
    let (wide, tall) = snapshot.size();
    let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0, 0);
    for y in 0..tall {
        for x in 0..wide {
            if snapshot.pixel(x as f32, y as f32) == BORDER {
                (left, top) = (left.min(x), top.min(y));
                (right, bottom) = (right.max(x + 1), bottom.max(y + 1));
            }
        }
    }
    assert!(left < right && top < bottom, "{what}: no box drawn");
    Rect::new(
        left as f32,
        top as f32,
        (right - left) as f32,
        (bottom - top) as f32,
    )
}

/// Panics unless the box drawn in `snapshot` has its border whole along
/// each edge and nothing past the curve of its corners.
fn assert_box_whole(snapshot: &Snapshot, theme: &Theme, scale: f64, what: &str) {
    let what = format!("{what} at scale {scale}");
    let at = bordered(snapshot, &what);
    let (right, bottom) = (at.x + at.width - 1.0, at.y + at.height - 1.0);
    let radius = f32::from(theme.shape.corner_radius) * scale as f32;
    let curve = radius.ceil() + 1.0;
    let (wide, tall) = (at.width - 2.0 * curve, at.height - 2.0 * curve);
    assert!(wide > 0.0 && tall > 0.0, "{what}: a box of some size");
    let horizontal = format!("{what}: the top or bottom edge");
    let vertical = format!("{what}: the left or right edge");
    for step in 0..wide as u32 {
        let x = at.x + curve + step as f32;
        snapshot.assert_pixel(x, at.y, BORDER, &horizontal);
        snapshot.assert_pixel(x, bottom, BORDER, &horizontal);
    }
    for step in 0..tall as u32 {
        let y = at.y + curve + step as f32;
        snapshot.assert_pixel(at.x, y, BORDER, &vertical);
        snapshot.assert_pixel(right, y, BORDER, &vertical);
    }
    // What is beside the box, dimmed or not.
    let beside = snapshot.pixel(at.x - 2.0, at.y - 2.0);
    let corner = format!("{what}: past a corner");
    for down in 0..radius as u32 {
        for across in 0..radius as u32 {
            let (across, down) = (across as f32, down as f32);
            let out = (radius - across - 0.5).hypot(radius - down - 0.5);
            if out < radius + 1.0 {
                continue;
            }
            for x in [at.x + across, right - across] {
                for y in [at.y + down, bottom - down] {
                    snapshot.assert_pixel(x, y, beside, &corner);
                }
            }
        }
    }
}

/// Checks the box `draw` draws in a window, given its bounds, at each
/// scale.
fn check(what: &str, draw: impl FnMut(&mut Frame, Rect, &Theme)) {
    check_in(&hard_theme(), what, draw);
}

/// What [`check`] does, in `theme`.
fn check_in(theme: &Theme, what: &str, mut draw: impl FnMut(&mut Frame, Rect, &Theme)) {
    for scale in SCALES {
        let size = |logical: u32| (f64::from(logical) * scale) as u32;
        let drawn = offscreen::render_at(size(WINDOW.0), size(WINDOW.1), scale, |frame| {
            frame.clear(Rgba::from(theme.background));
            let bounds = frame.bounds();
            draw(frame, bounds, theme);
        });
        let Some(snapshot) = drawn else {
            return;
        };
        assert_box_whole(&snapshot, theme, scale, what);
    }
}

/// The element `build` builds, drawn as a window's whole content.
fn drawn(build: fn() -> Element<'static, Shown>, scale: f64) -> Option<Snapshot> {
    let theme = hard_theme();
    TreeWindow::new(Shown { build, theme }, "t", WINDOW.0, WINDOW.1).render_at(scale)
}

/// An element filling all the room it is given.
fn filling() -> Element<'static, Shown> {
    canvas(|frame: &mut Frame, room: Rect, theme: &Theme| frame.fill_rect(room, theme.accent))
        .into()
}

/// A line of plain text.
fn line(text: &str) -> StyledText {
    StyledText::plain(text, ThemeToken::Foreground.into())
}

// ========================================================================
// Tests
// ========================================================================

#[test]
fn test_a_completion_list_keeps_its_corners_and_border_whole() {
    // A completion list's corners are tighter than other popups'.
    let mut tight = hard_theme();
    tight.shape.corner_radius = POPUP_CORNER_RADIUS;
    check_in(&tight, "a completion list", |frame, area, theme| {
        let rows = ["alpha", "beta"].map(|label| CompletionRow::new(label).with_kind('f'));
        for selected in [0, 1] {
            let mut list = CompletionList::new(rows.to_vec(), ANCHOR);
            list.set_selected(Some(selected));
            list.draw(frame, area, theme);
        }
    });
}

#[test]
fn test_an_info_card_keeps_its_corners_and_border_whole() {
    check("an info card", |frame, area, theme| {
        InfoCard::new(vec![line("one"), line("two")], ANCHOR)
            .with_footer("more")
            .draw(frame, area, theme);
    });
}

#[test]
fn test_an_action_menu_keeps_its_corners_and_border_whole() {
    check("an action menu", |frame, area, theme| {
        let switches = vec![ActionMenuSwitch::new("-a", "All")];
        let commands = vec![ActionMenuCommand::new("c", "Commit")];
        ActionMenu::new("Commit", switches, commands).draw(frame, area, theme);
    });
}

#[test]
fn test_a_menu_keeps_its_corners_and_border_whole() {
    check("a menu", |frame, area, theme| {
        let items = (0..3u8).map(|id| MenuItem::new(id, "Item").into());
        let mut menu = Menu::new(items.collect());
        menu.open(ANCHOR, PopupSide::Below);
        menu.move_highlight(1);
        menu.draw(frame, area, theme);
    });
}

#[test]
fn test_a_drop_list_keeps_its_corners_and_border_whole() {
    check("a drop list", |frame, _, theme| {
        for selected in [0, 1] {
            let mut list = DropList::new(["one", "two"].map(DropRow::new).to_vec());
            list.set_selected(Some(selected));
            let room = Rect::new(100.0, 100.0, 300.0, 200.0);
            list.draw(frame, room, theme);
        }
    });
}

#[test]
fn test_a_dialog_keeps_its_corners_and_border_whole() {
    check("a dialog", |frame, area, theme| {
        Dialog::new(
            "Save?",
            vec![Paragraph::plain(
                "Your changes are not saved.",
                ThemeToken::Foreground.into(),
            )],
        )
        .with_close_button()
        .with_button(DialogButton::new(0, "Save"))
        .draw(frame, area, theme);
    });
}

#[test]
fn test_a_picker_keeps_its_corners_and_border_whole() {
    check("a picker", |frame, area, theme| {
        let rows = (0..60).map(|key| Row::new(RowKey(key), format!("row {key}")));
        let source =
            FixedSource::<u64>::new("t", "Rows", rows.collect(), "Open", |key| Some(key.0));
        let session =
            PickerSession::<u64, ()>::synchronous(Box::new(source), PickerMemory::default());
        Picker::new(session).draw(frame, area, theme);
    });
}

#[test]
fn test_every_toast_keeps_its_corners_and_border_over_its_mark() {
    for mark in [SeverityMark::Bar, SeverityMark::Icon] {
        check("a toast", |frame, area, theme| {
            let mut notifier = Notifier::new();
            notifier.notify(Notice::error("push failed"));
            let mut toasts = Toasts::new().with_severity_mark(mark);
            toasts.lend(&mut notifier).draw(frame, area, theme);
        });
    }
    check("a task's card", |frame, area, theme| {
        let mut notifier = Notifier::new();
        notifier.start(Progress::new("Cloning"), Instant::now());
        notifier.show_task_cards();
        Toasts::new().lend(&mut notifier).draw(frame, area, theme);
    });
}

#[test]
fn test_a_card_keeps_its_corners_and_border_over_a_body_filling_it() {
    for scale in SCALES {
        let card = || {
            let card = Element::from(card("Title").body(filling()));
            column([card.width(Extent::Px(200.0)).height(Extent::Px(120.0))]).padding_px(40.0, 40.0)
        };
        let Some(snapshot) = drawn(card, scale) else {
            return;
        };
        assert_box_whole(&snapshot, &hard_theme(), scale, "a card");
    }
}

/// A page's lines are one piece each: the header's and the footer's from
/// edge to edge, and the sidebar's from the one to the other.
#[test]
fn test_a_page_s_lines_run_whole_and_meet() {
    for scale in SCALES {
        let build = || {
            page("Page")
                .header(text("header"))
                .sidebar(filling())
                .filled(filling())
                .footer(text("footer"))
                .into()
        };
        let Some(snapshot) = drawn(build, scale) else {
            return;
        };
        let (wide, tall) = snapshot.size();
        let is_line = |x: u32, y: u32| snapshot.pixel(x as f32, y as f32) == BORDER;
        let whole: Vec<u32> = (0..tall)
            .filter(|&y| (0..wide).all(|x| is_line(x, y)))
            .collect();
        let (Some(&first), Some(&last)) = (whole.first(), whole.last()) else {
            panic!("no line from edge to edge at scale {scale}");
        };
        assert!(
            first < last,
            "a line under the header and one over the footer"
        );
        // Inside them, from the lowest line of the top ones.
        let below = whole
            .iter()
            .copied()
            .filter(|&y| y < tall / 2)
            .max()
            .unwrap_or(first);
        let above = whole
            .iter()
            .copied()
            .find(|&y| y > tall / 2)
            .unwrap_or(last);
        let sidebar = (0..wide).find(|&x| (below..=above).all(|y| is_line(x, y)));
        let sidebar = sidebar.unwrap_or_else(|| panic!("no whole line at scale {scale}"));
        let edge = snapshot.pixel(sidebar as f32 - 1.0, tall as f32 / 2.0);
        assert_ne!(
            edge,
            hard_theme().background,
            "no gap before the line at scale {scale}"
        );
    }
}
