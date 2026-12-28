//! What happened to a window, as the window system said it, before misty
//! makes anything of it. Positions are physical pixels from the window's top
//! left corner.

use std::path::PathBuf;

use accesskit::ActionRequest;

use super::{ColorScheme, PhysicalPosition};

// ========================================================================
// Data Structures
// ========================================================================

/// Names one window for as long as it is open.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct WindowId(u64);

/// One thing that happened to a window.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum WindowEvent {
    /// The user asked to close it.
    CloseRequested,
    /// A file was dropped on it.
    FileDropped(PathBuf),
    /// What was dragged over it left or was let go elsewhere.
    FileHoverCancelled,
    /// A file is dragged over it.
    FileHovered(PathBuf),
    /// It gained the keyboard (`true`) or lost it.
    Focused(bool),
    /// An image was dropped on it: the bytes of a file of one.
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    ImageDropped(Vec<u8>),
    /// An image is dragged over it.
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    ImageHovered,
    /// An input method did something.
    Ime(ImeEvent),
    /// A key was pressed, repeated, or released.
    Key(KeyEvent),
    /// The modifiers held are now these.
    ModifiersChanged(Modifiers),
    /// Its outer top left corner is now here on the desktop.
    Moved(PhysicalPosition<i32>),
    /// Something with no meaning here, which the accessibility adapter may
    /// still want.
    Other,
    /// Two fingers on a touchpad pinched, growing what they hold by this
    /// share of its size.
    Pinched(f64),
    /// A pointer button was pressed (`true`) or released.
    PointerButton(PointerButton, bool),
    /// The pointer left it.
    PointerLeft,
    /// The pointer is now here.
    PointerMoved(PhysicalPosition<f64>),
    /// It is time to draw it.
    RedrawRequested,
    /// Its size changed.
    Resized,
    /// Its physical pixels per logical pixel are now this many.
    ScaleFactorChanged(f64),
    /// The user now wants light or dark windows.
    SchemeChanged(ColorScheme),
    /// Text was dropped on it.
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    TextDropped(String),
    /// Text is dragged over it.
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    TextHovered,
    /// A finger did something on it.
    Touched(Touch),
    /// The wheel turned.
    Wheel(WheelDelta),
}

/// What an input method did.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ImeEvent {
    /// It typed this text.
    Commit(String),
    /// It stopped.
    Disabled,
    /// It started.
    Enabled,
    /// It is composing this text, its caret or selection the byte range
    /// `cursor`; hidden when there is none.
    Preedit {
        cursor: Option<(usize, usize)>,
        text: String,
    },
}

/// A key pressed or released.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct KeyEvent {
    /// What the user's layout types with it, or `None` for a dead key or
    /// one with no name here. A letter or digit key the layout gives no
    /// character is named by its place.
    pub(crate) key: Option<KeyName>,
    /// Where it sits: what a US layout types there without Shift.
    pub(crate) place: Option<KeyName>,
    /// Whether it went down.
    pub(crate) pressed: bool,
    /// Whether the system repeated it while held.
    pub(crate) repeat: bool,
    /// Whether the system made it up, as X11 does for the keys held when a
    /// window gains the keyboard.
    pub(crate) synthetic: bool,
}

/// The name of a key.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum KeyName {
    Backspace,
    /// The key typing this character, Space included.
    Char(char),
    Delete,
    Down,
    End,
    Enter,
    Escape,
    /// A function key, 1 to 24.
    F(u8),
    Home,
    Insert,
    Left,
    PageDown,
    PageUp,
    Right,
    Tab,
    Up,
}

/// The modifier keys held.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Modifiers {
    pub(crate) alt: bool,
    pub(crate) ctrl: bool,
    pub(crate) shift: bool,
    /// The Windows or Cmd key.
    pub(crate) logo: bool,
}

/// A button of the pointer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PointerButton {
    Back,
    Forward,
    Left,
    Middle,
    /// Any other, by the system's number.
    Other(u16),
    Right,
}

/// One step of a finger on a window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Touch {
    /// Which finger, for as long as it stays down.
    pub(crate) id: u64,
    /// What it did.
    pub(crate) phase: TouchPhase,
    /// Where it is.
    pub(crate) position: PhysicalPosition<f64>,
}

/// What a finger did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TouchPhase {
    Cancelled,
    Ended,
    Moved,
    Started,
}

/// How far the wheel turned, right and down positive for what it scrolls
/// into view being left and above.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum WheelDelta {
    /// Notches of a wheel.
    Lines(f32, f32),
    /// Pixels of a touchpad.
    Pixels(f64, f64),
}

/// What an assistive technology asked of a window.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum AccessRequest {
    /// Do this to a node.
    Action(ActionRequest),
    /// Stop sending trees.
    Deactivated,
    /// Start sending trees, the whole one first.
    InitialTree,
}

// ========================================================================
// WindowId Implementations
// ========================================================================

impl From<u64> for WindowId {
    fn from(raw: u64) -> Self {
        Self(raw)
    }
}

impl From<WindowId> for u64 {
    fn from(id: WindowId) -> Self {
        id.0
    }
}
