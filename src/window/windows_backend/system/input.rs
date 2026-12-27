//! What Windows says of the keyboard, the pointer, fingers, and input
//! methods.

use std::ffi::c_void;

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::UI::Input::Ime::{
    CANDIDATEFORM, CFS_EXCLUDE, CFS_POINT, COMPOSITIONFORM, GCS_COMPSTR, GCS_CURSORPOS,
    GCS_RESULTSTR, HIMC, IACE_CHILDREN, IACE_DEFAULT, IME_COMPOSITION_STRING,
    ImmAssociateContextEx, ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext,
    ImmSetCandidateWindow, ImmSetCompositionWindow,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, GetKeyboardLayout, MAPVK_VK_TO_VSC_EX, MapVirtualKeyW, ReleaseCapture, SetCapture,
    TME_LEAVE, TRACKMOUSEEVENT, ToUnicodeEx, TrackMouseEvent, VIRTUAL_KEY, VK_CAPITAL, VK_CONTROL,
    VK_F10, VK_LBUTTON, VK_LWIN, VK_MENU, VK_PROCESSKEY, VK_RMENU, VK_RWIN, VK_SHIFT, VK_SPACE,
};
use windows::Win32::UI::Input::Touch::{
    CloseTouchInputHandle, GetTouchInputInfo, HTOUCHINPUT, RegisterTouchWindow, TOUCHEVENTF_DOWN,
    TOUCHEVENTF_UP, TOUCHINPUT, TWF_WANTPALM,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageExtraInfo, IDC_APPSTARTING, IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_HELP, IDC_IBEAM,
    IDC_NO, IDC_SIZEALL, IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE, IDC_WAIT, KF_EXTENDED,
    KF_REPEAT, LoadCursorW, SetCursor, WM_CHAR, WM_DEADCHAR, WM_KEYDOWN, WM_SYSCHAR,
    WM_SYSDEADCHAR, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use super::super::super::{CursorIcon, Modifiers, PhysicalPosition, PhysicalSize};
use super::window::in_window;
use super::{Handle, next_message};

// ========================================================================
// Constants
// ========================================================================

/// What Windows calls a key an input method has taken.
pub(crate) const KEY_OF_INPUT_METHOD: u16 = VK_PROCESSKEY.0;

/// Added to the place of a key that is the second of its kind.
const SECOND_OF_KIND: u16 = 0xe000;

/// Has reading what a key types leave a dead key before it waiting.
const LEAVE_DEAD_KEY: u32 = 1 << 2;

/// Marks a key held in the state of the keyboard.
const HELD: u8 = 0x80;

/// How many keys the state of the keyboard has.
const KEY_COUNT: usize = 256;

/// The most units one key types.
const MOST_TYPED: usize = 8;

/// What marks mouse messages Windows makes of a finger's touch, and the
/// bits to look at for it.
const FROM_FINGER: usize = 0xff51_5780;
const FROM_FINGER_MASK: usize = 0xffff_ff80;

/// The parts of a pixel fingers are placed by.
const PARTS_PER_PIXEL: i32 = 100;

// ========================================================================
// Data Structures
// ========================================================================

/// A key pressed or released.
#[derive(Clone, Copy, Debug)]
pub(crate) struct KeyMessage {
    /// Windows' name for it, which goes by the user's layout.
    pub(crate) key: u16,
    /// Where it sits on the keyboard, whatever the layout.
    pub(crate) place: u16,
    pub(crate) pressed: bool,
    /// Whether it is held and was pressed before.
    pub(crate) repeat: bool,
    /// Whether Windows takes it for a command, as it does with Alt held.
    pub(crate) with_alt: bool,
}

/// What a key typed.
#[derive(Debug, Default)]
pub(crate) struct Typed {
    /// Whether it is an accent for the letter that comes next.
    pub(crate) is_dead: bool,
    pub(crate) units: Vec<u16>,
}

/// What an input method did.
#[derive(Debug, Default)]
pub(crate) struct Composed {
    /// The text it typed.
    pub(crate) committed: Option<String>,
    /// The text it is composing, in units, and how many are before the
    /// caret.
    pub(crate) preedit: Option<(Vec<u16>, usize)>,
}

/// A finger on a window.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Finger {
    pub(crate) id: u32,
    /// Whether it was lifted.
    pub(crate) lifted: bool,
    pub(crate) position: PhysicalPosition<f64>,
    /// Whether it was put down.
    pub(crate) touched: bool,
}

// ========================================================================
// KeyMessage Implementations
// ========================================================================

impl KeyMessage {
    /// The key of the message `kind` with its two parameters.
    pub(super) fn read(kind: u32, key: WPARAM, details: LPARAM) -> Self {
        let flags = (details.0 >> 16) as u32;
        let key = key.0 as u16;
        let pressed = matches!(kind, WM_KEYDOWN | WM_SYSKEYDOWN);
        let place = match flags as u16 & 0xff {
            // One a program made up need not say.
            // SAFETY: takes and gives numbers.
            0 => unsafe { MapVirtualKeyW(key.into(), MAPVK_VK_TO_VSC_EX) as u16 },
            place if flags & KF_EXTENDED != 0 => place | SECOND_OF_KIND,
            place => place,
        };
        Self {
            key,
            place,
            pressed,
            repeat: pressed && flags & KF_REPEAT != 0,
            with_alt: matches!(kind, WM_SYSKEYDOWN | WM_SYSKEYUP),
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

// ------------------------------------------------------------------------
// Keyboard
// ------------------------------------------------------------------------

/// Takes out what the key just pressed on `window` types, which Windows
/// says in messages waiting behind the press.
pub(crate) fn take_typed(window: Handle) -> Typed {
    let mut typed = Typed::default();
    for (character, dead) in [(WM_CHAR, WM_DEADCHAR), (WM_SYSCHAR, WM_SYSDEADCHAR)] {
        while let Some(message) = next_message(Some(window.raw()), character, dead) {
            typed.is_dead |= message.message == dead;
            typed.units.push(message.wParam.0 as u16);
        }
    }
    typed
}

/// The character the key of `message` types when Ctrl and Alt are left out,
/// or `None` for one that types none.
pub(crate) fn character_of(message: KeyMessage) -> Option<char> {
    let mut state = [0; KEY_COUNT];
    if is_held(VK_SHIFT) {
        state[usize::from(VK_SHIFT.0)] = HELD;
    }
    // SAFETY: takes and gives numbers; the lowest bit is whether it is on.
    state[usize::from(VK_CAPITAL.0)] = unsafe { GetKeyState(VK_CAPITAL.0.into()) } as u8 & 1;
    typed_in(message.key, message.place, &state).filter(|c| !c.is_control())
}

/// The one character `key` at `place` types in `state`.
fn typed_in(key: u16, place: u16, state: &[u8; KEY_COUNT]) -> Option<char> {
    let mut units = [0; MOST_TYPED];
    // SAFETY: the state and the units live through the call; the layout is
    // that of this thread.
    let count = unsafe {
        let layout = GetKeyboardLayout(0);
        ToUnicodeEx(
            key.into(),
            place.into(),
            state,
            &mut units,
            LEAVE_DEAD_KEY,
            Some(layout),
        )
    };
    // Below zero it is an accent.
    let typed = units.get(..usize::try_from(count).ok()?)?;
    let mut characters = char::decode_utf16(typed.iter().copied());
    match (characters.next(), characters.next()) {
        (Some(Ok(c)), None) => Some(c),
        _ => None,
    }
}

/// Whether the user's layout types something with Ctrl and Alt held, which
/// the right Alt key then stands for.
pub(crate) fn has_alt_graph() -> bool {
    let mut state = [0; KEY_COUNT];
    state[usize::from(VK_CONTROL.0)] = HELD;
    state[usize::from(VK_MENU.0)] = HELD;
    (0..KEY_COUNT as u16).any(|key| typed_in(key, 0, &state).is_some_and(|c| !c.is_control()))
}

/// The modifiers held, those of a right Alt key that types left out.
pub(crate) fn modifiers(has_alt_graph: bool) -> Modifiers {
    let is_typing = has_alt_graph && is_held(VK_RMENU);
    Modifiers {
        alt: is_held(VK_MENU) && !is_typing,
        ctrl: is_held(VK_CONTROL) && !is_typing,
        logo: is_held(VK_LWIN) || is_held(VK_RWIN),
        shift: is_held(VK_SHIFT),
    }
}

/// Whether `key` was held when the message being handled was sent.
fn is_held(key: VIRTUAL_KEY) -> bool {
    // SAFETY: takes and gives numbers; below zero it is held.
    unsafe { GetKeyState(key.0.into()) < 0 }
}

/// Whether the left button of the mouse is held.
pub(crate) fn is_left_button_down() -> bool {
    is_held(VK_LBUTTON)
}

/// Whether `message` asks for the menu of a title bar.
pub(crate) fn is_system_menu_chord(message: KeyMessage) -> bool {
    message.pressed && message.with_alt && message.key == VK_SPACE.0
}

/// Whether `message` is of a key that by itself moves to a window's menu.
pub(crate) fn enters_menu(message: KeyMessage) -> bool {
    [VK_MENU.0, VK_F10.0].contains(&message.key)
}

// ------------------------------------------------------------------------
// Pointer
// ------------------------------------------------------------------------

/// Whether the mouse message being handled was made of a finger's touch,
/// which comes as that too.
pub(super) fn is_from_finger() -> bool {
    // SAFETY: gives a number.
    let source = unsafe { GetMessageExtraInfo() }.0 as usize;
    source & FROM_FINGER_MASK == FROM_FINGER
}

/// Has Windows say when the pointer leaves `window`, once.
pub(crate) fn watch_leave(window: Handle) {
    let mut watch = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: window.raw(),
        dwHoverTime: 0,
    };
    // SAFETY: `watch` says how large it is, and lives through the call.
    if let Err(error) = unsafe { TrackMouseEvent(&raw mut watch) } {
        log::debug!("the pointer leaving goes unnoticed: {error}");
    }
}

/// Has the pointer be that of `window` also outside it.
pub(crate) fn hold_pointer(window: Handle) {
    // SAFETY: only takes the window; it gives the one that had it.
    unsafe { SetCapture(window.raw()) };
}

/// Ends [`hold_pointer`].
pub(crate) fn release_pointer() {
    // SAFETY: takes nothing, and fails where no window holds it.
    let _ = unsafe { ReleaseCapture() };
}

/// Shows the pointer as `cursor`, or the nearest Windows has.
pub(crate) fn show_cursor(cursor: CursorIcon) {
    let name = match cursor {
        CursorIcon::Alias
        | CursorIcon::Copy
        | CursorIcon::Grab
        | CursorIcon::Grabbing
        | CursorIcon::Pointer => IDC_HAND,
        CursorIcon::AllScroll | CursorIcon::Move => IDC_SIZEALL,
        CursorIcon::Cell | CursorIcon::Crosshair => IDC_CROSS,
        CursorIcon::ColResize
        | CursorIcon::EResize
        | CursorIcon::EwResize
        | CursorIcon::WResize => IDC_SIZEWE,
        CursorIcon::Help => IDC_HELP,
        CursorIcon::NResize
        | CursorIcon::NsResize
        | CursorIcon::RowResize
        | CursorIcon::SResize => IDC_SIZENS,
        CursorIcon::NeResize | CursorIcon::NeswResize | CursorIcon::SwResize => IDC_SIZENESW,
        CursorIcon::NwResize | CursorIcon::NwseResize | CursorIcon::SeResize => IDC_SIZENWSE,
        CursorIcon::NoDrop | CursorIcon::NotAllowed => IDC_NO,
        CursorIcon::Progress => IDC_APPSTARTING,
        CursorIcon::Text | CursorIcon::VerticalText => IDC_IBEAM,
        CursorIcon::Wait => IDC_WAIT,
        _ => IDC_ARROW,
    };
    // SAFETY: loads one of Windows' own by name, which it keeps loaded.
    unsafe {
        if let Ok(cursor) = LoadCursorW(None, name) {
            SetCursor(Some(cursor));
        }
    }
}

// ------------------------------------------------------------------------
// Fingers
// ------------------------------------------------------------------------

/// Has Windows tell `window` of fingers.
pub(crate) fn allow_fingers(window: Handle) {
    // SAFETY: only takes the window.
    if let Err(error) = unsafe { RegisterTouchWindow(window.raw(), TWF_WANTPALM) } {
        log::debug!("fingers go unnoticed: {error}");
    }
}

/// The fingers on `window` a touch message with these parameters tells of.
pub(super) fn read_fingers(window: HWND, count: WPARAM, touches: LPARAM) -> Vec<Finger> {
    let touches = HTOUCHINPUT(touches.0 as *mut c_void);
    let mut inputs = vec![TOUCHINPUT::default(); count.0 & 0xffff];
    // SAFETY: the handle came with the message, `inputs` has room for as
    // many as it said, and the handle is closed once and not used after.
    let read = unsafe {
        let read = GetTouchInputInfo(touches, &mut inputs, size_of::<TOUCHINPUT>() as i32);
        let _ = CloseTouchInputHandle(touches);
        read
    };
    if let Err(error) = read {
        log::debug!("a touch could not be read: {error}");
        return Vec::new();
    }
    let (left, top) = in_window(window, 0, 0);
    let place =
        |parts: i32, offset: i32| f64::from(parts) / f64::from(PARTS_PER_PIXEL) + f64::from(offset);
    let finger = |input: TOUCHINPUT| Finger {
        id: input.dwID,
        lifted: input.dwFlags.contains(TOUCHEVENTF_UP),
        position: PhysicalPosition::new(place(input.x, left), place(input.y, top)),
        touched: input.dwFlags.contains(TOUCHEVENTF_DOWN),
    };
    inputs.into_iter().map(finger).collect()
}

// ------------------------------------------------------------------------
// Input methods
// ------------------------------------------------------------------------

/// What an input method says of `window` while it is asked.
struct Method {
    context: HIMC,
    window: HWND,
}

impl Method {
    /// The input method of `window`, if it has one.
    fn of(window: HWND) -> Option<Self> {
        // SAFETY: only takes the window; what it gives is let go of when
        // this is dropped.
        let context = unsafe { ImmGetContext(window) };
        (!context.is_invalid()).then_some(Self { context, window })
    }

    /// The units of the text `part`.
    fn text(&self, part: IME_COMPOSITION_STRING) -> Vec<u16> {
        // SAFETY: without room to write to, it gives the length in bytes.
        let bytes = unsafe { ImmGetCompositionStringW(self.context, part, None, 0) };
        let bytes = u32::try_from(bytes).unwrap_or(0);
        let mut units = vec![0_u16; bytes as usize / size_of::<u16>()];
        let room = units.as_mut_ptr().cast::<c_void>();
        let length = size_of_val(units.as_slice()) as u32;
        // SAFETY: there is room for as many bytes as it is told.
        unsafe { ImmGetCompositionStringW(self.context, part, Some(room), length) };
        units
    }

    /// How many units of the composed text are before the caret.
    fn caret(&self) -> usize {
        // SAFETY: gives a number, and writes nothing.
        let at = unsafe { ImmGetCompositionStringW(self.context, GCS_CURSORPOS, None, 0) };
        usize::try_from(at).unwrap_or(0)
    }
}

impl Drop for Method {
    fn drop(&mut self) {
        // SAFETY: the context is that of the window, and not used after.
        let _ = unsafe { ImmReleaseContext(self.window, self.context) };
    }
}

/// What the input method of `window` did, a message about it saying which
/// `parts` changed.
pub(super) fn read_composed(window: HWND, parts: LPARAM) -> Composed {
    let parts = IME_COMPOSITION_STRING(parts.0 as u32);
    // It gave up on the text.
    if parts.0 == 0 {
        return Composed {
            committed: None,
            preedit: Some((Vec::new(), 0)),
        };
    }
    let Some(method) = Method::of(window) else {
        return Composed::default();
    };
    Composed {
        committed: parts
            .contains(GCS_RESULTSTR)
            .then(|| String::from_utf16_lossy(&method.text(GCS_RESULTSTR))),
        preedit: parts
            .contains(GCS_COMPSTR)
            .then(|| (method.text(GCS_COMPSTR), method.caret())),
    }
}

/// Lets an input method compose in `window`, or passes keys through.
pub(crate) fn allow_input_method(window: Handle, allowed: bool) {
    let which = match allowed {
        true => IACE_DEFAULT,
        false => IACE_CHILDREN,
    };
    // SAFETY: gives the window its thread's own input method, or none.
    let _ = unsafe { ImmAssociateContextEx(window.raw(), HIMC::default(), which) };
}

/// Has the input method of `window` keep its candidates beside the area of
/// `size` at `position`.
pub(crate) fn place_candidates(
    window: Handle,
    position: PhysicalPosition<f32>,
    size: PhysicalSize<f32>,
) {
    let Some(method) = Method::of(window.raw()) else {
        return;
    };
    let at = POINT {
        x: position.x as i32,
        y: position.y as i32,
    };
    let area = RECT {
        bottom: (position.y + size.height).ceil() as i32,
        left: at.x,
        right: (position.x + size.width).ceil() as i32,
        top: at.y,
    };
    let candidates = CANDIDATEFORM {
        dwIndex: 0,
        dwStyle: CFS_EXCLUDE,
        ptCurrentPos: at,
        rcArea: area,
    };
    let composition = COMPOSITIONFORM {
        dwStyle: CFS_POINT,
        ptCurrentPos: at,
        rcArea: area,
    };
    // SAFETY: both are whole, and only read.
    unsafe {
        let _ = ImmSetCompositionWindow(method.context, &raw const composition);
        let _ = ImmSetCandidateWindow(method.context, &raw const candidates);
    }
}
