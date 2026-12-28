//! [`Input`]: what the user did in a window, as apps and widgets see it.
//! The window runtime reads the window system's events once per window
//! and hands the app one [`Input`] for each that means something: the
//! pointer moving, leaving, pressing a button, or turning the wheel; a key
//! typed; text composed by an input method; the window gaining or losing
//! the keyboard; files dragged in from other apps; the user's appearance
//! settings changing; or a request to close.
//!
//! The runtime keeps what lasts between events, so no widget has to: the
//! pointer's position and the modifiers held ride along with each press
//! and wheel turn, and a key comes as a misty [`Key`] already normalized,
//! with releases, keys an input method is composing with, and presses the
//! window system made up (X11 replays held keys on focus) left out.
//! Positions are in physical pixels from the window's top left corner.
//!
//! Touch comes as the pointer and the wheel, so every widget takes it: a
//! tap is a click, a finger held half a second and lifted a right click, a
//! finger moved the wheel (or a drag, from something there to be dragged,
//! as [`Widget::drags_at`](crate::Widget::drags_at) says, or once held),
//! and two fingers pinched the wheel with Ctrl held (Cmd on macOS).
//!
//! Window-system events with no input meaning (a resize, a scale change,
//! a redraw) are the runtime's: it resizes the surface and redraws.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use super::super::base::appearance::Appearance;
use super::super::base::clock;
use super::super::base::geometry::Point;
use super::super::base::key::{Key, Mods, PhysicalKey};
use super::super::render::image::Image;
use super::super::window::{self, ImeEvent, WindowEvent};
use super::click::ClickCounter;
use super::touch::{Gestures, Touch, TouchPhase};
use super::window_keys;

// ========================================================================
// Constants
// ========================================================================

/// How many lines a notch of the wheel scrolls unless the app says
/// otherwise ([`set_wheel_lines`]).
const DEFAULT_WHEEL_LINES: f32 = 3.0;

/// The fewest and most lines a notch may scroll.
const WHEEL_LINES_RANGE: (f32, f32) = (1.0, 100.0);

/// How many lines a notch of the wheel scrolls, as the bits of an `f32`:
/// one for the whole program, as the desktop's own setting is.
static WHEEL_LINES: AtomicU32 = AtomicU32::new(DEFAULT_WHEEL_LINES.to_bits());

// ========================================================================
// Data Structures
// ========================================================================

/// One thing the user did in a window.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Input {
    /// The user changed their system's appearance settings (light or dark,
    /// the accent color, high contrast, less motion); this is the whole
    /// appearance now. Every open window gets it. Follow it with
    /// [`Appearance::theme`]; widgets follow its less motion on their own
    /// (see [`EventCx::reduced_motion`](crate::EventCx::reduced_motion)).
    AppearanceChanged(Appearance),
    /// The user asked to close the window (its close button, Alt+F4).
    /// Closing is up to the app.
    CloseRequested,
    /// A file dragged in from another app was dropped on the window.
    FileDropped(FileInput),
    /// A file dragged in from another app came over the window; one input
    /// for each file of the drag.
    FileHovered(FileInput),
    /// The files or the text dragged over the window left it, or the drag
    /// was given up.
    FileHoverCancelled,
    /// The window gained the keyboard.
    FocusGained,
    /// The window lost the keyboard; the modifiers count as released.
    FocusLost,
    /// The input method composed or committed text.
    Ime(ImeInput),
    /// A key was pressed, or repeated while held
    /// ([`EventCx::is_key_repeat`](crate::EventCx::is_key_repeat) says
    /// which).
    Key(Key),
    /// A key was let go: its code as it was pressed, with the modifiers
    /// held as it was let go. Only a widget that sends every key on (a
    /// terminal reporting releases to the program in it, a game) wants
    /// these; a keymap leaves them.
    KeyReleased(Key),
    /// A pointer button was pressed or released.
    PointerButton(ButtonInput),
    /// The pointer left the window.
    PointerLeft,
    /// The pointer moved to this position in the window.
    PointerMoved(Point),
    /// An image dragged in from another app, or from this one, was dropped
    /// on the window: a picture itself, where a file of one is
    /// [`Input::FileDropped`]. While it is dragged over the window the
    /// pointer's moves tell where, and
    /// [`EventCx::is_image_dragged_over`](crate::EventCx::is_image_dragged_over)
    /// says that they do. Only where misty opens its windows itself, as for
    /// [`Input::TextDropped`].
    ImageDropped(ImageInput),
    /// Text dragged in from another app, or from this one, was dropped on
    /// the window. While it is dragged over the window the pointer's moves
    /// tell where, and
    /// [`EventCx::is_text_dragged_over`](crate::EventCx::is_text_dragged_over)
    /// says that they do. Only where misty opens its windows itself: on
    /// Linux, and on Windows and macOS with `MISTY_WINDOW=own`.
    TextDropped(TextInput),
    /// The wheel or a touchpad scrolled.
    Wheel(WheelInput),
}

/// A press or release of a pointer button. How many presses of it in a
/// row this one makes (a double or triple click) is read while handling
/// it from [`EventCx::click_count`](crate::EventCx::click_count).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ButtonInput {
    /// Which button went down or up.
    pub button: PointerButton,
    /// The modifiers held.
    pub mods: Mods,
    /// Where the pointer was.
    pub position: Point,
    /// Whether the button went down (`true`) or up.
    pub pressed: bool,
}

/// A file dragged in from another app, and where the pointer was last seen
/// over the window (window systems report no position during such a drag,
/// and none at all when the pointer never moved over the window).
#[derive(Clone, Debug, PartialEq)]
pub struct FileInput {
    /// The file.
    pub path: PathBuf,
    /// Where the pointer was last seen in the window.
    pub position: Option<Point>,
}

/// An image dropped on the window, and where.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageInput {
    /// The image.
    pub image: Image,
    /// Where the pointer was last seen in the window.
    pub position: Option<Point>,
}

/// Text dropped on the window, and where.
#[derive(Clone, Debug, PartialEq)]
pub struct TextInput {
    /// Where the pointer was last seen in the window.
    pub position: Option<Point>,
    /// The text, its lines ended by line feeds.
    pub text: String,
}

/// What the input method did.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ImeInput {
    /// The composition ended in this text, to insert.
    Commit(String),
    /// The input method was turned off.
    Disabled,
    /// The input method was turned on.
    Enabled,
    /// The text being composed changed; empty when the composition was
    /// cleared.
    Preedit(Composition),
}

/// Text an input method is composing, not yet part of the text it goes
/// into.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Composition {
    /// The input method's cursor in `text`, as a byte range, or `None`
    /// when it shows none.
    pub cursor: Option<(usize, usize)>,
    /// The text composed so far, shown at the cursor until committed.
    pub text: String,
}

/// A pointer button.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[non_exhaustive]
pub enum PointerButton {
    /// The back button, on the side of some mice.
    Back,
    /// The forward button, on the side of some mice.
    Forward,
    /// The primary button.
    Left,
    /// The middle button, often the wheel pressed.
    Middle,
    /// Another button, by the window system's number.
    Other(u16),
    /// The secondary button, which opens context menus.
    Right,
}

/// How far a wheel or a touchpad scrolled.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum WheelDelta {
    /// Notches of a wheel, as lines: `x` across, `y` down the page;
    /// positive `y` scrolls toward the top.
    Lines(Point),
    /// Pixels of a touchpad or a smooth wheel, signed as for lines.
    Pixels(Point),
}

/// A turn of the wheel or a touchpad scroll.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WheelInput {
    /// How far.
    pub delta: WheelDelta,
    /// The modifiers held.
    pub mods: Mods,
    /// Where the pointer was.
    pub position: Point,
}

/// Reads one window's events into inputs, keeping what lasts between them:
/// the pointer, the modifiers held, the presses in a row, and whether the
/// input method is composing.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct InputReader {
    /// The presses of one button in a row, for double and triple clicks.
    clicks: ClickCounter,
    /// Whether an input method is composing text, whose keys are its own.
    composing: bool,
    /// Where the pointer was last seen, even after it left, for a release
    /// that ends a drag outside the window.
    last_position: Point,
    /// The fingers on the window.
    gestures: Gestures,
    /// The modifier keys held.
    mods: Mods,
    /// Where the last key pressed or released sits, if misty names the
    /// place.
    physical: Option<PhysicalKey>,
    /// Where the pointer is, while it is over the window.
    pointer: Option<Point>,
    /// Whether the last key pressed is a repeat of a key held down.
    repeat: bool,
    /// Whether an image is dragged over the window.
    image_over: bool,
    /// Whether text is dragged over the window.
    text_over: bool,
}

// ========================================================================
// Input Implementations
// ========================================================================

impl Input {
    /// Where the pointer was for an input about the pointer (a move, a
    /// button, the wheel, a file dragged in), or `None` for any other.
    pub fn position(&self) -> Option<Point> {
        match self {
            Self::FileDropped(file) | Self::FileHovered(file) => file.position,
            Self::ImageDropped(image) => image.position,
            Self::TextDropped(text) => text.position,
            Self::PointerButton(button) => Some(button.position),
            Self::PointerMoved(position) => Some(*position),
            Self::Wheel(wheel) => Some(wheel.position),
            Self::AppearanceChanged(_)
            | Self::CloseRequested
            | Self::FileHoverCancelled
            | Self::FocusGained
            | Self::FocusLost
            | Self::Ime(_)
            | Self::Key(_)
            | Self::KeyReleased(_)
            | Self::PointerLeft => None,
        }
    }

    /// The key, when this is a key press.
    pub fn key(&self) -> Option<Key> {
        match self {
            Self::Key(key) => Some(*key),
            Self::KeyReleased(_)
            | Self::AppearanceChanged(_)
            | Self::CloseRequested
            | Self::FileDropped(_)
            | Self::FileHovered(_)
            | Self::FileHoverCancelled
            | Self::ImageDropped(_)
            | Self::TextDropped(_)
            | Self::FocusGained
            | Self::FocusLost
            | Self::Ime(_)
            | Self::PointerButton(_)
            | Self::PointerLeft
            | Self::PointerMoved(_)
            | Self::Wheel(_) => None,
        }
    }

    /// The press, when this is a press of `button`.
    pub fn press(&self, button: PointerButton) -> Option<&ButtonInput> {
        match self {
            Self::PointerButton(input) if input.pressed && input.button == button => Some(input),
            Self::AppearanceChanged(_)
            | Self::CloseRequested
            | Self::FileDropped(_)
            | Self::FileHovered(_)
            | Self::FileHoverCancelled
            | Self::ImageDropped(_)
            | Self::TextDropped(_)
            | Self::FocusGained
            | Self::FocusLost
            | Self::Ime(_)
            | Self::Key(_)
            | Self::KeyReleased(_)
            | Self::PointerButton(_)
            | Self::PointerLeft
            | Self::PointerMoved(_)
            | Self::Wheel(_) => None,
        }
    }

    /// The release, when this is a release of `button`.
    pub fn release(&self, button: PointerButton) -> Option<&ButtonInput> {
        match self {
            Self::PointerButton(input) if !input.pressed && input.button == button => Some(input),
            Self::AppearanceChanged(_)
            | Self::CloseRequested
            | Self::FileDropped(_)
            | Self::FileHovered(_)
            | Self::FileHoverCancelled
            | Self::ImageDropped(_)
            | Self::TextDropped(_)
            | Self::FocusGained
            | Self::FocusLost
            | Self::Ime(_)
            | Self::Key(_)
            | Self::KeyReleased(_)
            | Self::PointerButton(_)
            | Self::PointerLeft
            | Self::PointerMoved(_)
            | Self::Wheel(_) => None,
        }
    }
}

// ========================================================================
// ButtonInput Implementations
// ========================================================================

impl ButtonInput {
    /// A press of `button` at `position` with no modifiers held.
    pub fn press(button: PointerButton, position: Point) -> Self {
        Self {
            button,
            mods: Mods::NONE,
            position,
            pressed: true,
        }
    }

    /// A release of `button` at `position` with no modifiers held.
    pub fn release(button: PointerButton, position: Point) -> Self {
        Self {
            pressed: false,
            ..Self::press(button, position)
        }
    }

    /// This input with `mods` held.
    pub fn with_mods(self, mods: Mods) -> Self {
        Self { mods, ..self }
    }
}

// ========================================================================
// WheelInput Implementations
// ========================================================================

impl WheelInput {
    /// A scroll by `delta` at `position` with no modifiers held.
    pub fn new(delta: WheelDelta, position: Point) -> Self {
        Self {
            delta,
            mods: Mods::NONE,
            position,
        }
    }

    /// This input with `mods` held.
    pub fn with_mods(self, mods: Mods) -> Self {
        Self { mods, ..self }
    }
}

// ========================================================================
// InputReader Implementations
// ========================================================================

impl InputReader {
    /// Where the pointer is, while it is over the window.
    pub(crate) fn pointer(&self) -> Option<Point> {
        self.pointer
    }

    /// The modifiers held.
    pub(crate) fn mods(&self) -> Mods {
        self.mods
    }

    /// Whether the last key pressed is a repeat of a key held down.
    pub(crate) fn key_repeat(&self) -> bool {
        self.repeat
    }

    /// Whether text is dragged over the window.
    pub(crate) fn is_text_over(&self) -> bool {
        self.text_over
    }

    /// Whether an image is dragged over the window.
    pub(crate) fn is_image_over(&self) -> bool {
        self.image_over
    }

    /// Notes that an image is dragged over the window.
    #[cfg(test)]
    pub(crate) fn note_image_over(&mut self) {
        self.image_over = true;
    }

    /// Notes that text is dragged over the window.
    #[cfg(test)]
    pub(crate) fn note_text_over(&mut self) {
        self.text_over = true;
    }

    /// Where the last key pressed or released sits, if misty names the
    /// place.
    pub(crate) fn physical_key(&self) -> Option<PhysicalKey> {
        self.physical
    }

    /// How many presses in a row the last press made: 1 for a single
    /// press, 2 for a double click, 0 before the first press.
    pub(crate) fn click_count(&self) -> u8 {
        self.clicks.count()
    }

    /// Updates what lasts between events with `input`, an input made
    /// without a window system (by a test) on a display at scale factor 1,
    /// as reading its event would now.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn follow(&mut self, input: &Input) {
        self.follow_at(input, clock::now(), 1.0);
    }

    /// Updates what lasts between events with `input`, which came at `now`
    /// on a display scaled by `scale_factor`.
    pub(crate) fn follow_at(&mut self, input: &Input, now: Instant, scale_factor: f64) {
        match input {
            Input::FocusLost => {
                self.composing = false;
                self.mods = Mods::NONE;
            }
            Input::Ime(ImeInput::Commit(_) | ImeInput::Disabled) => self.composing = false,
            Input::Ime(ImeInput::Preedit(composition)) => {
                self.composing = !composition.text.is_empty();
            }
            Input::PointerButton(button) => {
                self.mods = button.mods;
                if button.pressed {
                    self.clicks
                        .press(button.button, now, button.position, scale_factor);
                }
            }
            Input::Wheel(WheelInput { mods, .. }) => self.mods = *mods,
            Input::PointerLeft => {
                self.pointer = None;
                self.image_over = false;
                self.text_over = false;
            }
            Input::FileHoverCancelled | Input::ImageDropped(_) | Input::TextDropped(_) => {
                self.image_over = false;
                self.text_over = false;
            }
            Input::PointerMoved(position) => {
                self.pointer = Some(*position);
                self.last_position = *position;
            }
            Input::AppearanceChanged(_)
            | Input::CloseRequested
            | Input::FileDropped(_)
            | Input::FileHovered(_)
            | Input::FocusGained
            | Input::Ime(ImeInput::Enabled)
            | Input::Key(_)
            | Input::KeyReleased(_) => {}
        }
    }

    /// The input `event`, on a display scaled by `scale_factor`, means, or
    /// `None` when it means none (a key release, a modifier change, a
    /// resize). What lasts between events is updated either way.
    /// A touch means none here: [`InputReader::read_touch`] reads it.
    pub(crate) fn read(&mut self, event: &WindowEvent, scale_factor: f64) -> Option<Input> {
        // A mouse press or losing the keyboard ends what a finger did: a
        // window moved by its title bar, say, never hears it lifted.
        if let WindowEvent::PointerButton(..) | WindowEvent::Focused(false) = event {
            self.gestures.forget();
        }
        let input = match event {
            WindowEvent::CloseRequested => Input::CloseRequested,
            WindowEvent::PointerLeft => Input::PointerLeft,
            // X11 moves the pointer with the first finger as well.
            WindowEvent::PointerMoved(_) if self.gestures.is_touching() => return None,
            WindowEvent::PointerMoved(position) => {
                Input::PointerMoved(Point::new(position.x as f32, position.y as f32))
            }
            WindowEvent::FileDropped(path) => Input::FileDropped(self.file(path)),
            WindowEvent::Focused(true) => Input::FocusGained,
            WindowEvent::Focused(false) => Input::FocusLost,
            WindowEvent::FileHovered(path) => Input::FileHovered(self.file(path)),
            WindowEvent::FileHoverCancelled => Input::FileHoverCancelled,
            #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
            WindowEvent::ImageDropped(bytes) => {
                self.image_over = false;
                let image = Image::decode(bytes)
                    .inspect_err(|error| log::warn!("an image dropped is not read: {error}"))
                    .ok()?;
                Input::ImageDropped(ImageInput {
                    image,
                    position: self.pointer,
                })
            }
            #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
            WindowEvent::ImageHovered => {
                self.image_over = true;
                return None;
            }
            #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
            WindowEvent::TextDropped(text) => Input::TextDropped(TextInput {
                position: self.pointer,
                text: text.clone(),
            }),
            #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
            WindowEvent::TextHovered => {
                self.text_over = true;
                return None;
            }
            WindowEvent::Ime(ime) => Input::Ime(ime_of(ime)),
            WindowEvent::Key(event) if !(self.composing || event.synthetic) => {
                if event.pressed {
                    self.repeat = event.repeat;
                }
                self.physical = window_keys::physical_key(event, self.mods);
                window_keys::key_input(event, self.mods)?
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.mods = window_keys::mods_of(*modifiers);
                return None;
            }
            WindowEvent::PointerButton(button, pressed) => Input::PointerButton(ButtonInput {
                button: button_of(*button),
                mods: self.mods,
                position: self.last_position,
                pressed: *pressed,
            }),
            WindowEvent::Pinched(delta) => {
                let notch = self.gestures.magnify(*delta as f32)?;
                // Not followed: nobody holds the key the wheel comes with.
                return Some(Input::Wheel(WheelInput {
                    delta: WheelDelta::Lines(Point::new(0.0, notch)),
                    mods: self.mods | Mods::PRIMARY,
                    position: self.last_position,
                }));
            }
            WindowEvent::Wheel(delta) => Input::Wheel(WheelInput {
                delta: wheel_of(*delta),
                mods: self.mods,
                position: self.last_position,
            }),
            WindowEvent::Key(_)
            | WindowEvent::Moved(_)
            | WindowEvent::Other
            | WindowEvent::RedrawRequested
            | WindowEvent::Resized
            | WindowEvent::ScaleFactorChanged(_)
            | WindowEvent::SchemeChanged(_)
            | WindowEvent::Touched(_) => return None,
        };
        self.follow_at(&input, clock::now(), scale_factor);
        Some(input)
    }

    /// Updates what lasts between events with `input`, one a touch made, as
    /// it is handed on: the modifiers held stay the keyboard's, whatever a
    /// pinch's wheel comes with.
    pub(crate) fn follow_touch(&mut self, input: &Input, scale_factor: f64) {
        let mods = self.mods;
        self.follow_at(input, clock::now(), scale_factor);
        self.mods = mods;
    }

    /// The inputs `touch` makes, in order, on a display scaled by
    /// `scale_factor`, each to follow with [`InputReader::follow_touch`];
    /// `drags` says whether a finger landing at a point
    /// drags what is there rather than scrolling it.
    pub(crate) fn read_touch(
        &mut self,
        touch: &window::Touch,
        scale_factor: f64,
        drags: impl FnOnce(Point) -> bool,
    ) -> Vec<Input> {
        let position = Point::new(touch.position.x as f32, touch.position.y as f32);
        let phase = match touch.phase {
            window::TouchPhase::Cancelled => TouchPhase::Cancelled,
            window::TouchPhase::Ended => TouchPhase::Ended,
            window::TouchPhase::Moved => TouchPhase::Moved,
            window::TouchPhase::Started => TouchPhase::Started,
        };
        let touch = Touch {
            drags: phase == TouchPhase::Started && drags(position),
            id: touch.id,
            mods: self.mods,
            phase,
            position,
            scale_factor,
        };
        self.gestures.follow(touch, clock::now())
    }

    /// `path`, dragged in, with where the pointer was last seen.
    fn file(&self, path: &Path) -> FileInput {
        FileInput {
            path: path.to_path_buf(),
            position: self.pointer,
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Has every widget scroll `lines` lines (or rows, or menu items) a notch
/// of the wheel, rather than three, as the user's setting says: one to a
/// hundred, a value past them held to them. A touchpad's pixels scroll as
/// they are. Grids of tiles step a row a notch whatever this says.
pub fn set_wheel_lines(lines: f32) {
    WHEEL_LINES.store(wheel_lines_from(lines).to_bits(), Ordering::Relaxed);
}

/// How many lines a notch of the wheel scrolls: three, or what
/// [`set_wheel_lines`] set.
pub fn wheel_lines() -> f32 {
    f32::from_bits(WHEEL_LINES.load(Ordering::Relaxed))
}

/// `lines` held to [`WHEEL_LINES_RANGE`], the default for a value that is
/// not a number.
fn wheel_lines_from(lines: f32) -> f32 {
    match lines.is_nan() {
        true => DEFAULT_WHEEL_LINES,
        false => lines.clamp(WHEEL_LINES_RANGE.0, WHEEL_LINES_RANGE.1),
    }
}

/// The misty button `button` is.
fn button_of(button: window::PointerButton) -> PointerButton {
    match button {
        window::PointerButton::Back => PointerButton::Back,
        window::PointerButton::Forward => PointerButton::Forward,
        window::PointerButton::Left => PointerButton::Left,
        window::PointerButton::Middle => PointerButton::Middle,
        window::PointerButton::Other(number) => PointerButton::Other(number),
        window::PointerButton::Right => PointerButton::Right,
    }
}

/// The misty input method input `ime` is.
fn ime_of(ime: &ImeEvent) -> ImeInput {
    match ime {
        ImeEvent::Commit(text) => ImeInput::Commit(text.clone()),
        ImeEvent::Disabled => ImeInput::Disabled,
        ImeEvent::Enabled => ImeInput::Enabled,
        ImeEvent::Preedit { cursor, text } => ImeInput::Preedit(Composition {
            cursor: *cursor,
            text: text.clone(),
        }),
    }
}

/// The misty wheel delta `delta` is.
fn wheel_of(delta: window::WheelDelta) -> WheelDelta {
    match delta {
        window::WheelDelta::Lines(x, y) => WheelDelta::Lines(Point::new(x, y)),
        window::WheelDelta::Pixels(x, y) => WheelDelta::Pixels(Point::new(x as f32, y as f32)),
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::{Modifiers, PhysicalPosition};

    const CTRL: Modifiers = Modifiers {
        alt: false,
        ctrl: true,
        logo: false,
        shift: false,
    };

    #[test]
    fn test_the_wheel_s_lines_a_notch_stay_in_their_range() {
        assert_eq!(
            wheel_lines(),
            DEFAULT_WHEEL_LINES,
            "three until the app says"
        );
        assert_eq!(wheel_lines_from(5.0), 5.0);
        assert_eq!(
            wheel_lines_from(0.0),
            1.0,
            "a notch scrolls a line at least"
        );
        assert_eq!(wheel_lines_from(-3.0), 1.0);
        assert_eq!(wheel_lines_from(1e9), 100.0);
        assert_eq!(wheel_lines_from(f32::NAN), DEFAULT_WHEEL_LINES);
    }

    fn moved(x: f64, y: f64) -> WindowEvent {
        WindowEvent::PointerMoved(PhysicalPosition::new(x, y))
    }

    fn pressed() -> WindowEvent {
        WindowEvent::PointerButton(window::PointerButton::Left, true)
    }

    fn released() -> WindowEvent {
        WindowEvent::PointerButton(window::PointerButton::Left, false)
    }

    fn preedit(text: &str) -> WindowEvent {
        WindowEvent::Ime(ImeEvent::Preedit {
            cursor: None,
            text: text.to_owned(),
        })
    }

    #[test]
    fn test_a_press_carries_the_pointer_and_the_modifiers_held() {
        let mut reader = InputReader::default();
        reader.read(&moved(12.0, 34.0), 1.0);
        assert_eq!(reader.read(&WindowEvent::ModifiersChanged(CTRL), 1.0), None);
        let press = ButtonInput::press(PointerButton::Left, Point::new(12.0, 34.0));
        assert_eq!(
            reader.read(&pressed(), 1.0),
            Some(Input::PointerButton(press.with_mods(Mods::CTRL)))
        );
    }

    #[test]
    fn test_a_release_after_the_pointer_left_is_where_it_was_last_seen() {
        let mut reader = InputReader::default();
        reader.read(&moved(5.0, 6.0), 1.0);
        reader.read(&WindowEvent::PointerLeft, 1.0);
        assert_eq!(reader.pointer, None);
        let input = reader.read(&pressed(), 1.0).expect("a press");
        assert_eq!(input.position(), Some(Point::new(5.0, 6.0)));
    }

    #[test]
    fn test_a_file_dragged_in_is_where_the_pointer_was_last_seen_over_the_window() {
        let mut reader = InputReader::default();
        let path = PathBuf::from("/tmp/a.png");
        let unseen = reader.read(&WindowEvent::FileHovered(path.clone()), 1.0);
        assert_eq!(unseen.and_then(|input| input.position()), None);
        reader.read(&moved(7.0, 8.0), 1.0);
        let seen = reader.read(&WindowEvent::FileDropped(path), 1.0);
        assert_eq!(
            seen.and_then(|input| input.position()),
            Some(Point::new(7.0, 8.0))
        );
    }

    #[test]
    fn test_presses_in_a_row_are_counted_within_a_slop_scaled_to_the_display() {
        let mut reader = InputReader::default();
        assert_eq!(reader.click_count(), 0);
        reader.read(&moved(100.0, 100.0), 2.0);
        reader.read(&pressed(), 2.0);
        assert_eq!(reader.click_count(), 1);
        reader.read(&released(), 2.0);
        assert_eq!(reader.click_count(), 1, "a release keeps its press's count");
        reader.read(&moved(106.0, 100.0), 2.0);
        reader.read(&pressed(), 2.0);
        assert_eq!(reader.click_count(), 2, "6 px is within 4 logical px at 2x");
        reader.read(&pressed(), 2.0);
        assert_eq!(reader.click_count(), 3);
        reader.read(&moved(106.0, 100.0), 1.0);
        reader.read(&moved(120.0, 100.0), 1.0);
        reader.read(&pressed(), 1.0);
        assert_eq!(reader.click_count(), 1, "too far from the last press");
    }

    #[test]
    fn test_composition_holds_keys_until_committed_or_cleared() {
        let mut reader = InputReader::default();
        reader.read(&preedit("k"), 1.0);
        assert!(reader.composing);
        reader.read(&preedit(""), 1.0);
        assert!(!reader.composing, "an empty preedit ends the composition");
        reader.read(&preedit("か"), 1.0);
        reader.read(&WindowEvent::Ime(ImeEvent::Commit("か".to_owned())), 1.0);
        assert!(!reader.composing);
    }

    #[test]
    fn test_a_finger_the_window_lost_gives_way_to_the_mouse() {
        let mut reader = InputReader::default();
        let landed = window::Touch {
            id: 1,
            phase: window::TouchPhase::Started,
            position: PhysicalPosition::new(5.0, 6.0),
        };
        let inputs = reader.read_touch(&landed, 1.0, |_| false);
        assert_eq!(inputs, [Input::PointerMoved(Point::new(5.0, 6.0))]);
        assert_eq!(
            reader.read(&moved(9.0, 9.0), 1.0),
            None,
            "the finger's own move, told twice"
        );
        reader.read(&pressed(), 1.0);
        assert!(reader.read(&moved(9.0, 9.0), 1.0).is_some());
    }

    #[test]
    fn test_a_pinch_s_wheel_holds_no_key_down() {
        let mut reader = InputReader::default();
        let grown = WindowEvent::Pinched(0.3);
        let input = reader.read(&grown, 1.0).expect("a notch");
        let Input::Wheel(wheel) = &input else {
            panic!("{input:?}");
        };
        assert_eq!(wheel.mods, Mods::PRIMARY, "zooming");
        assert_eq!(reader.mods(), Mods::NONE);
        reader.follow_touch(&input, 1.0);
        assert_eq!(reader.mods(), Mods::NONE, "the next tap is no Ctrl+click");
    }

    #[test]
    fn test_losing_focus_forgets_held_modifiers() {
        let mut reader = InputReader::default();
        reader.read(&WindowEvent::ModifiersChanged(CTRL), 1.0);
        assert_eq!(reader.mods, Mods::CTRL);
        assert_eq!(
            reader.read(&WindowEvent::Focused(false), 1.0),
            Some(Input::FocusLost)
        );
        assert_eq!(reader.mods, Mods::NONE, "Ctrl was released elsewhere");
    }
}
