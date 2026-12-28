//! What is not turned around in a window laid out from right to left: text
//! and code read as they do elsewhere, a click lands on the character under
//! it, and an arrow key goes the way it points. That everything else is the
//! mirror image of the window from left to right is in `tests/random.rs`.

use std::cell::RefCell;
use std::rc::Rc;

use misty::accesskit::{Node, Role, TextDirection};
use misty::layout::Extent;
use misty::testing::{TreeWindow, access_tree};
use misty::view::{canvas, column, field, form, held, row, text, text_field};
use misty::widgets::CodeView;
use misty::{
    App, Element, KeyScheme, LayoutDirection, Point, PointerButton, Rect, Theme, WindowId,
};

// ========================================================================
// Constants
// ========================================================================

/// The window's size.
const WIDTH: u32 = 600;
const HEIGHT: u32 = 300;

/// What the fields and the code hold.
const WORDS: &str = "abcdef";

// ========================================================================
// Data Structures
// ========================================================================

/// A form of two fields, a code view, and a canvas told of the pointer.
struct Form {
    code: Rc<RefCell<CodeView>>,
    moved: Option<Point>,
    on_the_grid: String,
    proportional: String,
    theme: Theme,
}

// ========================================================================
// Form Implementations
// ========================================================================

impl Form {
    fn new(direction: LayoutDirection) -> Self {
        Self {
            code: Rc::new(RefCell::new(CodeView::new(WORDS))),
            moved: None,
            on_the_grid: WORDS.to_owned(),
            proportional: WORDS.to_owned(),
            theme: Theme {
                direction,
                ..Theme::dark()
            },
        }
    }
}

impl App for Form {
    fn view(&self, _window: WindowId) -> Element<'_, Self> {
        let chart = canvas(|_, _, _| {}).left_to_right();
        column([
            row([
                text("first").into(),
                Element::from(chart)
                    .on_pointer_move(|app: &mut Self, at| app.moved = at)
                    .grow(1.0)
                    .height(Extent::Text(2.0)),
            ]),
            form([
                field(
                    "proportional",
                    text_field(&self.proportional)
                        .on_change(|app: &mut Self, to| app.proportional = to),
                ),
                field(
                    "grid",
                    text_field(&self.on_the_grid)
                        .monospace()
                        .on_change(|app: &mut Self, to| app.on_the_grid = to),
                ),
            ]),
            held(&self.code)
                .access(|view: &CodeView, frame, id| view.access(frame, id))
                .into(),
        ])
    }

    fn key_scheme(&self) -> KeyScheme {
        KeyScheme::VIM_AND_EMACS
    }

    fn theme(&self) -> &Theme {
        &self.theme
    }
}

// ========================================================================
// Functions
// ========================================================================

fn open(direction: LayoutDirection) -> TreeWindow<Form> {
    TreeWindow::new(Form::new(direction), "form", WIDTH, HEIGHT)
}

/// The runs of text of `window`'s `role` named `name`.
fn runs(window: &TreeWindow<Form>, role: Role, name: &str) -> Vec<Node> {
    let tree = access_tree(window.frame(), "form");
    let node = |id| tree.nodes.iter().find(|(node, _)| *node == id);
    let found = tree
        .nodes
        .iter()
        .find(|(_, node)| node.role() == role && node.label().unwrap_or_default() == name);
    let (_, found) = found.expect("the control is described");
    let children = found.children().iter().filter_map(|id| node(*id));
    children.map(|(_, node)| node.clone()).collect()
}

/// Where the character at `index` of `run` starts, a third into it.
fn into_character(run: &Node, index: usize) -> Point {
    let bounds = run.bounds().expect("bounds");
    let start = run.character_positions().expect("positions")[index];
    let width = run.character_widths().expect("widths")[index];
    let y = (bounds.y0 + bounds.y1) / 2.0;
    Point::new(bounds.x0 as f32 + start + width / 3.0, y as f32)
}

// ========================================================================
// Tests
// ========================================================================

#[test]
fn test_a_click_lands_on_the_character_under_it_and_arrows_go_where_they_point() {
    for name in ["proportional", "grid"] {
        let mut window = open(LayoutDirection::RightToLeft);
        let run = &runs(&window, Role::TextInput, name)[0];
        assert_eq!(run.text_direction(), Some(TextDirection::LeftToRight));
        let positions = run.character_positions().expect("positions");
        assert!(positions.is_sorted(), "{name}: read from the left");
        window.click_at(into_character(run, 2), PointerButton::Left);
        window.type_text("X");
        window.press("<right>");
        window.type_text("Y");
        window.press("<left> <left>");
        window.type_text("Z");
        let app = window.app();
        let typed = match name {
            "grid" => &app.on_the_grid,
            _ => &app.proportional,
        };
        assert_eq!(typed, "abXZcYdef", "{name}");
    }
}

#[test]
fn test_the_input_method_is_told_where_the_caret_is_seen() {
    for name in ["proportional", "grid"] {
        let mut window = open(LayoutDirection::RightToLeft);
        let run = &runs(&window, Role::TextInput, name)[0];
        let at = into_character(run, 3);
        window.click_at(at, PointerButton::Left);
        window.about_to_wait();
        let area: Rect = window.ime_area().expect("a caret");
        assert!((area.x - at.x).abs() < 6.0, "{name}: {area:?} for {at:?}");
    }
}

#[test]
fn test_code_is_the_same_in_either_direction() {
    let mut selected = Vec::new();
    for direction in [LayoutDirection::LeftToRight, LayoutDirection::RightToLeft] {
        let mut window = open(direction);
        let run = runs(&window, Role::MultilineTextInput, "").remove(0);
        window.drag(into_character(&run, 1), into_character(&run, 4));
        let code = window.app().code.borrow();
        selected.push((run.bounds(), code.selected_text().map(str::to_owned)));
    }
    assert_eq!(selected[0], selected[1]);
    assert_eq!(selected[0].1.as_deref(), Some("bcd"));
}

#[test]
fn test_a_left_to_right_canvas_is_told_of_the_pointer_from_its_left() {
    let mut window = open(LayoutDirection::RightToLeft);
    window.send(&misty::Input::PointerMoved(Point::new(30.0, 4.0)));
    assert_eq!(window.app().moved, Some(Point::new(30.0, 4.0)));
}
