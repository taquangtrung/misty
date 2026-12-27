//! Windows' own functions, behind ones that are safe to call from the
//! thread of the event loop. A window is named by a handle, which is a
//! number: a call about a window that is gone fails and does nothing.

mod drag_out;
mod drop;
mod input;
mod messages;
mod window;

use std::cell::Cell;
use std::ffi::c_void;
use std::mem;
use std::num::NonZeroIsize;
use std::ptr::NonNull;
use std::sync::Once;
use std::time::Instant;

use raw_window_handle::{HandleError, RawWindowHandle, Win32WindowHandle, WindowHandle};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HINSTANCE, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, SetWaitableTimer,
    TIMER_ALL_ACCESS,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, HWND_MESSAGE, KillTimer, MSG, MWMO_INPUTAVAILABLE,
    MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, PostMessageW, QS_ALLINPUT,
    RegisterClassExW, SetTimer, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP,
    WNDCLASSEXW,
};
use windows::core::{BOOL, PCWSTR, w};

use super::super::{Monitor, SystemError, WindowId};
pub(super) use drag_out::drag_to_apps;
pub(super) use input::{
    Composed, Finger, KEY_OF_INPUT_METHOD, KeyMessage, Typed, allow_fingers, allow_input_method,
    character_of, enters_menu, has_alt_graph, hold_pointer, is_left_button_down,
    is_system_menu_chord, modifiers, place_candidates, release_pointer, show_cursor, take_typed,
    watch_leave,
};
pub(super) use messages::{Answer, Message, WITHOUT_KEYBOARD};
pub(super) use window::{
    Grip, Icon, Placement, Showing, accept_drawing, arrange_popup, close, color_scheme,
    content_position, cut_corners, fill_screen, inner_size, is_maximized, is_minimized,
    leave_taskbar, move_to, open_label, open_popup, open_system_menu, open_window, outer_position,
    place, placement, pointer_in, pointer_on_desktop, put_back, raise, room_around, round_corners,
    scale_factor, set_icon, set_outer_size, set_scheme, set_title, set_transparent, show,
    take_hold, with_frame,
};

// ========================================================================
// Constants
// ========================================================================

/// The names misty's windows, and the event loop's own, are registered by.
const WINDOW_CLASS: PCWSTR = w!("MistyWindow");
const HUB_CLASS: PCWSTR = w!("MistyEventLoop");

/// What wakes the event loop, sent to its own window.
const WM_WAKE: u32 = WM_APP;

/// The one timer of the event loop's own window.
const WAKE_TIMER: usize = 1;

/// The part of a second a waitable timer counts in.
const NANOS_PER_TICK: u128 = 100;

// ========================================================================
// Data Structures
// ========================================================================

/// Names a window of Windows', also from another thread.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Handle(isize);

/// Wakes the event loop at a time, closer to it than a wait's own limit,
/// which is as coarse as the system's clock.
pub(super) struct Timer(Option<HANDLE>);

/// The turn of the event loop, where the system's own loops find it while
/// the event loop runs.
#[derive(Default)]
pub(super) struct Turns(Cell<Option<NonNull<dyn FnMut()>>>);

// ========================================================================
// Handle Implementations
// ========================================================================

impl Handle {
    /// The handle as the `windows` crate has it.
    pub(super) fn raw(self) -> HWND {
        HWND(self.0 as *mut c_void)
    }

    /// The window's name in this layer.
    pub(super) fn name(self) -> WindowId {
        WindowId::from(self.0 as u64)
    }

    /// The handle as something draws through it.
    pub(super) fn lend(&self) -> Result<WindowHandle<'_>, HandleError> {
        let window = NonZeroIsize::new(self.0).ok_or(HandleError::Unavailable)?;
        let mut handle = Win32WindowHandle::new(window);
        handle.hinstance = NonZeroIsize::new(instance().0 as isize);
        // SAFETY: the window belongs to the one lending it, and is open for
        // as long as that is borrowed.
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(handle)) })
    }
}

impl From<HWND> for Handle {
    fn from(window: HWND) -> Self {
        Self(window.0 as isize)
    }
}

// ========================================================================
// Timer Implementations
// ========================================================================

impl Timer {
    /// A timer that is not set.
    pub(super) fn new() -> Self {
        let make = |flags| {
            // SAFETY: a timer without a name or attributes, owned here.
            unsafe { CreateWaitableTimerExW(None, PCWSTR::null(), flags, TIMER_ALL_ACCESS.0) }
        };
        // Windows before 10's 2018 has only the coarse kind.
        Self(
            make(CREATE_WAITABLE_TIMER_HIGH_RESOLUTION)
                .or_else(|_| make(0))
                .ok(),
        )
    }

    /// Sleeps until `deadline`, or for as long as it takes without, and no
    /// longer than until a message comes.
    pub(super) fn sleep_until(&self, deadline: Option<Instant>) {
        let mut limit = u32::MAX;
        let mut timers = [HANDLE::default(); 1];
        let mut waited: &[HANDLE] = &[];
        if let Some(deadline) = deadline {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            let ticks = left.as_nanos().div_ceil(NANOS_PER_TICK);
            // Below zero it counts from now.
            let due = i64::try_from(ticks).map_or(i64::MIN, |ticks| -ticks);
            let is_set = self.0.filter(|timer| {
                // SAFETY: the timer is open, and `due` read during the call.
                unsafe { SetWaitableTimer(*timer, &raw const due, 0, None, None, false) }.is_ok()
            });
            match is_set {
                Some(timer) => {
                    timers[0] = timer;
                    waited = &timers;
                }
                None => {
                    let millis = left.as_nanos().div_ceil(1_000_000);
                    limit = u32::try_from(millis).unwrap_or(u32::MAX - 1);
                }
            }
        }
        // SAFETY: `waited` holds nothing or the timer, which is open.
        unsafe {
            MsgWaitForMultipleObjectsEx(Some(waited), limit, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
        };
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        if let Some(timer) = self.0 {
            // SAFETY: the timer is this one's, and not used after. Failing
            // leaves it to the end of the program.
            let _ = unsafe { CloseHandle(timer) };
        }
    }
}

// ========================================================================
// Turns Implementations
// ========================================================================

impl Turns {
    /// Runs `body`, during which [`Turns::take`] runs `turn`.
    pub(super) fn during(&self, turn: &mut dyn FnMut(), body: impl FnOnce()) {
        /// Forgets the turn also when `body` panics.
        struct Ended<'a>(&'a Turns);
        impl Drop for Ended<'_> {
            fn drop(&mut self) {
                self.0.0.set(None);
            }
        }
        // SAFETY: only the lifetime changes, and `Ended` takes the pointer
        // away again before `turn` can be gone.
        let turn: NonNull<dyn FnMut()> = unsafe {
            mem::transmute::<NonNull<dyn FnMut() + '_>, NonNull<dyn FnMut()>>(NonNull::from(turn))
        };
        self.0.set(Some(turn));
        let _ended = Ended(self);
        body();
    }

    /// Takes a turn, unless one is being taken already or the loop does not
    /// run, and says whether it did.
    pub(super) fn take(&self) -> bool {
        let Some(mut turn) = self.0.take() else {
            return false;
        };
        // SAFETY: the pointer is there only while the closure is borrowed
        // for it, and taken out while it runs, so nothing else uses it.
        unsafe { turn.as_mut()() };
        self.0.set(Some(turn));
        true
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Readies the program for windows: sharp ones, on displays of any scale,
/// that things can be dropped on.
pub(super) fn prepare() -> Result<(), SystemError> {
    static REGISTERED: Once = Once::new();
    // SAFETY: sets a value of the process. It fails where the program's
    // manifest set one, which then holds.
    let aware =
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    if let Err(error) = aware {
        log::debug!("the program keeps the scale awareness it has: {error}");
    }
    // SAFETY: readies this thread, which lives as long as its windows.
    if let Err(error) = unsafe { OleInitialize(None) } {
        log::warn!("nothing can be dropped on the windows: {error}");
    }
    REGISTERED.call_once(|| {
        register(WINDOW_CLASS, messages::procedure);
        register(HUB_CLASS, messages::hub_procedure);
    });
    Ok(())
}

/// Registers the kind of window `name`, whose messages `procedure` gets.
fn register(name: PCWSTR, procedure: messages::Procedure) {
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        hInstance: instance(),
        lpfnWndProc: Some(procedure),
        lpszClassName: name,
        ..WNDCLASSEXW::default()
    };
    // SAFETY: the class is whole and only read; its name is static. Opening
    // a window of a class that failed to register says so.
    unsafe { RegisterClassExW(&raw const class) };
}

/// The program's own module, as windows are opened for.
fn instance() -> HINSTANCE {
    // SAFETY: asks for the program itself, which stays loaded.
    unsafe { GetModuleHandleW(None) }.map_or_else(|_| HINSTANCE::default(), HINSTANCE::from)
}

/// Opens the event loop's own window, which is never shown.
pub(super) fn open_hub() -> Result<Handle, SystemError> {
    // SAFETY: the class is registered, and the window takes no parameter.
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            HUB_CLASS,
            PCWSTR::null(),
            WINDOW_STYLE::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(instance()),
            None,
        )
    }?;
    Ok(window.into())
}

/// Wakes the event loop whose own window is `hub`, from any thread.
pub(super) fn wake(hub: Handle) {
    // SAFETY: the message holds no pointer. It fails once the loop ended.
    let posted = unsafe { PostMessageW(Some(hub.raw()), WM_WAKE, WPARAM(0), LPARAM(0)) };
    if let Err(error) = posted {
        log::debug!("the event loop was not woken: {error}");
    }
}

/// Wakes the event loop whose own window is `hub` at `deadline`, or some
/// milliseconds after, while a loop of the system's runs. Without one it is
/// left to sleep.
pub(super) fn wake_at(hub: Handle, deadline: Option<Instant>) {
    let Some(deadline) = deadline else {
        stop_timer(hub);
        return;
    };
    let left = deadline.saturating_duration_since(Instant::now());
    let millis = u32::try_from(left.as_nanos().div_ceil(1_000_000)).unwrap_or(u32::MAX);
    // SAFETY: a timer that sends messages, with no function to call.
    unsafe { SetTimer(Some(hub.raw()), WAKE_TIMER, millis, None) };
}

/// Stops the timer of `hub`, if it is set.
fn stop_timer(hub: Handle) {
    // SAFETY: takes numbers only; failing means there is no timer.
    let _ = unsafe { KillTimer(Some(hub.raw()), WAKE_TIMER) };
}

/// Hands every waiting message to its window. Those to `hub` were only to
/// wake the event loop, which is awake. The timer is for a window that
/// starts a loop of the system's at one, from where nothing comes back.
pub(super) fn dispatch_waiting(hub: Handle) {
    wake_at(hub, Some(Instant::now()));
    while let Some(message) = next_message(None, 0, 0) {
        if message.hwnd == hub.raw() {
            continue;
        }
        // SAFETY: the message is one Windows gave, unchanged.
        unsafe {
            let _ = TranslateMessage(&raw const message);
            DispatchMessageW(&raw const message);
        }
    }
    stop_timer(hub);
}

/// Takes out the next waiting message to `window`, or to any, of the kinds
/// `first` to `last`, or of any when both are 0.
fn next_message(window: Option<HWND>, first: u32, last: u32) -> Option<MSG> {
    let mut message = MSG::default();
    // SAFETY: `message` is written to during the call only.
    let is_there = unsafe { PeekMessageW(&raw mut message, window, first, last, PM_REMOVE) };
    is_there.as_bool().then_some(message)
}

/// The displays there are now.
pub(super) fn monitors() -> Vec<Monitor> {
    /// Adds `monitor` to the list behind `found`.
    unsafe extern "system" fn add(monitor: HMONITOR, _: HDC, _: *mut RECT, found: LPARAM) -> BOOL {
        // SAFETY: called only during the call below, which passes the list
        // and does not touch it meanwhile.
        let found = unsafe { &mut *(found.0 as *mut Vec<HMONITOR>) };
        found.push(monitor);
        BOOL::from(true)
    }
    let mut found: Vec<HMONITOR> = Vec::new();
    // SAFETY: `add` gets the list as it expects, for the call only.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), LPARAM(&raw mut found as isize)) };
    found.into_iter().filter_map(window::describe).collect()
}
