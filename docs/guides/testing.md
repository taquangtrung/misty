# Testing an app

With the `testing` feature an app runs in a window that needs no display and no GPU. A test presses keys, clicks, and reads back the app's state, the text on screen, and what a screen reader would hear. Add the feature for tests only:

```toml
[dev-dependencies]
misty = { version = "0.0", features = ["testing"] }
```

The examples below share this small app. Each would be the body of a `#[test]` function in yours.

```rust
use misty::accesskit::Role;
use misty::testing::{TreeWindow, unnamed_controls};
use misty::view::{button, column, field, form, text, text_field};
use misty::{App, AppCx, Element, Key, KeyCode, Theme, WindowId};

struct Todo {
    draft: String,
    items: Vec<String>,
    theme: Theme,
}

impl Todo {
    fn new() -> Self {
        Self { draft: String::new(), items: Vec::new(), theme: Theme::dark() }
    }

    fn add(&mut self) {
        self.items.push(std::mem::take(&mut self.draft));
    }
}

impl App for Todo {
    fn view(&self, _window: WindowId) -> Element<'_, Self> {
        column([
            form([field(
                "New item",
                text_field(&self.draft).on_change(|app: &mut Self, typed| app.draft = typed),
            )]),
            button("Add").on_click(Self::add).into(),
            column(self.items.iter().map(|item| text(item.as_str()).into())),
        ])
    }

    fn key(&mut self, key: Key, cx: &mut AppCx<'_>) -> bool {
        let quits = key.code == KeyCode::Esc;
        if quits {
            cx.exit();
        }
        quits
    }

    fn theme(&self) -> &Theme {
        &self.theme
    }
}

// Act as the user does, then look at the app and at the screen.
let mut window = TreeWindow::new(Todo::new(), "Todo", 400, 300);
window.click(Role::TextInput, "New item");
window.type_text("Buy bread");
window.click(Role::Button, "Add");
assert_eq!(window.app().items, ["Buy bread"]);
assert!(window.drawn_text().iter().any(|line| line == "Buy bread"));

// Keys are written in misty's notation.
window.press("<esc>");
assert!(window.is_closed());

// Checks worth having for every page of an app.
let mut window = TreeWindow::new(Todo::new(), "Todo", 400, 300);
assert!(unnamed_controls(window.frame()).is_empty());
assert!(window.unlit_controls().is_empty());
```

## Find things as a screen reader does

`click`, `find`, and `center` take a role and a name. A test written this way does not break when the layout changes, and it proves that the control has a name for people who cannot see it. When nothing matches, the failure lists everything the window does describe. `ui_text` gives the same list, which makes a good snapshot: it changes when the interface does, not when a color does.

## Reach what is hard to reach by hand

| To test | Use |
| --- | --- |
| A change from elsewhere in the app | `update` |
| Results from other threads | `deliver`, which runs those that arrived |
| Timers and animations | `advance`, which moves the test's clock without sleeping |
| Another window size | `resize` |
| An app with several windows | `windows` and `switch_to` |
| Dragging | `drag` |
| A screen reader's action | `act` |

[Work in the background](background-work.md) has a test of a job and one of a timer.

## Test one widget

A widget needs no app around it. `TestWindow` hands it inputs and a frame to draw on:

```rust
use misty::testing::{TestWindow, drawn_text};
use misty::widgets::TextField;
use misty::{Input, Key, KeyCode, Mods, Rect, Theme, Widget};

let mut window = TestWindow::new(400, 100);
let mut field = TextField::new();
field.set_focused(true);
window.feed(&mut field, &Input::Key(Key::new(KeyCode::Char('a'), Mods::NONE)));
assert_eq!(field.text(), "a");

let mut frame = window.frame();
field.draw(&mut frame, Rect::new(0.0, 0.0, 400.0, 40.0), &Theme::dark());
assert_eq!(drawn_text(&frame), ["a"]);
```

`TestWindow::render` also draws the frame to pixels, on machines that have a GPU or a software one; it returns `None` where there is neither, so the test can skip.
