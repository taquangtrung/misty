//! A window that says on standard output what it hears, for CI to press,
//! type, and click at on real desktops (Windows, macOS, X11, and Wayland),
//! where the scripts beside this file check the lines. Passing `frameless`
//! opens it without the system's frame, see-through, with round corners, and
//! sized by its edges.
//!
//! F1 maximizes it, F2 fills the screen, F3 opens a second window, and a
//! right press opens a menu taller than the window. F4 opens a modal window
//! of one size, F5 makes the window larger, F6 has the user resize it no
//! more, F7 asks for the user's attention once the window next loses the
//! keyboard, F8 keeps the screen awake, F9 keeps the window above others, and
//! F10 lists the displays and says where the window buttons go; F6, F8, and F9 undo it the next time. F11 copies an
//! image, F12 cuts a file, and Page Down says what is on the clipboard. Where a
//! press on its lower half is held, it moves the window, or, once after Page
//! Up, drags an image. The menu bar, where the system
//! has one, has a Probe menu whose command says that it ran.
//!
//! ```sh
//! MISTY_WINDOW=own cargo run -p misty --example window_probe
//! ```

use std::env;
use std::fs;
use std::io::{self, Write};
use std::time::Instant;

use misty::widgets::{
    Command, CommandRegistry, Menu, MenuEntry, MenuItem, MenuResponse, MenuSlot, PopupSide,
    TextField, WindowButtons,
};
use misty::{
    AppContext, Application, BarMenu, ClipboardKind, Decorations, Error, FileOperation, FocusId,
    Frame, Image, ImeFocus, Input, KeyCode, Mods, Point, PointerButton, Position, Rect, ResizeEdge,
    Rgba, Size, StyledText, Theme, ThemeToken, Widget, WindowId, WindowLevel, WindowOptions,
};

// ========================================================================
// Constants
// ========================================================================

/// The argument that opens the window without the system's frame.
const FRAMELESS: &str = "frameless";

/// The window's title, which the scripts find it by.
const TITLE: &str = "misty probe";

/// The window's size and place at start, in logical pixels.
const SIZE: Size = Size::new(360, 200);
const POSITION: Position = Position::new(120, 120);

/// The size F5 gives the window, and that of the modal one.
const LARGER_SIZE: Size = Size::new(420, 260);
const MODAL_SIZE: Size = Size::new(220, 90);

/// The size of the image it copies and drags, whose pixels are noise so that
/// it is large as a file too, and the file it cuts, in the folder for such.
const IMAGE_SIDE: u32 = 300;
const CUT_FILE: &str = "cut me";

/// How many items the menu has, more than the window is tall.
const MENU_ITEMS: usize = 14;

/// What the menu bar offers.
const COMMANDS: &[Command] = &[Command::new("probe.greet", "Greet", "Probe").with_keys(&["s-j"])];

/// Where the text field is.
const FIELD: Rect = Rect::new(20.0, 20.0, 320.0, 28.0);

/// Where the line under it starts.
const LINE: Point = Point::new(20.0, 64.0);

/// The accessibility id of the field.
const FIELD_ID: FocusId = FocusId::new("field");

// ========================================================================
// Data Structures
// ========================================================================

/// A field, a menu, and a line saying how often the window was drawn.
struct Probe {
    /// The window as last drawn, whose edges size it.
    area: Rect,
    commands: CommandRegistry,
    field: TextField,
    frames: usize,
    ime: ImeFocus,
    /// Whether the next press drags an image.
    drags_image: bool,
    is_awake: bool,
    is_fixed: bool,
    is_frameless: bool,
    is_on_top: bool,
    menu: Menu<usize>,
    scale_factor: f64,
    theme: Theme,
    /// Whether to ask for attention once the keyboard is gone.
    wants_attention: bool,
    window: Option<WindowId>,
}

// ========================================================================
// Probe Implementations
// ========================================================================

impl Probe {
    fn new(is_frameless: bool) -> Self {
        let item = |n| MenuEntry::Item(MenuItem::new(n, format!("Item {n}")));
        let mut field = TextField::new().with_frame();
        field.set_focused(true);
        Self {
            area: Rect::default(),
            commands: CommandRegistry::new(COMMANDS).expect("valid commands"),
            field,
            frames: 0,
            ime: ImeFocus::new(),
            drags_image: false,
            is_awake: false,
            is_fixed: false,
            is_frameless,
            is_on_top: false,
            menu: Menu::new((0..MENU_ITEMS).map(item).collect()),
            scale_factor: 1.0,
            theme: Theme::dark(),
            wants_attention: false,
            window: None,
        }
    }

    /// Does what the function keys and presses ask, and says whether that
    /// was all of `input`.
    fn follow_command(
        &mut self,
        cx: &mut AppContext<'_, ()>,
        window: WindowId,
        input: &Input,
    ) -> bool {
        if let Input::PointerButton(press) = input
            && press.pressed
        {
            let at = press.position;
            if press.button == PointerButton::Right {
                self.menu
                    .open(Rect::new(at.x, at.y, 0.0, 0.0), PopupSide::Below);
                return true;
            }
            if self.is_frameless
                && let Some(edge) = ResizeEdge::at(at, self.area, self.scale_factor)
            {
                cx.event_cx(window).drag_resize_window(edge);
                return true;
            }
            if std::mem::take(&mut self.drags_image) {
                let dragged = cx
                    .event_cx(window)
                    .drag_image(&noise(), "noise", &self.theme);
                say(&format!("drags an image: {dragged}"));
                return true;
            }
            if at.y > SIZE.height as f32 / 2.0 {
                cx.event_cx(window).drag_window();
                return true;
            }
        }
        let key = input.key();
        // Alt+F4 is the desktop's, to close the window.
        if key.is_some_and(|key| key.code == KeyCode::F(4) && key.mods == Mods::ALT) {
            return false;
        }
        match key.map(|key| key.code) {
            Some(KeyCode::F(1)) => cx.event_cx(window).toggle_maximize(),
            Some(KeyCode::F(2)) => cx.event_cx(window).toggle_fullscreen(),
            Some(KeyCode::F(3)) => {
                open(
                    cx,
                    WindowOptions::new("misty second").with_size(Size::new(200, 100)),
                );
            }
            Some(KeyCode::F(4)) => {
                let options = WindowOptions::new("misty modal")
                    .with_modal_parent(window)
                    .with_resizable(false)
                    .with_size(MODAL_SIZE);
                open(cx, options);
            }
            Some(KeyCode::F(5)) => cx.event_cx(window).resize_window(LARGER_SIZE),
            Some(KeyCode::F(6)) => {
                self.is_fixed = !self.is_fixed;
                cx.event_cx(window).set_resizable(!self.is_fixed);
            }
            Some(KeyCode::F(7)) => self.wants_attention = true,
            Some(KeyCode::F(8)) => {
                self.is_awake = !self.is_awake;
                cx.event_cx(window).keep_awake(self.is_awake);
            }
            Some(KeyCode::F(9)) => {
                self.is_on_top = !self.is_on_top;
                cx.event_cx(window).set_level(match self.is_on_top {
                    true => WindowLevel::AlwaysOnTop,
                    false => WindowLevel::Normal,
                });
            }
            Some(KeyCode::F(10)) => {
                say(&format!("window buttons {:?}", WindowButtons::system()));
                for display in cx.event_cx(window).displays() {
                    say(&format!(
                        "display {}x{} at {},{} scaled {}",
                        display.size.width,
                        display.size.height,
                        display.position.x,
                        display.position.y,
                        display.scale_factor
                    ));
                }
            }
            Some(KeyCode::F(11)) => {
                let copied = cx.clipboard().write_image(&noise());
                say(&format!("copied an image: {copied:?}"));
            }
            Some(KeyCode::F(12)) => {
                let file = env::temp_dir().join(CUT_FILE);
                // Windows and macOS take only files that are there.
                if let Err(error) = fs::write(&file, CUT_FILE) {
                    say(&format!("error {error}"));
                }
                let files = [file];
                let cut = cx.clipboard().set_files(&files, FileOperation::Cut);
                say(&format!("cut a file: {cut:?}"));
            }
            Some(KeyCode::PageDown) => {
                let clipboard = cx.clipboard();
                if let Some(image) = clipboard.read_image() {
                    say(&format!(
                        "clipboard image {}x{}",
                        image.width(),
                        image.height()
                    ));
                } else if let Some((files, operation)) = clipboard.files() {
                    say(&format!("clipboard files {files:?} {operation:?}"));
                } else {
                    let text = clipboard.read_text(ClipboardKind::Clipboard);
                    say(&format!("clipboard text {text:?}"));
                }
            }
            Some(KeyCode::PageUp) => self.drags_image = true,
            _ => return false,
        }
        true
    }
}

impl Application for Probe {
    type Message = ();

    fn init(&mut self, cx: &mut AppContext<'_, ()>, window: WindowId) {
        self.window.get_or_insert(window);
        say(&format!("opened {:?}", cx.event_cx(window).geometry()));
    }

    fn input(&mut self, cx: &mut AppContext<'_, ()>, window: WindowId, input: &Input) {
        say(&format!("input {input:?}"));
        cx.event_cx(window).request_redraw();
        if self.window != Some(window) {
            if *input == Input::CloseRequested {
                say("closed another");
                cx.close_window(window);
            }
            return;
        }
        if *input == Input::CloseRequested {
            say("asked to close");
            cx.exit();
            return;
        }
        if *input == Input::FocusLost && std::mem::take(&mut self.wants_attention) {
            cx.event_cx(window).request_attention();
        }
        if self.menu.is_open() {
            match self.menu.handle(input, &mut cx.event_cx(window)) {
                MenuResponse::Activated(item) => say(&format!("chose {item}")),
                MenuResponse::Closed => say("menu closed"),
                _ => {}
            }
            return;
        }
        if self.follow_command(cx, window, input) {
            return;
        }
        let before = self.field.text().to_owned();
        self.field.handle(input, &mut cx.event_cx(window));
        if self.field.text() != before {
            say(&format!("text {}", self.field.text()));
        }
    }

    fn menu_bar(&self) -> Vec<BarMenu> {
        let menus: [(&str, &[MenuSlot]); 1] = [("Probe", &[MenuSlot::Command("probe.greet")])];
        self.commands.menu_bar(&menus).expect("known ids")
    }

    fn menu_command(&mut self, _cx: &mut AppContext<'_, ()>, id: &'static str) {
        say(&format!("command {id}"));
    }

    fn about_to_wait(&mut self, cx: &mut AppContext<'_, ()>) -> Option<Instant> {
        let window = self.window?;
        let caret = self.field.cursor_area();
        self.ime.follow(&mut cx.event_cx(window), caret);
        None
    }

    fn session_ending(&mut self, _: &mut AppContext<'_, ()>) {
        say("the session ends");
    }

    fn render(&mut self, window: WindowId, frame: &mut Frame) {
        let area = frame.bounds();
        self.frames += 1;
        say(&format!(
            "drawn {}x{} at {}",
            area.width,
            area.height,
            frame.scale_factor()
        ));
        let background = Rgba::from(self.theme.background);
        frame.clear(match self.is_frameless {
            true => Rgba {
                a: 0xc0,
                ..background
            },
            false => background,
        });
        if self.window != Some(window) {
            return;
        }
        self.area = area;
        self.scale_factor = frame.scale_factor();
        self.field.draw(frame, FIELD, &self.theme);
        self.field.access(frame, FIELD_ID);
        let line = StyledText::plain(
            format!("frame {} of {}x{}", self.frames, area.width, area.height),
            ThemeToken::Accent.into(),
        );
        frame.draw_text(&line, LINE, area, &self.theme);
        self.menu.draw(frame, area, &self.theme);
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Opens a window with `options`, or says why not.
fn open(cx: &mut AppContext<'_, ()>, options: WindowOptions) {
    if let Err(error) = cx.open_window(options) {
        say(&format!("error {error}"));
    }
}

/// An image of random dots.
fn noise() -> Image {
    let mut dots = 1_u32;
    let pixels = (0..IMAGE_SIDE * IMAGE_SIDE).flat_map(|_| {
        // Xorshift: any sequence that does not compress will do.
        dots ^= dots << 13;
        dots ^= dots >> 17;
        dots ^= dots << 5;
        let [red, green, blue, _] = dots.to_ne_bytes();
        [red, green, blue, u8::MAX]
    });
    Image::from_rgba(IMAGE_SIDE, IMAGE_SIDE, pixels.collect()).expect("as many as it has")
}

/// Prints `line` at once, also into a file.
fn say(line: &str) {
    let mut out = io::stdout().lock();
    // Nobody is left to tell when the output is closed.
    let _ = writeln!(out, "{line}").and_then(|()| out.flush());
}

fn main() -> Result<(), Error> {
    let is_frameless = env::args().any(|arg| arg == FRAMELESS);
    let mut options = WindowOptions::new(TITLE)
        .with_size(SIZE)
        .with_position(POSITION);
    if is_frameless {
        options = options
            .with_decorations(Decorations::Frameless)
            .with_rounded_corners(12)
            .with_transparent(true);
    }
    misty::run(Probe::new(is_frameless), options)?;
    say("ended");
    Ok(())
}
