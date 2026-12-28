//! The messages Windows sends a window, read into values that hold no
//! pointer longer than the call they came with.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::Ime::ISC_SHOWUICOMPOSITIONWINDOW;
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, HTCLIENT, MA_NOACTIVATE, MINMAXINFO, SC_KEYMENU, WHEEL_DELTA,
    WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_DPICHANGED, WM_GETMINMAXINFO, WM_IME_COMPOSITION,
    WM_IME_ENDCOMPOSITION, WM_IME_SETCONTEXT, WM_IME_STARTCOMPOSITION, WM_INPUTLANGCHANGE,
    WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP,
    WM_MOUSEACTIVATE, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_MOVE, WM_NCACTIVATE,
    WM_NCCALCSIZE, WM_NCLBUTTONDOWN, WM_NCMBUTTONDOWN, WM_NCRBUTTONDOWN, WM_PAINT, WM_RBUTTONDOWN,
    WM_RBUTTONUP, WM_SETCURSOR, WM_SETFOCUS, WM_SETTINGCHANGE, WM_SIZE, WM_SYSCOMMAND,
    WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER, WM_TOUCH, WM_XBUTTONDOWN, WM_XBUTTONUP, XBUTTON1,
};

use super::super::super::{PhysicalSize, PointerButton};
use super::super::event_loop::Client;
use super::input::{Composed, Finger, KeyMessage, is_from_finger, read_composed, read_fingers};
use super::window::{desktop_around, scale_of};
use super::{Handle, WM_WAKE};

// ========================================================================
// Constants
// ========================================================================

/// Answers a press with keeping the keyboard where it is.
pub(crate) const WITHOUT_KEYBOARD: isize = MA_NOACTIVATE as isize;

/// The part of a command that names it; Windows uses the rest itself.
const COMMAND_MASK: u32 = 0xfff0;

// ========================================================================
// Data Structures
// ========================================================================

/// The function a kind of window gets its messages through.
// SAFETY: a type only; Windows alone calls such a function.
pub(super) type Procedure = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

/// What Windows is to do about a message.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Answer {
    /// What it does with those no one handles.
    Default,
    /// Nothing, having been given this answer.
    Done(isize),
    /// What it does itself, but for drawing the frame.
    WithoutFrame,
}

/// What a message to a window says.
#[derive(Debug)]
pub(crate) enum Message<'a> {
    /// A press on it is about to give it the keyboard.
    Activating,
    /// A button of the mouse, and whether it was pressed.
    Button(PointerButton, bool),
    /// A unit of a text that no key typed.
    Character(u16),
    /// The user wants to close it.
    Close,
    Composed(Composed),
    ComposingEnded,
    ComposingStarted,
    /// The pointer moved in it, and may need another shape.
    CursorWanted,
    Fingers(Vec<Finger>),
    /// It has the keyboard, or no longer.
    Focused(bool),
    /// Its frame is to look active, or no longer.
    FrameActive,
    /// How much of it the frame takes is to be said.
    FrameArea(FrameArea<'a>),
    /// A button went down on its frame.
    FramePressed,
    Key(KeyMessage),
    /// The user chose another keyboard layout.
    LayoutChanged,
    /// Alt alone or F10 is to open its menu.
    MenuByKey,
    Moved,
    /// Anything that is not misty's business.
    Other,
    PointerLeft,
    /// The pointer it held went to another.
    PointerLost,
    /// The pointer is at this place in it.
    PointerMoved((i32, i32)),
    RedrawWanted,
    /// It is on a display of this scale, and best takes this area there.
    ScaleChanged(f64, RECT),
    SettingsChanged,
    Sized,
    /// How small and large it may get is to be said.
    SizeLimits(SizeLimits<'a>),
    /// The wheel turned, away from the user or to the right.
    Wheel {
        notches: f32,
        sideways: bool,
    },
}

/// The area a window takes, to be made that of its content.
#[derive(Debug)]
pub(crate) struct FrameArea<'a>(&'a mut RECT);

/// How small and large the user may make a window.
#[derive(Debug)]
pub(crate) struct SizeLimits<'a>(&'a mut MINMAXINFO);

// ========================================================================
// Message Implementations
// ========================================================================

impl Message<'_> {
    /// Reads the message `kind` to `window` with its two parameters.
    ///
    /// # Safety
    ///
    /// They are those Windows called with, and the call is not over while
    /// what this gives is used.
    // SAFETY: as the section above says.
    unsafe fn read(window: HWND, kind: u32, first: WPARAM, second: LPARAM) -> Self {
        match kind {
            WM_CAPTURECHANGED => Self::PointerLost,
            WM_CHAR => Self::Character(first.0 as u16),
            WM_CLOSE => Self::Close,
            WM_DPICHANGED => {
                // SAFETY: this message points to an area.
                let area = unsafe { *(second.0 as *const RECT) };
                Self::ScaleChanged(scale_of(first.0 as u32 & 0xffff), area)
            }
            WM_GETMINMAXINFO => {
                // SAFETY: this message points to the limits, for the window
                // to change them.
                Self::SizeLimits(SizeLimits(unsafe { &mut *(second.0 as *mut MINMAXINFO) }))
            }
            WM_IME_COMPOSITION => Self::Composed(read_composed(window, second)),
            WM_IME_ENDCOMPOSITION => Self::ComposingEnded,
            WM_IME_STARTCOMPOSITION => Self::ComposingStarted,
            WM_INPUTLANGCHANGE => Self::LayoutChanged,
            WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP => {
                Self::Key(KeyMessage::read(kind, first, second))
            }
            WM_KILLFOCUS => Self::Focused(false),
            WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MBUTTONDOWN | WM_MBUTTONUP | WM_MOUSEMOVE
            | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_XBUTTONDOWN | WM_XBUTTONUP
                if is_from_finger() =>
            {
                Self::Other
            }
            WM_LBUTTONDOWN => Self::Button(PointerButton::Left, true),
            WM_LBUTTONUP => Self::Button(PointerButton::Left, false),
            WM_MBUTTONDOWN => Self::Button(PointerButton::Middle, true),
            WM_MBUTTONUP => Self::Button(PointerButton::Middle, false),
            WM_MOUSEACTIVATE => Self::Activating,
            WM_MOUSEHWHEEL => Self::Wheel {
                notches: notches_of(first),
                sideways: true,
            },
            WM_MOUSELEAVE => Self::PointerLeft,
            WM_MOUSEMOVE => {
                let place = |half: isize| i32::from(half as u16 as i16);
                Self::PointerMoved((place(second.0), place(second.0 >> 16)))
            }
            WM_MOUSEWHEEL => Self::Wheel {
                notches: notches_of(first),
                sideways: false,
            },
            WM_MOVE => Self::Moved,
            WM_NCACTIVATE => Self::FrameActive,
            WM_NCCALCSIZE => {
                // SAFETY: this message points to an area, or to more that
                // starts with one, for the window to change it.
                Self::FrameArea(FrameArea(unsafe { &mut *(second.0 as *mut RECT) }))
            }
            WM_NCLBUTTONDOWN | WM_NCMBUTTONDOWN | WM_NCRBUTTONDOWN => Self::FramePressed,
            WM_PAINT => Self::RedrawWanted,
            WM_RBUTTONDOWN => Self::Button(PointerButton::Right, true),
            WM_RBUTTONUP => Self::Button(PointerButton::Right, false),
            WM_SETCURSOR if second.0 as u32 & 0xffff == HTCLIENT => Self::CursorWanted,
            WM_SETFOCUS => Self::Focused(true),
            WM_SETTINGCHANGE => Self::SettingsChanged,
            WM_SIZE => Self::Sized,
            // With a character it is a title bar's menu that is asked for.
            WM_SYSCOMMAND if first.0 as u32 & COMMAND_MASK == SC_KEYMENU && second.0 == 0 => {
                Self::MenuByKey
            }
            WM_TOUCH => Self::Fingers(read_fingers(window, first, second)),
            WM_XBUTTONDOWN => Self::Button(side_button(first), true),
            WM_XBUTTONUP => Self::Button(side_button(first), false),
            _ => Self::Other,
        }
    }
}

// ========================================================================
// FrameArea Implementations
// ========================================================================

impl FrameArea<'_> {
    /// Has the content fill the desktop, and nothing past its edges.
    pub(crate) fn fill_desktop(self) {
        if let Some(desktop) = desktop_around(self.0) {
            *self.0 = desktop;
        }
    }

    /// Leaves a line above the content to the frame.
    pub(crate) fn slip_down(self) {
        self.0.top += 1;
        self.0.bottom += 1;
    }
}

// ========================================================================
// SizeLimits Implementations
// ========================================================================

impl SizeLimits<'_> {
    /// Has the window get no smaller than `smallest` and no larger than
    /// `largest`, where they are given.
    pub(crate) fn set(
        self,
        smallest: Option<PhysicalSize<u32>>,
        largest: Option<PhysicalSize<u32>>,
    ) {
        if let Some(size) = smallest {
            self.0.ptMinTrackSize.x = size.width.cast_signed();
            self.0.ptMinTrackSize.y = size.height.cast_signed();
        }
        if let Some(size) = largest {
            self.0.ptMaxTrackSize.x = size.width.cast_signed();
            self.0.ptMaxTrackSize.y = size.height.cast_signed();
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Gets the messages of misty's windows.
// SAFETY: Windows calls it with the parameters of the message `kind`.
pub(super) unsafe extern "system" fn procedure(
    window: HWND,
    kind: u32,
    first: WPARAM,
    mut second: LPARAM,
) -> LRESULT {
    if kind == WM_IME_SETCONTEXT {
        // The text being composed is drawn by the app.
        second.0 &= !(ISC_SHOWUICOMPOSITIONWINDOW as isize);
    }
    let answer = Client::of_thread().map_or(Answer::Default, |client| {
        // SAFETY: the parameters are Windows' own, and the message is used
        // up before this returns.
        let message = unsafe { Message::read(window, kind, first, second) };
        client.answer(Handle::from(window), message)
    });
    let second = match answer {
        Answer::Default => second,
        Answer::Done(answer) => return LRESULT(answer),
        Answer::WithoutFrame => LPARAM(-1),
    };
    // SAFETY: the parameters are Windows' own, or ones it says to pass.
    unsafe { DefWindowProcW(window, kind, first, second) }
}

/// Gets the messages of the event loop's own window. The event loop takes
/// those out itself, so here they come only while a loop of the system's
/// runs.
// SAFETY: Windows calls it with the parameters of the message `kind`.
pub(super) unsafe extern "system" fn hub_procedure(
    window: HWND,
    kind: u32,
    first: WPARAM,
    second: LPARAM,
) -> LRESULT {
    if matches!(kind, WM_TIMER | WM_WAKE) {
        if let Some(client) = Client::of_thread() {
            client.turn_inside();
        }
        return LRESULT(0);
    }
    // SAFETY: the parameters are Windows' own.
    unsafe { DefWindowProcW(window, kind, first, second) }
}

/// The upper half of the first parameter of a mouse message.
fn upper_half(first: WPARAM) -> u16 {
    (first.0 >> 16) as u16
}

/// How far the wheel turned.
fn notches_of(first: WPARAM) -> f32 {
    f32::from(upper_half(first).cast_signed()) / WHEEL_DELTA as f32
}

/// Which of the two buttons at the side it was.
fn side_button(first: WPARAM) -> PointerButton {
    match upper_half(first) == XBUTTON1 {
        true => PointerButton::Back,
        false => PointerButton::Forward,
    }
}
