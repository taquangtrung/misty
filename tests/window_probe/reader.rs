//! A window with a little of everything a screen reader reads, for
//! `drive_reader.sh` beside this file to move about in while Orca listens: a
//! table, a button, a checkbox, and a text field, over a status bar.
//!
//! F1 says something on the status bar, F2 shows a toast, and the button
//! says on standard output that it was pressed.
//!
//! ```sh
//! cargo run -p misty --example window_probe_reader
//! ```

use std::borrow::Cow;

use misty::view::{button, checkbox, column, field, form, status_bar, table, text_field, toasts};
use misty::widgets::{StatusLine, TableColumn, TableSource};
use misty::{
    App, AppCx, Element, Error, Key, KeyCode, Notice, Notifier, Position, Size, StyledText, Theme,
    ThemeToken, WindowId, WindowOptions,
};

// ========================================================================
// Constants
// ========================================================================

/// The window's title, which the script finds it by.
const TITLE: &str = "misty reader";

/// The window's size and place at start, in logical pixels.
const SIZE: Size = Size::new(480, 360);
const POSITION: Position = Position::new(120, 120);

/// The table's rows: names and sizes.
const FILES: [[&str; 2]; 3] = [
    ["apple.txt", "2 KB"],
    ["banana.png", "40 KB"],
    ["quince.pdf", "9 MB"],
];

// ========================================================================
// Data Structures
// ========================================================================

/// The table's rows.
struct Files;

/// What the window shows.
struct Reader {
    columns: Vec<TableColumn>,
    cursor: usize,
    is_shared: bool,
    name: String,
    notifier: Notifier,
    theme: Theme,
}

// ========================================================================
// Files Implementations
// ========================================================================

impl TableSource for Files {
    fn row_count(&self) -> usize {
        FILES.len()
    }

    fn cell_text(&self, row: usize, column: usize) -> Cow<'_, str> {
        Cow::Borrowed(FILES[row][column])
    }
}

// ========================================================================
// Reader Implementations
// ========================================================================

impl Reader {
    fn new() -> Self {
        Self {
            columns: vec![
                TableColumn::new("Name", 200.0),
                TableColumn::new("Size", 100.0),
            ],
            cursor: 0,
            is_shared: false,
            name: String::new(),
            notifier: Notifier::new(),
            theme: Theme::dark(),
        }
    }
}

impl App for Reader {
    fn view(&self, _window: WindowId) -> Element<'_, Self> {
        let line = StatusLine::new(StyledText::plain("ready", ThemeToken::Foreground.into()));
        column([
            table(&Files, &self.columns, self.cursor)
                .on_cursor_move(|app: &mut Self, row| app.cursor = row)
                .into(),
            button("Save")
                .on_click(|_: &mut Self| println!("pressed Save"))
                .into(),
            checkbox("Shared", self.is_shared)
                .on_change(|app: &mut Self, is_shared| app.is_shared = is_shared)
                .into(),
            form([field(
                "Owner",
                text_field(&self.name).on_change(|app: &mut Self, name| app.name = name),
            )]),
            status_bar(line).notifier(&self.notifier).into(),
        ])
        .overlay(toasts(&self.notifier, |app: &mut Self| &mut app.notifier))
    }

    fn key(&mut self, key: Key, _cx: &mut AppCx<'_>) -> bool {
        match key.code {
            KeyCode::F(1) => self.notifier.notify(Notice::info("saved quietly")),
            KeyCode::F(2) => self.notifier.notify(Notice::error("disk full")),
            _ => return false,
        }
        true
    }

    fn theme(&self) -> &Theme {
        &self.theme
    }
}

// ========================================================================
// Functions
// ========================================================================

fn main() -> Result<(), Error> {
    let options = WindowOptions::new(TITLE)
        .with_size(SIZE)
        .with_position(POSITION);
    misty::run_app(Reader::new(), options)
}
