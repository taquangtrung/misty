//! Random input against everything that takes any: a window of one of each
//! control, the text inputs, and what reads text. Nothing may panic, and
//! what always holds must hold after every step: the tree a screen reader
//! is given is whole, a caret is on a character, undoing everything gives
//! the text back, code edited piece by piece is what the same text opened
//! afresh is, and a window laid out from right to left is the mirror image
//! of the same window from left to right, whatever is done to both.
//!
//! A failure prints the shortest input that still fails, and keeps its seed
//! in `tests/random.proptest-regressions`, tried first from then on: commit
//! it with the fix. For a longer search:
//!
//! ```sh
//! PROPTEST_CASES=5000 cargo test -p misty --all-features --test random
//! ```

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::env;
use std::ops::Range;
use std::time::Duration;

use accesskit_consumer::Tree;
use misty::accesskit;
use misty::testing::{TestWindow, TreeWindow, access_tree, node_focus};
use misty::view::{
    MenuRequest, button, checkbox, color_field, column, context_menu, custom, dialog, field, form,
    list, menu, names_field, radio, row, select, slider, split, stepper, tab, tab_strip, table,
    text, text_area, text_field,
};
use misty::widgets::{
    CodeView, Document, FindCase, HtmlOptions, ListSource, MenuEntry, MenuItem, NumberRange,
    TableColumn, TableSource, TextArea, TextField,
};
use misty::{
    AccessAction, AccessPosition, AccessSelection, AccessText, App, Axis, ButtonInput, Composition,
    Element, FocusId, ImeInput, Input, Key, KeyCode, KeyScheme, LayoutDirection, Mods, Paragraph,
    Point, PointerButton, Rect, Rgb, TextInput, Theme, ThemeToken, WheelDelta, WheelInput, Widget,
    WindowId, parse_key, parse_key_sequence,
};
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;

// ========================================================================
// Constants
// ========================================================================

/// How big the window is at first.
const SIZE: (u32, u32) = (700, 500);

/// The most steps taken in one try, and how many tries of each kind: some
/// seconds of them, unless `PROPTEST_CASES` says how many.
const STEPS: usize = 30;
const WINDOW_TRIES: u32 = 24;
const TEXT_TRIES: u32 = 64;

/// Where the seeds of what failed once are kept.
const REGRESSIONS: &str = "tests/random.proptest-regressions";

/// The id the widgets tried alone are described as.
const ID: FocusId = FocusId::new("tried");

/// Text that is hard: letters of several bytes, both ways of writing, marks
/// that join, wide characters, line endings, and tabs.
const HARD: &str = "[a-c _.,(éßאבم漢🙂\u{301}\u{200d}\r\n\t]{0,12}";

/// The names of the tabs, options, and rows.
const NAMES: [&str; 4] = ["one", "two words", "שלוש", "漢字🙂"];

// ========================================================================
// Data Structures
// ========================================================================

/// One thing done to a window.
#[derive(Clone, Debug)]
enum Step {
    /// A screen reader asks something of the node this many places down
    /// the tree.
    Ask(usize, Asked),
    /// The pointer is dragged from one place to another.
    Drag(Point, Point),
    Input(Input),
    Resize(u32, u32),
    /// Time goes by.
    Wait(u64),
}

/// What a screen reader asks.
#[derive(Clone, Debug)]
enum Asked {
    Click,
    Decrement,
    Focus,
    Increment,
    /// From and to this many characters into the node.
    Select(usize, usize),
    Set(String),
}

/// An app of one of each control, each keeping what it is told.
struct Everything {
    chosen: usize,
    color: Rgb,
    cursor: usize,
    is_asking: bool,
    /// Whether it has the controls that hold text, which is not mirrored.
    is_texted: bool,
    menu: Option<MenuRequest>,
    names: Vec<String>,
    notes: String,
    notes_version: u64,
    number: f64,
    on: bool,
    query: String,
    secret: String,
    selected: BTreeSet<usize>,
    theme: Theme,
}

/// Rows for a list and a table.
struct Rows;

// ========================================================================
// Everything Implementations
// ========================================================================

impl Everything {
    fn new() -> Self {
        Self {
            chosen: 0,
            color: Rgb::new(1, 2, 3),
            cursor: 0,
            is_asking: false,
            is_texted: true,
            menu: None,
            names: vec!["a".to_owned()],
            notes: "Some words\nand more".to_owned(),
            notes_version: 0,
            number: 3.0,
            on: false,
            query: String::new(),
            secret: "hush".to_owned(),
            selected: BTreeSet::new(),
            theme: Theme::dark(),
        }
    }

    /// The app laid out from `direction`.
    fn laid_out(self, direction: LayoutDirection) -> Self {
        Self {
            theme: Theme {
                direction,
                ..self.theme
            },
            ..self
        }
    }
}

impl App for Everything {
    fn view(&self, _window: WindowId) -> Element<'_, Self> {
        const OPTIONS: [(usize, &str); 4] =
            [(0, NAMES[0]), (1, NAMES[1]), (2, NAMES[2]), (3, NAMES[3])];
        let range = NumberRange::new(0.0, 10.0, 0.5);
        let entries = || {
            vec![
                MenuEntry::from(MenuItem::new(0, "Ask")),
                MenuEntry::from(MenuItem::new(1, "Switch")),
            ]
        };
        let pick = |app: &mut Self, chosen: usize| match chosen {
            0 => app.is_asking = true,
            _ => app.on = !app.on,
        };
        let tabs = NAMES
            .iter()
            .enumerate()
            .map(|(index, name)| tab(index, name));
        let mut controls = vec![
            field(
                "Check",
                checkbox("On", self.on).on_change(|app: &mut Self, on| app.on = on),
            ),
            field(
                "Radio",
                radio(&OPTIONS, &self.chosen).on_change(|app: &mut Self, to| app.chosen = to),
            ),
            field(
                "Select",
                select(&OPTIONS, &self.chosen).on_change(|app: &mut Self, to| app.chosen = to),
            ),
            field(
                "Slider",
                slider(range, self.number).on_change(|app: &mut Self, to| app.number = to),
            ),
            field(
                "Stepper",
                stepper(range, self.number).on_change(|app: &mut Self, to| app.number = to),
            ),
        ];
        let texted = [
            field(
                "Query",
                text_field(&self.query).on_change(|app: &mut Self, to| app.query = to),
            ),
            field(
                "Secret",
                text_field(&self.secret)
                    .masked()
                    .on_change(|app: &mut Self, to| app.secret = to),
            ),
            field(
                "Color",
                color_field(self.color).on_change(|app: &mut Self, to| app.color = to),
            ),
            field(
                "Names",
                names_field(&self.names).on_change(|app: &mut Self, to| app.names = to),
            ),
            field(
                "Notes",
                text_area(&self.notes, self.notes_version)
                    .rows(4)
                    .on_change(|app: &mut Self, to| {
                        app.notes = to;
                        app.notes_version += 1;
                    }),
            ),
        ];
        if self.is_texted {
            controls.extend(texted);
        }
        let controls = form(controls).scroll();
        let columns = vec![
            TableColumn::new("First", 10.0),
            TableColumn::new("Second", 14.0),
        ];
        let mut data = vec![
            list(&Rows, self.cursor)
                .selected(&self.selected)
                .on_cursor_move(|app: &mut Self, to| app.cursor = to)
                .on_select(|app: &mut Self, to| app.selected = to)
                .into(),
            table(&Rows, columns, self.cursor)
                .on_cursor_move(|app: &mut Self, to| app.cursor = to)
                .into(),
        ];
        if self.is_texted {
            data.push(
                custom(|| {
                    let mut code = CodeView::new("fn a() {\n\tb();\n}\n");
                    code.set_editable(true);
                    code
                })
                .access(|view: &CodeView, frame, id| view.access(frame, id))
                .access_action(|view: &mut CodeView, id, action| view.access_action(id, action))
                .into(),
            );
        }
        let data = column(data);
        let root = column([
            tab_strip(tabs, Some(&self.chosen))
                .on_activate(|app: &mut Self, to| app.chosen = to)
                .into(),
            row([
                button("Ask")
                    .on_click(|app: &mut Self| app.is_asking = true)
                    .into(),
                menu("Menu", entries()).on_choose(pick).into(),
            ]),
            split(Axis::Horizontal, 0.5, controls, data).into(),
            Element::from(text(&self.query))
                .on_context_menu(|app: &mut Self, at| app.menu = Some(at)),
        ]);
        let body = vec![Paragraph::plain("Sure?", ThemeToken::Foreground.into())];
        let root = root.overlay_if(
            self.is_asking,
            dialog("Really", body)
                .button("No", |app: &mut Self| app.is_asking = false)
                .primary("Yes", |app: &mut Self| app.is_asking = false)
                .on_close(|app: &mut Self| app.is_asking = false),
        );
        match self.menu {
            Some(at) => root.overlay(
                context_menu(entries(), at)
                    .on_choose(move |app: &mut Self, chosen| {
                        app.menu = None;
                        pick(app, chosen);
                    })
                    .on_close(|app: &mut Self| app.menu = None),
            ),
            None => root,
        }
    }

    fn key_scheme(&self) -> KeyScheme {
        KeyScheme::VIM_AND_EMACS
    }

    fn theme(&self) -> &Theme {
        &self.theme
    }
}

// ========================================================================
// Rows Implementations
// ========================================================================

impl ListSource for Rows {
    fn row_count(&self) -> usize {
        NAMES.len() * NAMES.len()
    }

    fn row_text(&self, row: usize) -> Cow<'_, str> {
        Cow::Borrowed(NAMES[row % NAMES.len()])
    }
}

impl TableSource for Rows {
    fn row_count(&self) -> usize {
        ListSource::row_count(self)
    }

    fn cell_text(&self, row: usize, column: usize) -> Cow<'_, str> {
        Cow::Borrowed(NAMES[(row + column) % NAMES.len()])
    }
}

// ========================================================================
// Strategies
// ========================================================================

fn any_point() -> impl Strategy<Value = Point> {
    // Some of them outside the window.
    (-40.0..760.0_f32, -40.0..560.0_f32).prop_map(|(x, y)| Point::new(x, y))
}

fn any_mods() -> impl Strategy<Value = Mods> {
    prop_oneof![
        6 => Just(Mods::NONE),
        2 => Just(Mods::SHIFT),
        2 => Just(Mods::CTRL),
        1 => Just(Mods::ALT),
        1 => Just(Mods::CTRL | Mods::SHIFT),
        1 => Just(Mods::SUPER),
    ]
}

fn any_key() -> impl Strategy<Value = Key> {
    let code = prop_oneof![
        6 => prop::char::range(' ', '~').prop_map(KeyCode::Char),
        2 => prop::sample::select("éאبم漢🙂\u{301}".chars().collect::<Vec<_>>())
            .prop_map(KeyCode::Char),
        8 => prop::sample::select(vec![
            KeyCode::Backspace,
            KeyCode::Delete,
            KeyCode::Down,
            KeyCode::End,
            KeyCode::Enter,
            KeyCode::Esc,
            KeyCode::Home,
            KeyCode::Insert,
            KeyCode::Left,
            KeyCode::PageDown,
            KeyCode::PageUp,
            KeyCode::Right,
            KeyCode::Tab,
            KeyCode::Up,
        ]),
        1 => (1..13_u8).prop_map(KeyCode::F),
    ];
    (code, any_mods()).prop_map(|(code, mods)| Key::new(code, mods))
}

fn any_composition() -> impl Strategy<Value = Composition> {
    (HARD, any::<prop::sample::Index>(), any::<bool>()).prop_map(|(text, at, shown)| {
        let places: Vec<usize> = text
            .char_indices()
            .map(|(place, _)| place)
            .chain([text.len()])
            .collect();
        let at = *at.get(&places);
        Composition {
            cursor: shown.then_some((at, at)),
            text,
        }
    })
}

fn any_button(point: Point, mods: Mods, pressed: bool) -> impl Strategy<Value = Input> {
    prop::sample::select(vec![
        PointerButton::Left,
        PointerButton::Left,
        PointerButton::Middle,
        PointerButton::Right,
    ])
    .prop_map(move |button| {
        Input::PointerButton(ButtonInput {
            button,
            mods,
            position: point,
            pressed,
        })
    })
}

fn any_input() -> impl Strategy<Value = Input> {
    prop_oneof![
        10 => any_key().prop_map(Input::Key),
        1 => any_key().prop_map(Input::KeyReleased),
        3 => (any_point(), any_mods(), any::<bool>())
            .prop_flat_map(|(point, mods, pressed)| any_button(point, mods, pressed)),
        2 => any_point().prop_map(Input::PointerMoved),
        1 => Just(Input::PointerLeft),
        1 => Just(Input::FocusLost),
        1 => Just(Input::FocusGained),
        1 => any_composition().prop_map(|text| Input::Ime(ImeInput::Preedit(text))),
        1 => HARD.prop_map(|text| Input::Ime(ImeInput::Commit(text))),
        1 => (HARD, any_point()).prop_map(|(text, point)| Input::TextDropped(TextInput {
            position: Some(point),
            text,
        })),
        2 => (any_point(), any_mods(), -90.0..90.0_f32, any::<bool>()).prop_map(
            |(position, mods, by, smooth)| Input::Wheel(WheelInput {
                delta: match smooth {
                    true => WheelDelta::Pixels(Point::new(by / 3.0, by)),
                    false => WheelDelta::Lines(Point::new(0.0, by / 30.0)),
                },
                mods,
                position,
            }),
        ),
    ]
}

fn any_asked() -> impl Strategy<Value = Asked> {
    prop_oneof![
        Just(Asked::Click),
        Just(Asked::Decrement),
        Just(Asked::Focus),
        Just(Asked::Increment),
        // Past the end too, as from a tree that is out of date.
        (0..30_usize, 0..30_usize).prop_map(|(from, to)| Asked::Select(from, to)),
        HARD.prop_map(Asked::Set),
    ]
}

fn any_step() -> impl Strategy<Value = Step> {
    prop_oneof![
        12 => any_input().prop_map(Step::Input),
        3 => (0..200_usize, any_asked()).prop_map(|(node, asked)| Step::Ask(node, asked)),
        2 => (any_point(), any_point()).prop_map(|(from, to)| Step::Drag(from, to)),
        1 => (1..900_u32, 1..700_u32).prop_map(|(width, height)| Step::Resize(width, height)),
        2 => (0..900_u64).prop_map(Step::Wait),
    ]
}

// ========================================================================
// Functions
// ========================================================================

/// What `asked` asks of the node `target`, whose text, if it has any, is in
/// the run `run`.
fn action_of(asked: Asked, target: FocusId, run: FocusId) -> AccessAction {
    match asked {
        Asked::Click => AccessAction::Click(target),
        Asked::Decrement => AccessAction::Decrement(target),
        Asked::Focus => AccessAction::Focus(target),
        Asked::Increment => AccessAction::Increment(target),
        Asked::Select(from, to) => AccessAction::SelectText(AccessSelection {
            anchor: AccessPosition {
                character: from,
                run,
            },
            focus: AccessPosition { character: to, run },
            id: target,
        }),
        Asked::Set(text) => AccessAction::SetText(AccessText { id: target, text }),
    }
}

/// Takes `step` in `window`.
fn take(window: &mut TreeWindow<Everything>, step: Step) {
    match step {
        Step::Ask(node, asked) => {
            let tree = access_tree(window.frame(), "random");
            let nodes: Vec<_> = tree.nodes.iter().map(|(id, _)| *id).collect();
            let (_, chosen) = &tree.nodes[node % nodes.len()];
            let target = node_focus(nodes[node % nodes.len()]);
            let run = chosen.children().first().copied().map(node_focus);
            window.act(action_of(asked, target, run.unwrap_or(target)));
        }
        Step::Drag(from, to) => window.drag(from, to),
        Step::Input(input) => window.send(&input),
        Step::Resize(width, height) => window.resize(width, height),
        Step::Wait(millis) => {
            window.advance(Duration::from_millis(millis));
        }
    }
}

/// `step` as done to the mirror image of a window `width` wide.
fn mirrored(step: Step, width: f32) -> Step {
    let point = |point: Point| Point::new(width - point.x, point.y);
    let key = |key: Key| {
        let code = match key.code {
            KeyCode::Left => KeyCode::Right,
            KeyCode::Right => KeyCode::Left,
            code => code,
        };
        Key::new(code, key.mods)
    };
    match step {
        Step::Drag(from, to) => Step::Drag(point(from), point(to)),
        Step::Input(input) => Step::Input(match input {
            Input::Key(pressed) => Input::Key(key(pressed)),
            Input::KeyReleased(released) => Input::KeyReleased(key(released)),
            Input::PointerButton(button) => Input::PointerButton(ButtonInput {
                position: point(button.position),
                ..button
            }),
            Input::PointerMoved(at) => Input::PointerMoved(point(at)),
            Input::TextDropped(text) => Input::TextDropped(TextInput {
                position: text.position.map(point),
                ..text
            }),
            Input::Wheel(wheel) => Input::Wheel(WheelInput {
                delta: match wheel.delta {
                    WheelDelta::Lines(by) => WheelDelta::Lines(Point::new(-by.x, by.y)),
                    WheelDelta::Pixels(by) => WheelDelta::Pixels(Point::new(-by.x, by.y)),
                    delta => delta,
                },
                position: point(wheel.position),
                ..wheel
            }),
            input => input,
        }),
        step => step,
    }
}

/// Everything `window` describes to a screen reader: each node's role, name,
/// value, and place, seen in a mirror if `is_mirrored`, in window `width`
/// wide.
fn described(window: &TreeWindow<Everything>, width: f64, is_mirrored: bool) -> Vec<String> {
    let tree = access_tree(window.frame(), "random");
    let place = |bounds: accesskit::Rect| {
        let (from, to) = match is_mirrored {
            true => (width - bounds.x1, width - bounds.x0),
            false => (bounds.x0, bounds.x1),
        };
        // To half a pixel, as rounding may go the other way, off the halves
        // that places often fall on.
        [from, to, bounds.y0, bounds.y1].map(|edge| ((edge + 0.1) * 2.0).round() / 2.0)
    };
    let nodes = tree.nodes.iter().map(|(id, node)| {
        format!(
            "{id:?} {:?} {:?} {:?} {:?} {}",
            node.role(),
            node.label(),
            node.value(),
            node.bounds().map(place),
            tree.focus == *id,
        )
    });
    nodes.collect()
}

/// Whether `range` is on characters of `text`.
fn is_on_characters(text: &str, range: &Range<usize>) -> bool {
    range.start <= range.end
        && text.is_char_boundary(range.start)
        && text.is_char_boundary(range.end)
}

/// How to try `count` times, or as often as `PROPTEST_CASES` says.
fn tries(count: u32) -> ProptestConfig {
    let file = FileFailurePersistence::Direct(REGRESSIONS);
    ProptestConfig {
        cases: match env::var_os("PROPTEST_CASES") {
            Some(_) => ProptestConfig::default().cases,
            None => count,
        },
        failure_persistence: Some(Box::new(file)),
        ..ProptestConfig::default()
    }
}

/// A window to try one widget in, which takes every key there is.
fn window() -> TestWindow {
    let mut window = TestWindow::new(400, 300);
    window.set_key_scheme(KeyScheme::VIM_AND_EMACS);
    window
}

/// `widget` drawn in `window`, with what `describe` tells a screen reader of
/// it checked as a platform's adapter does.
fn draw<W: Widget>(
    window: &TestWindow,
    widget: &mut W,
    describe: impl FnOnce(&W, &mut misty::Frame),
) {
    let mut frame = window.frame();
    let area = Rect::new(4.0, 4.0, 220.0, 120.0);
    widget.draw(&mut frame, area, &Theme::dark());
    describe(widget, &mut frame);
    Tree::new(access_tree(&frame, "random"), true);
}

// ========================================================================
// Tests
// ========================================================================

proptest! {
    #![proptest_config(tries(WINDOW_TRIES))]

    #[test]
    fn test_no_input_breaks_a_window_of_every_control(
        steps in prop::collection::vec(any_step(), 1..STEPS),
        direction in prop_oneof![
            Just(LayoutDirection::LeftToRight),
            Just(LayoutDirection::RightToLeft),
        ],
    ) {
        let app = Everything::new().laid_out(direction);
        let mut window = TreeWindow::new(app, "random", SIZE.0, SIZE.1);
        // Kept over the steps, as an adapter keeps its own.
        let mut read = Tree::new(access_tree(window.frame(), "random"), true);
        for step in steps {
            take(&mut window, step);
            let tree = access_tree(window.frame(), "random");
            let mut ids: Vec<_> = tree.nodes.iter().map(|(id, _)| *id).collect();
            let count = ids.len();
            ids.sort_unstable();
            ids.dedup();
            prop_assert_eq!(ids.len(), count, "each node once");
            read.update_and_process_changes(tree, &mut NoChanges);
        }
    }

    #[test]
    fn test_a_window_from_right_to_left_is_the_mirror_image(
        steps in prop::collection::vec(any_step(), 1..STEPS),
    ) {
        let open = |direction| {
            let app = Everything {
                is_texted: false,
                ..Everything::new().laid_out(direction)
            };
            let mut window = TreeWindow::new(app, "random", SIZE.0, SIZE.1);
            // A glide would be caught at another moment in each.
            window.window().set_reduced_motion(true);
            window
        };
        let mut from_left = open(LayoutDirection::LeftToRight);
        let mut from_right = open(LayoutDirection::RightToLeft);
        let mut width = SIZE.0 as f32;
        for step in steps {
            take(&mut from_right, mirrored(step.clone(), width));
            if let Step::Resize(to, _) = step {
                width = to as f32;
            }
            take(&mut from_left, step);
            prop_assert_eq!(
                described(&from_left, width.into(), false),
                described(&from_right, width.into(), true)
            );
        }
    }
}

proptest! {
    #![proptest_config(tries(TEXT_TRIES))]

    #[test]
    fn test_a_text_area_keeps_its_caret_on_a_character_and_undoes_everything(
        start in HARD,
        inputs in prop::collection::vec(any_input(), 1..STEPS),
        monospace: bool,
    ) {
        let mut window = window();
        let mut area = TextArea::with_text(&start);
        if monospace {
            area = area.with_monospace_font();
        }
        area.set_focused(true);
        let start = area.text().to_owned();
        for input in inputs {
            draw(&window, &mut area, |area, frame| area.access(frame, ID));
            window.feed(&mut area, &input);
            if let Some(selection) = area.selection() {
                prop_assert!(is_on_characters(area.text(), &selection));
            }
        }
        window.feed(&mut area, &Input::Ime(ImeInput::Disabled));
        let undo = Input::Key(Key::new(KeyCode::Char('z'), Mods::PRIMARY));
        loop {
            let before = area.text().to_owned();
            window.feed(&mut area, &undo);
            if area.text() == before {
                break;
            }
        }
        prop_assert_eq!(area.text(), start);
    }

    #[test]
    fn test_a_text_field_keeps_its_caret_on_a_character_and_to_one_line(
        start in HARD,
        inputs in prop::collection::vec(any_input(), 1..STEPS),
        masked: bool,
    ) {
        let mut window = window();
        let mut field = TextField::with_text(&start).with_frame();
        field.set_masked(masked);
        field.set_focused(true);
        for input in inputs {
            draw(&window, &mut field, |field, frame| field.access(frame, ID));
            window.feed(&mut field, &input);
            prop_assert!(field.text().is_char_boundary(field.caret()));
            prop_assert!(!field.text().contains('\n'));
        }
    }

    #[test]
    fn test_edited_code_is_what_the_same_text_opened_afresh_is(
        start in HARD,
        inputs in prop::collection::vec(any_input(), 1..STEPS),
        wrap: bool,
    ) {
        let mut window = window();
        let mut code = CodeView::new(start);
        code.set_editable(true);
        code.set_wrap(wrap);
        code.set_find("a", FindCase::Insensitive);
        code.set_focused(true);
        for input in inputs {
            draw(&window, &mut code, |code, frame| code.access(frame, ID));
            window.feed(&mut code, &input);
            prop_assert!(code.text().is_char_boundary(code.cursor()));
            let mut fresh = CodeView::new(code.text());
            fresh.set_find("a", FindCase::Insensitive);
            prop_assert_eq!(code.line_count(), fresh.line_count());
            prop_assert_eq!(code.match_count(), fresh.match_count());
            prop_assert_eq!(code.line_of(code.cursor()), fresh.line_of(code.cursor()));
        }
    }

    #[test]
    fn test_a_key_reads_back_as_it_is_written(key in any_key()) {
        // A character says its own Shift.
        let written = key.to_string();
        let read = parse_key(&written);
        prop_assert_eq!(read.as_ref().map(ToString::to_string).ok(), Some(written));
    }

    #[test]
    fn test_no_text_breaks_what_reads_it(
        text in "\\PC{0,60}",
        marked in "([-*#>`|_~\\[\\]()!:0-9. \n]|a|é){0,60}",
        tagged in "(<|>|/|=|\"|&|;|b|table|tr|td|ul|li|pre|a href| |\n|x){0,40}",
        keyed in "(<|>|-|C|S|cr|space|f1| |x|é){0,12}",
    ) {
        for text in [&text, &marked, &tagged, &keyed] {
            let _ = parse_key(text);
            let _ = parse_key_sequence(text);
            let _ = Theme::from_kdl(text);
            Document::from_markdown(text, |_| None);
            Document::from_html(text, &mut HtmlOptions::default());
        }
    }
}

/// Hears nothing of what changed in a tree: that it changes is enough.
struct NoChanges;

impl accesskit_consumer::TreeChangeHandler for NoChanges {
    fn node_added(&mut self, _: &accesskit_consumer::NodeRef<'_>) {}

    fn node_updated(
        &mut self,
        _: &accesskit_consumer::NodeRef<'_>,
        _: &accesskit_consumer::NodeRef<'_>,
    ) {
    }

    fn focus_moved(
        &mut self,
        _: Option<&accesskit_consumer::NodeRef<'_>>,
        _: Option<&accesskit_consumer::NodeRef<'_>>,
    ) {
    }

    fn node_removed(&mut self, _: &accesskit_consumer::NodeRef<'_>) {}
}
