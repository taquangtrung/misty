//! What Windows does with a window, and says of one.

use std::ffi::c_void;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_BB_BLURREGION, DWM_BB_ENABLE, DWM_BLURBEHIND, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DWMWINDOWATTRIBUTE, DwmEnableBlurBehindWindow,
    DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, CreateRectRgn, CreateRoundRectRgn, DeleteObject, GetMonitorInfoW, HMONITOR,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect, MonitorFromWindow, ScreenToClient,
    SetWindowRgn, ValidateRect,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Ole::RevokeDragDrop;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, ReleaseCapture, SendInput,
    VK_LMENU,
};
use windows::Win32::UI::Shell::{ITaskbarList, TaskbarList};
use windows::Win32::UI::WindowsAndMessaging::{
    CW_USEDEFAULT, CreateIcon, CreateWindowExW, DestroyIcon, DestroyWindow, FLASHW_TIMERNOFG,
    FLASHW_TRAY, FLASHWINFO, FlashWindowEx, GWL_EXSTYLE, GWL_STYLE, GetClientRect, GetCursorPos,
    GetWindowLongPtrW, GetWindowPlacement, GetWindowRect, HICON, HTBOTTOM, HTBOTTOMLEFT,
    HTBOTTOMRIGHT, HTCAPTION, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, HWND_NOTOPMOST,
    HWND_TOP, HWND_TOPMOST, ICON_BIG, ICON_SMALL, IsIconic, IsWindowVisible, IsZoomed, LWA_ALPHA,
    PostMessageW, SC_KEYMENU, SET_WINDOW_POS_FLAGS, SW_HIDE, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE,
    SW_SHOW, SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SendMessageW, SetForegroundWindow, SetLayeredWindowAttributes, SetWindowLongPtrW,
    SetWindowPlacement, SetWindowPos, SetWindowTextW, ShowWindow, WINDOW_EX_STYLE, WINDOW_STYLE,
    WINDOWPLACEMENT, WM_NCLBUTTONDOWN, WM_SETICON, WM_SYSCOMMAND, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_MAXIMIZEBOX, WS_OVERLAPPEDWINDOW,
    WS_POPUP, WS_THICKFRAME,
};
use windows::core::{BOOL, HSTRING, PCWSTR, w};

use super::super::super::popup_place::Area;
use super::super::super::{
    ColorScheme, IconPixels, Monitor, PhysicalPosition, PhysicalSize, ResizeDirection, SystemError,
};
use super::{Handle, WINDOW_CLASS, drop, instance};

// ========================================================================
// Constants
// ========================================================================

/// The dots per inch at which a logical pixel is a physical one.
const DOTS_AT_SCALE_ONE: f64 = 96.0;

/// How many bytes a pixel of an icon takes.
const BYTES_PER_PIXEL: usize = 4;

// ========================================================================
// Data Structures
// ========================================================================

/// The part of a window the user takes hold of.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Grip {
    Edge(ResizeDirection),
    Title,
}

/// A picture for windows, let go of when dropped.
#[derive(Debug)]
pub(crate) struct Icon(isize);

/// Where a window is and how it looks, to put it back so.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Placement {
    place: WINDOWPLACEMENT,
    style: isize,
}

/// How a window is shown.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Showing {
    /// As it was when it was hidden.
    AsBefore,
    Hidden,
    /// Without the keyboard.
    Inactive,
    Maximized,
    Minimized,
    Normal,
}

// ========================================================================
// Icon Implementations
// ========================================================================

impl Icon {
    /// An icon of `pixels`.
    pub(crate) fn new(pixels: &IconPixels) -> Result<Self, SystemError> {
        let count = pixels.width as usize * pixels.height as usize;
        if count == 0 || pixels.rgba.len() != count * BYTES_PER_PIXEL {
            return Err("an icon needs four bytes for each of its pixels".into());
        }
        let (width, height) = (pixels.width.cast_signed(), pixels.height.cast_signed());
        let (rgba, _) = pixels.rgba.as_chunks::<BYTES_PER_PIXEL>();
        let bgra: Vec<u8> = rgba
            .iter()
            .flat_map(|[r, g, b, a]| [*b, *g, *r, *a])
            .collect();
        // One bit per pixel in whole pairs of bytes: none masked, as the
        // pixels have their own transparency.
        let mask = vec![0; pixels.width.div_ceil(16) as usize * 2 * pixels.height as usize];
        // SAFETY: both pictures are as large as the size and depth say.
        let icon = unsafe {
            CreateIcon(
                Some(instance()),
                width,
                height,
                1,
                32,
                mask.as_ptr(),
                bgra.as_ptr(),
            )
        }?;
        Ok(Self(icon.0 as isize))
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: the icon is this one's, and no window shows it by now.
        let _ = unsafe { DestroyIcon(HICON(self.0 as *mut c_void)) };
    }
}

// ========================================================================
// Placement Implementations
// ========================================================================

impl Placement {
    /// Has the window come back as one the user may resize, or not.
    pub(crate) fn set_resizable(&mut self, resizable: bool) {
        self.style = style_for(self.style, resizable);
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The window style `style` with what the user resizes and maximizes a
/// window by, or without.
fn style_for(style: isize, resizable: bool) -> isize {
    let grips = (WS_THICKFRAME | WS_MAXIMIZEBOX).0 as isize;
    match resizable {
        true => style | grips,
        false => style & !grips,
    }
}

/// Logs that `doing` was refused, if it was.
fn note(doing: &str, done: windows::core::Result<()>) {
    if let Err(error) = done {
        log::debug!("Windows refused {doing}: {error}");
    }
}

// ------------------------------------------------------------------------
// Opening and closing
// ------------------------------------------------------------------------

/// Opens a hidden window named `title`, which things can be dropped on, and
/// which stays above `owner` where it has one.
pub(crate) fn open_window(
    title: &str,
    on_top: bool,
    owner: Option<Handle>,
) -> Result<Handle, SystemError> {
    let look = match on_top {
        true => WS_EX_TOPMOST,
        false => WINDOW_EX_STYLE::default(),
    };
    // SAFETY: the class is registered, the title lives through the call, the
    // owner is one of this thread's, and the window takes no parameter.
    let window: Handle = unsafe {
        CreateWindowExW(
            look,
            WINDOW_CLASS,
            &HSTRING::from(title),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            owner.map(Handle::raw),
            None,
            Some(instance()),
            None,
        )
    }?
    .into();
    note("drops on a window", drop::watch(window));
    Ok(window)
}

/// Opens a hidden window without a frame that stays above `owner` and is on
/// no list of windows.
pub(crate) fn open_popup(owner: Handle) -> Result<Handle, SystemError> {
    open_frameless(WINDOW_EX_STYLE::default(), Some(owner))
}

/// Opens a hidden window without a frame that stays above all, and under
/// which the pointer finds the others.
pub(crate) fn open_label() -> Result<Handle, SystemError> {
    let window = open_frameless(WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT, None)?;
    // SAFETY: takes numbers only. It is shown only once it was told how
    // much of it is to be seen: all.
    let seen = unsafe { SetLayeredWindowAttributes(window.raw(), COLORREF(0), 255, LWA_ALPHA) };
    note("a label", seen);
    Ok(window)
}

/// Opens a hidden window without a frame that never takes the keyboard.
fn open_frameless(look: WINDOW_EX_STYLE, owner: Option<Handle>) -> Result<Handle, SystemError> {
    // SAFETY: the class is registered, the owner one of this thread's, and
    // the window takes no parameter.
    let window = unsafe {
        CreateWindowExW(
            look | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            WINDOW_CLASS,
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            owner.map(Handle::raw),
            None,
            Some(instance()),
            None,
        )
    }?;
    Ok(window.into())
}

/// Closes `window`.
pub(crate) fn close(window: Handle) {
    // SAFETY: both take a window of this thread or fail; one nothing can be
    // dropped on fails the first.
    unsafe {
        let _ = RevokeDragDrop(window.raw());
        note("closing a window", DestroyWindow(window.raw()));
    }
}

// ------------------------------------------------------------------------
// What a window is
// ------------------------------------------------------------------------

/// The size of `window` without its frame.
pub(crate) fn inner_size(window: Handle) -> PhysicalSize<u32> {
    let mut area = RECT::default();
    // SAFETY: `area` is written to during the call only.
    note("a size", unsafe {
        GetClientRect(window.raw(), &raw mut area)
    });
    size_of_area(area)
}

/// Whether `window` fills the desktop.
pub(crate) fn is_maximized(window: Handle) -> bool {
    // SAFETY: only takes the window.
    unsafe { IsZoomed(window.raw()) }.as_bool()
}

/// Whether `window` is minimized.
pub(crate) fn is_minimized(window: Handle) -> bool {
    // SAFETY: only takes the window.
    unsafe { IsIconic(window.raw()) }.as_bool()
}

/// Where the outer top left corner of `window` is on the desktop.
pub(crate) fn outer_position(window: Handle) -> PhysicalPosition<i32> {
    let area = outer_area(window);
    PhysicalPosition::new(area.left, area.top)
}

/// Where the content of `window` is on the desktop.
pub(crate) fn content_position(window: Handle) -> PhysicalPosition<i32> {
    let mut corner = POINT::default();
    // SAFETY: `corner` is written to during the call only.
    let _ = unsafe { ClientToScreen(window.raw(), &raw mut corner) };
    PhysicalPosition::new(corner.x, corner.y)
}

/// Where the pointer is on the desktop.
pub(crate) fn pointer_on_desktop() -> (i32, i32) {
    let mut pointer = POINT::default();
    // SAFETY: `pointer` is written to during the call only.
    note("the pointer's place", unsafe {
        GetCursorPos(&raw mut pointer)
    });
    (pointer.x, pointer.y)
}

/// Where the pointer is in `window`, or past its edges.
pub(crate) fn pointer_in(window: Handle) -> (i32, i32) {
    let (x, y) = pointer_on_desktop();
    in_window(window.raw(), x, y)
}

/// Where `window` is on the desktop, its frame included.
fn outer_area(window: Handle) -> RECT {
    let mut area = RECT::default();
    // SAFETY: `area` is written to during the call only.
    note("a position", unsafe {
        GetWindowRect(window.raw(), &raw mut area)
    });
    area
}

/// The physical pixels per logical pixel of `window`.
pub(crate) fn scale_factor(window: Handle) -> f64 {
    // SAFETY: only takes the window, and gives 0 for one that is gone.
    let dots = unsafe { GetDpiForWindow(window.raw()) };
    match dots {
        0 => 1.0,
        dots => scale_of(dots),
    }
}

/// The scale of `dots` per inch.
pub(super) fn scale_of(dots: u32) -> f64 {
    f64::from(dots) / DOTS_AT_SCALE_ONE
}

/// `size` with the frame Windows draws around `window`.
pub(crate) fn with_frame(window: Handle, size: PhysicalSize<u32>) -> PhysicalSize<u32> {
    let mut area = RECT {
        bottom: size.height.cast_signed(),
        left: 0,
        right: size.width.cast_signed(),
        top: 0,
    };
    // SAFETY: takes numbers, and `area` for the call only.
    let adjusted = unsafe {
        let style = WINDOW_STYLE(GetWindowLongPtrW(window.raw(), GWL_STYLE) as u32);
        let look = WINDOW_EX_STYLE(GetWindowLongPtrW(window.raw(), GWL_EXSTYLE) as u32);
        let dots = GetDpiForWindow(window.raw());
        AdjustWindowRectExForDpi(&raw mut area, style, false, look, dots)
    };
    note("a frame's size", adjusted);
    size_of_area(area)
}

/// The size of `area`.
fn size_of_area(area: RECT) -> PhysicalSize<u32> {
    let length = |from: i32, to: i32| u32::try_from(to - from).unwrap_or(0);
    PhysicalSize::new(length(area.left, area.right), length(area.top, area.bottom))
}

/// Where `window` is and how it looks now.
pub(crate) fn placement(window: Handle) -> Placement {
    let mut place = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..WINDOWPLACEMENT::default()
    };
    // SAFETY: `place` says how large it is, and is written to during the
    // call only; the style is a number.
    let style = unsafe {
        note("a place", GetWindowPlacement(window.raw(), &raw mut place));
        GetWindowLongPtrW(window.raw(), GWL_STYLE)
    };
    Placement { place, style }
}

// ------------------------------------------------------------------------
// Moving and showing
// ------------------------------------------------------------------------

/// Moves and sizes `window`, apart from what `flags` leave as it is.
fn arrange(window: Handle, area: RECT, flags: SET_WINDOW_POS_FLAGS) {
    let size = size_of_area(area);
    // SAFETY: takes numbers only.
    let done = unsafe {
        SetWindowPos(
            window.raw(),
            Some(HWND_TOP),
            area.left,
            area.top,
            size.width.cast_signed(),
            size.height.cast_signed(),
            flags | SWP_NOACTIVATE | SWP_NOZORDER,
        )
    };
    note("a move", done);
}

/// Moves and sizes `window` to `area` of the desktop, frame included.
pub(crate) fn place(window: Handle, area: RECT) {
    arrange(window, area, SET_WINDOW_POS_FLAGS::default());
}

/// Moves the outer top left corner of `window` to `position`.
pub(crate) fn move_to(window: Handle, position: PhysicalPosition<i32>) {
    let area = RECT {
        left: position.x,
        top: position.y,
        ..RECT::default()
    };
    arrange(window, area, SWP_NOSIZE);
}

/// Puts the popup `window`, `size` large, at `position` of the desktop.
pub(crate) fn arrange_popup(
    window: Handle,
    position: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
) {
    let area = RECT {
        bottom: position.y + size.height.cast_signed(),
        left: position.x,
        right: position.x + size.width.cast_signed(),
        top: position.y,
    };
    place(window, area);
}

/// Makes `window` `size` large, its frame included, which it is asked for
/// anew.
pub(crate) fn set_outer_size(window: Handle, size: PhysicalSize<u32>) {
    let area = RECT {
        bottom: size.height.cast_signed(),
        left: 0,
        right: size.width.cast_signed(),
        top: 0,
    };
    arrange(window, area, SWP_NOMOVE | SWP_FRAMECHANGED);
}

/// Keeps `window` above the others, or no longer.
pub(crate) fn set_on_top(window: Handle, on_top: bool) {
    let after = match on_top {
        true => HWND_TOPMOST,
        false => HWND_NOTOPMOST,
    };
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
    // SAFETY: takes numbers only.
    let done = unsafe { SetWindowPos(window.raw(), Some(after), 0, 0, 0, 0, flags) };
    note("a place above others", done);
}

/// Lets the user resize and maximize `window`, or not; its content keeps
/// its size.
pub(crate) fn set_resizable(window: Handle, resizable: bool) {
    // SAFETY: takes numbers only; Windows is told below that the frame is
    // another.
    unsafe {
        let style = GetWindowLongPtrW(window.raw(), GWL_STYLE);
        SetWindowLongPtrW(window.raw(), GWL_STYLE, style_for(style, resizable));
    }
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED;
    arrange(window, RECT::default(), flags);
}

/// Flashes the task bar entry of `window` until it comes to the front.
pub(crate) fn flash(window: Handle) {
    let flash = FLASHWINFO {
        cbSize: size_of::<FLASHWINFO>() as u32,
        dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
        hwnd: window.raw(),
        ..FLASHWINFO::default()
    };
    // SAFETY: what is read is as large as it says; it gives whether the
    // window was in front before.
    let _ = unsafe { FlashWindowEx(&raw const flash) };
}

/// Shows `window` as `showing` says.
pub(crate) fn show(window: Handle, showing: Showing) {
    let command = match showing {
        Showing::AsBefore => SW_SHOW,
        Showing::Hidden => SW_HIDE,
        Showing::Inactive => SW_SHOWNOACTIVATE,
        Showing::Maximized => SW_MAXIMIZE,
        Showing::Minimized => SW_MINIMIZE,
        Showing::Normal => SW_RESTORE,
    };
    // SAFETY: only takes the window; it gives whether that was shown before.
    let _ = unsafe { ShowWindow(window.raw(), command) };
}

/// Covers the display `window` is on with it, without its frame.
pub(crate) fn fill_screen(window: Handle) {
    // SAFETY: takes the window, and gives a display in any case.
    let monitor = unsafe { MonitorFromWindow(window.raw(), MONITOR_DEFAULTTONEAREST) };
    let Some(info) = monitor_info(monitor) else {
        return;
    };
    // SAFETY: takes numbers only; Windows needs to know the frame is gone
    // before it is asked how large that is.
    unsafe {
        let style = GetWindowLongPtrW(window.raw(), GWL_STYLE);
        let frame = WS_OVERLAPPEDWINDOW.0 as isize;
        SetWindowLongPtrW(window.raw(), GWL_STYLE, style & !frame);
    }
    arrange(window, info.rcMonitor, SWP_FRAMECHANGED);
}

/// Puts `window` back to `before`; one that is hidden stays so.
pub(crate) fn put_back(window: Handle, before: &Placement) {
    let mut place = before.place;
    let frame = WS_OVERLAPPEDWINDOW.0 as isize;
    // SAFETY: takes numbers and the place, which is only read.
    unsafe {
        if !IsWindowVisible(window.raw()).as_bool() {
            place.showCmd = SW_HIDE.0.cast_unsigned();
        }
        let style = GetWindowLongPtrW(window.raw(), GWL_STYLE);
        let style = (style & !frame) | (before.style & frame);
        SetWindowLongPtrW(window.raw(), GWL_STYLE, style);
        note(
            "a place",
            SetWindowPlacement(window.raw(), &raw const place),
        );
    }
    arrange(
        window,
        RECT::default(),
        SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED,
    );
}

/// Raises `window` and gives it the keyboard.
pub(crate) fn raise(window: Handle) {
    if is_minimized(window) {
        show(window, Showing::Normal);
    }
    // SAFETY: only takes the window.
    let come_forward = || unsafe { SetForegroundWindow(window.raw()) }.as_bool();
    if come_forward() {
        return;
    }
    // Windows lets a program in the background come forward only if the user
    // did something in it last, which a press of Alt passes for.
    let press = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                dwFlags: flags,
                wVk: VK_LMENU,
                ..KEYBDINPUT::default()
            },
        },
    };
    let presses = [press(Default::default()), press(KEYEVENTF_KEYUP)];
    // SAFETY: the presses are whole and only read.
    unsafe { SendInput(&presses, size_of::<INPUT>() as i32) };
    if !come_forward() {
        log::debug!("Windows kept a window from coming forward");
    }
}

/// Has Windows go on with the press held on `window`, as one on `grip`.
pub(crate) fn take_hold(window: Handle, grip: Grip) {
    let part = match grip {
        Grip::Edge(ResizeDirection::East) => HTRIGHT,
        Grip::Edge(ResizeDirection::North) => HTTOP,
        Grip::Edge(ResizeDirection::NorthEast) => HTTOPRIGHT,
        Grip::Edge(ResizeDirection::NorthWest) => HTTOPLEFT,
        Grip::Edge(ResizeDirection::South) => HTBOTTOM,
        Grip::Edge(ResizeDirection::SouthEast) => HTBOTTOMRIGHT,
        Grip::Edge(ResizeDirection::SouthWest) => HTBOTTOMLEFT,
        Grip::Edge(ResizeDirection::West) => HTLEFT,
        Grip::Title => HTCAPTION,
    };
    let (x, y) = pointer_on_desktop();
    // SAFETY: the message holds no pointer. It is posted, as Windows answers
    // it only once the user lets go.
    unsafe {
        let _ = ReleaseCapture();
        let at = (y as u16 as isize) << 16 | x as u16 as isize;
        let part = WPARAM(part as usize);
        let posted = PostMessageW(Some(window.raw()), WM_NCLBUTTONDOWN, part, LPARAM(at));
        note("a hold", posted);
    }
}

/// Opens the menu of the title bar of `window`.
pub(crate) fn open_system_menu(window: Handle) {
    let (command, key) = (WPARAM(SC_KEYMENU as usize), LPARAM(b' '.into()));
    // SAFETY: the message holds no pointer.
    let posted = unsafe { PostMessageW(Some(window.raw()), WM_SYSCOMMAND, command, key) };
    note("a window menu", posted);
}

// ------------------------------------------------------------------------
// Looks
// ------------------------------------------------------------------------

/// Notes that `window` is going to be drawn, all of it.
pub(crate) fn accept_drawing(window: Handle) {
    // SAFETY: takes the window, and no area for all of it.
    let _ = unsafe { ValidateRect(Some(window.raw()), None) };
}

/// Names `window` `title`.
pub(crate) fn set_title(window: Handle, title: &str) {
    // SAFETY: the title lives through the call.
    let named = unsafe { SetWindowTextW(window.raw(), &HSTRING::from(title)) };
    note("a title", named);
}

/// Shows `icon` for `window`, or the system's default.
pub(crate) fn set_icon(window: Handle, icon: Option<&Icon>) {
    let icon = LPARAM(icon.map_or(0, |icon| icon.0));
    for size in [ICON_SMALL, ICON_BIG] {
        // SAFETY: the icon is one of Windows' own, kept while it is shown.
        unsafe {
            SendMessageW(
                window.raw(),
                WM_SETICON,
                Some(WPARAM(size as usize)),
                Some(icon),
            )
        };
    }
}

/// Takes `window` off the task bar, which has to be shown.
pub(crate) fn leave_taskbar(window: Handle) {
    // SAFETY: the thread is ready for such objects, and this one is let go
    // of here.
    let left = unsafe {
        CoCreateInstance::<_, ITaskbarList>(&TaskbarList, None, CLSCTX_INPROC_SERVER).and_then(
            |bar| {
                bar.HrInit()?;
                bar.DeleteTab(window.raw())
            },
        )
    };
    note("leaving the task bar", left);
}

/// Has Windows 11 round the corners of `window`; Windows 10 cannot.
pub(crate) fn round_corners(window: Handle) {
    set_attribute(window, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0);
}

/// Cuts the corners of `window`, `size` large, as round as `radius`.
pub(crate) fn cut_corners(window: Handle, size: PhysicalSize<u32>, radius: f64) {
    let across = (2.0 * radius).round() as i32;
    if across == 0 {
        return;
    }
    // The region ends before the edges it is given.
    let (right, bottom) = (size.width.cast_signed() + 1, size.height.cast_signed() + 1);
    // SAFETY: takes numbers; the window owns the region once it has it, and
    // else it is let go of here.
    unsafe {
        let shape = CreateRoundRectRgn(0, 0, right, bottom, across, across);
        if SetWindowRgn(window.raw(), Some(shape), true) == 0 {
            let _ = DeleteObject(shape.into());
        }
    }
}

/// Draws the title bar of `window` as `scheme` has it.
pub(crate) fn set_scheme(window: Handle, scheme: ColorScheme) {
    let is_dark = scheme == ColorScheme::Dark;
    set_attribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE, is_dark.into());
}

/// Sets `attribute` of `window`, one whose value is a number.
fn set_attribute(window: Handle, attribute: DWMWINDOWATTRIBUTE, value: i32) {
    let from = (&raw const value).cast::<c_void>();
    // SAFETY: the value is as large as said, and read during the call only.
    let done =
        unsafe { DwmSetWindowAttribute(window.raw(), attribute, from, size_of::<i32>() as u32) };
    note("a look", done);
}

/// Whether what is left transparent in `window` shows the desktop.
pub(crate) fn set_transparent(window: Handle, transparent: bool) {
    // SAFETY: makes a region of its own, empty so nothing is blurred, and
    // lets go of it after the call that reads it.
    unsafe {
        let region = CreateRectRgn(0, 0, -1, -1);
        let blur = DWM_BLURBEHIND {
            dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
            fEnable: BOOL::from(transparent),
            hRgnBlur: region,
            fTransitionOnMaximized: BOOL::from(false),
        };
        let done = DwmEnableBlurBehindWindow(window.raw(), &raw const blur);
        note("transparency", done);
        let _ = DeleteObject(region.into());
    }
}

/// The user's choice of light or dark windows, light where there is none.
pub(crate) fn color_scheme() -> ColorScheme {
    let mut is_light = 1_u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: the value is as large as said, and written to during the call
    // only; the names are static.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut is_light).cast::<c_void>()),
            Some(&raw mut size),
        )
    };
    match read.is_ok() && is_light == 0 {
        true => ColorScheme::Dark,
        false => ColorScheme::Light,
    }
}

// ------------------------------------------------------------------------
// Displays
// ------------------------------------------------------------------------

/// `monitor` as this layer has it, or `None` once it is unplugged.
pub(super) fn describe(monitor: HMONITOR) -> Option<Monitor> {
    let area = monitor_info(monitor)?.rcMonitor;
    let (mut across, mut down) = (0, 0);
    // SAFETY: both numbers are written to during the call only.
    let dots =
        unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &raw mut across, &raw mut down) };
    Some(Monitor {
        position: PhysicalPosition::new(area.left, area.top),
        scale_factor: dots.map_or(1.0, |()| scale_of(across)),
        size: size_of_area(area),
    })
}

/// The part of the display `anchor` is on that a popup has room in.
pub(crate) fn room_around(anchor: Area) -> Area {
    let area = RECT {
        bottom: anchor.bottom,
        left: anchor.left,
        right: anchor.right,
        top: anchor.top,
    };
    // There is always one; without, the popup is not held anywhere.
    let room = desktop_around(&area).unwrap_or(RECT {
        bottom: i32::from(i16::MAX),
        left: 0,
        right: i32::from(i16::MAX),
        top: 0,
    });
    Area {
        bottom: room.bottom,
        left: room.left,
        right: room.right,
        top: room.top,
    }
}

/// The part of the display `area` is mostly on that the task bar leaves.
pub(super) fn desktop_around(area: &RECT) -> Option<RECT> {
    // SAFETY: the area is only read, and a display given in any case.
    let monitor = unsafe { MonitorFromRect(area, MONITOR_DEFAULTTONEAREST) };
    monitor_info(monitor).map(|info| info.rcWork)
}

/// What Windows knows of `monitor`.
fn monitor_info(monitor: HMONITOR) -> Option<MONITORINFO> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..MONITORINFO::default()
    };
    // SAFETY: `info` says how large it is, and is written to during the call
    // only.
    let is_known = unsafe { GetMonitorInfoW(monitor, &raw mut info) };
    is_known.as_bool().then_some(info)
}

/// The place of `x`, `y` of the desktop in `window`.
pub(super) fn in_window(window: HWND, x: i32, y: i32) -> (i32, i32) {
    let mut point = POINT { x, y };
    // SAFETY: `point` is written to during the call only.
    let _ = unsafe { ScreenToClient(window, &raw mut point) };
    (point.x, point.y)
}
