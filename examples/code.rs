//! Code read and edited: this example's own source in a `CodeView` (syntax
//! colors with the `highlight` feature on), above a `HexView` of the same
//! bytes.
//!
//! Keys: Tab moves the keyboard between the two views, `w` turns soft wrap
//! on and off, `f` searches the source as you type, and after Enter
//! `n` and `N` step through the matches, `e` edits the source (nothing is saved) until Esc,
//! `t` switches between the dark and the light theme,
//! and Esc or the window's close button quits. In the views: Shift and the
//! arrows select, Ctrl+C copies (Ctrl+Shift+C copies the hex view's
//! selection as text), the wheel scrolls, and the pointer selects.
//!
//! ```sh
//! cargo run -p misty --example code --features highlight
//! ```

use std::time::Instant;

#[cfg(feature = "highlight")]
use misty::widgets::Highlighter;
use misty::widgets::{CodeView, CodeViewResponse, FindCard, FindCardResponse, GutterMark, HexView};
use misty::{
    AppContext, Application, Error, EventCx, Frame, Icon, ImeFocus, Input, Key, KeyCode, Mods,
    Rect, Rgba, Theme, ThemeToken, Widget, WindowId, WindowOptions,
};

// ========================================================================
// Constants
// ========================================================================

/// The window title.
const TITLE: &str = "misty code";

/// What the views show: this file.
const SOURCE: &str = include_str!("code.rs");

/// The language of `SOURCE`, for the highlighter.
#[cfg(feature = "highlight")]
const LANGUAGE: &str = "rs";

/// The share of the window's height the code view takes.
const CODE_SHARE: f32 = 0.65;

// ========================================================================
// Data Structures
// ========================================================================

/// The demo: the two views, which of them has the keyboard, and the theme.
struct Demo {
    /// The source.
    code: CodeView,
    /// Whether the code view has the keyboard, rather than the hex view.
    code_focused: bool,
    /// Whether the source is being edited, taking every key.
    editing: bool,
    /// The card a search of the source is typed on.
    find: FindCard,
    /// The bytes of the source.
    hex: HexView,
    /// Colors the source.
    #[cfg(feature = "highlight")]
    highlighter: Highlighter,
    /// Keeps the input method at the cursor while editing.
    ime: ImeFocus,
    /// The colors everything is drawn in.
    theme: Theme,
    /// The one window, once open.
    window: Option<WindowId>,
    /// Whether soft wrap is on.
    wrap: bool,
}

// ========================================================================
// Demo Implementations
// ========================================================================

impl Demo {
    /// The demo with the code view focused.
    fn new() -> Self {
        let mut code = CodeView::new(SOURCE);
        #[cfg(feature = "highlight")]
        let highlighter = Highlighter::new();
        #[cfg(feature = "highlight")]
        code.set_highlights(highlighter.highlight(SOURCE, LANGUAGE));
        let mark = GutterMark {
            color: ThemeToken::Accent,
            icon: Icon::BookmarkFilled.into(),
        };
        code.set_marks([(0, mark)]);
        code.set_focused(true);
        Self {
            code,
            code_focused: true,
            editing: false,
            find: FindCard::new("/").with_monospace_font(),
            hex: HexView::new(),
            #[cfg(feature = "highlight")]
            highlighter,
            ime: ImeFocus::new(),
            theme: Theme::dark(),
            window: None,
            wrap: false,
        }
    }

    /// Gives the keyboard to the code view (`true`) or the hex view.
    fn focus_code(&mut self, code: bool) {
        self.code_focused = code;
        self.code.set_focused(code);
        self.hex.lend(SOURCE.as_bytes()).set_focused(!code);
    }

    /// Starts editing the source (`true`), or stops.
    fn edit(&mut self, editing: bool) {
        self.editing = editing;
        self.code.set_editable(editing);
        self.focus_code(true);
    }

    /// Hands `input` to the find card: whether it was its.
    fn find_with(&mut self, input: &Input, cx: &mut EventCx<'_>) -> bool {
        match self.find.handle(input, cx) {
            FindCardResponse::Ignored => {
                // A press elsewhere ends the typing and does what it does.
                if matches!(input, Input::PointerButton(button) if button.pressed) {
                    self.find.submit();
                }
                return false;
            }
            FindCardResponse::Cancelled => self.code.set_find("", self.find.case()),
            FindCardResponse::CaseChanged(_) | FindCardResponse::Changed => {
                self.code.set_find(self.find.query(), self.find.case());
            }
            _ => {}
        }
        self.count_matches();
        true
    }

    /// Has the find card say which match is the current one.
    fn count_matches(&mut self) {
        let count = self
            .code
            .current_match()
            .map(|current| format!("{} of {}", current + 1, self.code.match_count()));
        self.find.set_count(count.as_deref());
    }

    /// Hands `input` to the source while it is edited: whether it was its.
    fn edit_with(&mut self, input: &Input, cx: &mut EventCx<'_>) -> bool {
        match self.code.handle(input, cx) {
            CodeViewResponse::Edited => {
                #[cfg(feature = "highlight")]
                self.code
                    .set_highlights(self.highlighter.highlight(self.code.text(), LANGUAGE));
                true
            }
            CodeViewResponse::Ignored => false,
            _ => true,
        }
    }

    /// The areas of the code view and the hex view in `bounds`.
    fn areas(bounds: Rect) -> (Rect, Rect) {
        let split = (bounds.height * CODE_SHARE).round();
        (
            Rect::new(bounds.x, bounds.y, bounds.width, split),
            Rect::new(
                bounds.x,
                bounds.y + split,
                bounds.width,
                bounds.height - split,
            ),
        )
    }
}

impl Application for Demo {
    type Message = ();

    fn input(&mut self, cx: &mut AppContext<'_, ()>, window: WindowId, input: &Input) {
        let key = |code| Input::Key(Key::new(code, Mods::NONE));
        let shifted = |code| Input::Key(Key::new(code, Mods::SHIFT));
        match input {
            Input::CloseRequested => return cx.exit(),
            _ if self.find_with(input, &mut cx.event_cx(window)) => {}
            Input::Key(_) | Input::Ime(_) if self.editing => {
                if !self.edit_with(input, &mut cx.event_cx(window)) && *input == key(KeyCode::Esc) {
                    self.edit(false);
                }
            }
            input if *input == key(KeyCode::Char('e')) => self.edit(true),
            input if *input == key(KeyCode::Esc) && self.find.is_open() => {
                self.find.close();
                self.code.set_find("", self.find.case());
            }
            input if *input == key(KeyCode::Esc) => return cx.exit(),
            input if *input == key(KeyCode::Tab) => self.focus_code(!self.code_focused),
            input if *input == key(KeyCode::Char('w')) => {
                self.wrap = !self.wrap;
                self.code.set_wrap(self.wrap);
            }
            input if *input == key(KeyCode::Char('f')) => self.find.open(),
            input if *input == key(KeyCode::Char('n')) => {
                self.code.next_match();
                self.count_matches();
            }
            input if *input == shifted(KeyCode::Char('N')) => {
                self.code.previous_match();
                self.count_matches();
            }
            input if *input == key(KeyCode::Char('t')) => {
                self.theme = match self.theme == Theme::dark() {
                    true => Theme::light(),
                    false => Theme::dark(),
                };
            }
            input => {
                let mut event = cx.event_cx(window);
                let pointer = input.key().is_none();
                if self.code_focused || pointer {
                    self.code.handle(input, &mut event);
                }
                if !self.code_focused || pointer {
                    self.hex.lend(SOURCE.as_bytes()).handle(input, &mut event);
                }
            }
        }
        cx.event_cx(window).request_redraw();
    }

    fn init(&mut self, _cx: &mut AppContext<'_, ()>, window: WindowId) {
        self.window = Some(window);
    }

    fn about_to_wait(&mut self, cx: &mut AppContext<'_, ()>) -> Option<Instant> {
        let window = self.window?;
        let mut window_cx = cx.event_cx(window);
        let caret = self.find.cursor_area().or_else(|| self.code.cursor_area());
        self.ime.follow(&mut window_cx, caret);
        let find = self.find.about_to_wait(&mut window_cx);
        let code = self.code.about_to_wait(&mut window_cx);
        let hex = self
            .hex
            .lend(SOURCE.as_bytes())
            .about_to_wait(&mut window_cx);
        code.into_iter().chain(hex).chain(find).min()
    }

    fn render(&mut self, _window: WindowId, frame: &mut Frame) {
        frame.clear(Rgba::from(self.theme.background));
        let (code, hex) = Self::areas(frame.bounds());
        self.code.draw(frame, code, &self.theme);
        self.find.draw(frame, code, &self.theme);
        self.hex
            .lend(SOURCE.as_bytes())
            .draw(frame, hex, &self.theme);
    }
}

// ========================================================================
// Functions
// ========================================================================

fn main() -> Result<(), Error> {
    misty::run(Demo::new(), WindowOptions::new(TITLE))
}
