//! The end of the session as Windows tells it: to each window at the top,
//! waiting for each to return. A hidden window on a thread of its own hears
//! it, so that the app can go on drawing and save meanwhile.

use std::cell::OnceCell;
use std::ptr;
use std::thread;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GWLP_WNDPROC, GetMessageW, MSG,
    SetWindowLongPtrW, WM_ENDSESSION, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows_sys::core::{PCWSTR, w};

// ========================================================================
// Constants
// ========================================================================

/// A kind of window every program has, whose messages are taken over.
const CLASS: PCWSTR = w!("STATIC");

// ========================================================================
// Data Structures
// ========================================================================

thread_local! {
    /// What the thread's window calls as the session ends.
    static HOLD_UP: OnceCell<Box<dyn Fn()>> = const { OnceCell::new() };
}

// ========================================================================
// Functions
// ========================================================================

/// Calls `hold_up` at each end of the session, which waits for it to return.
pub(super) fn watch(hold_up: impl Fn() + Send + 'static) {
    thread::spawn(move || {
        HOLD_UP.with(|held| {
            // The thread is new, so nothing is there yet.
            let _ = held.set(Box::new(hold_up));
        });
        if open_window() {
            follow_messages();
        } else {
            log::warn!("Windows opened no window to hear of the end of the session");
        }
    });
}

/// Opens the hidden window of this thread, and says whether it did.
#[allow(unsafe_code)]
fn open_window() -> bool {
    // SAFETY: the class is one of the system's, and the window takes no
    // parameter; the procedure has the type the system calls it by.
    unsafe {
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CLASS,
            ptr::null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null(),
        );
        if window.is_null() {
            return false;
        }
        SetWindowLongPtrW(window, GWLP_WNDPROC, procedure as *const () as isize);
    }
    true
}

/// Has the window of this thread get its messages, for the life of the
/// program.
#[allow(unsafe_code)]
fn follow_messages() {
    let mut message = MSG::default();
    // SAFETY: the message is only written to, then read; it is this thread's
    // own window it goes to.
    unsafe {
        while GetMessageW(&raw mut message, ptr::null_mut(), 0, 0) > 0 {
            DispatchMessageW(&raw const message);
        }
    }
}

/// What the window does with each message.
// SAFETY: called by the system only, with what belongs to its message.
#[allow(unsafe_code)]
unsafe extern "system" fn procedure(
    window: HWND,
    kind: u32,
    first: WPARAM,
    second: LPARAM,
) -> LRESULT {
    if kind == WM_ENDSESSION {
        // Zero when the user called the end off.
        if first != 0 {
            HOLD_UP.with(|held| {
                if let Some(hold_up) = held.get() {
                    hold_up();
                }
            });
        }
        return 0;
    }
    // SAFETY: hands on the message as it came.
    unsafe { DefWindowProcW(window, kind, first, second) }
}
