//! A window of AppKit's.

use std::ptr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dispatch2::MainThreadBound;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSApplication, NSColor, NSFloatingWindowLevel, NSNormalWindowLevel, NSRequestUserAttentionType,
    NSWindow, NSWindowButton, NSWindowLevel, NSWindowStyleMask, NSWindowTabbingMode,
    NSWindowTitleVisibility,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};

use super::super::{
    ColorScheme, CursorIcon, IconPixels, LogicalPosition, LogicalSize, OptionAsAlt,
    PhysicalPosition, PhysicalSize, PointerButton, ResizeDirection, SizeLimits, WindowAttributes,
    WindowEvent, WindowId,
};
use super::app::main_thread;
use super::desktop;
use super::event_loop::Client;
use super::pointer;
use super::view::{self, Part, View};
use super::window_class::{self, WindowClass, WindowDelegate};

// ========================================================================
// Data Structures
// ========================================================================

/// An open window, closed when dropped.
#[derive(Debug)]
pub(crate) struct Window(pub(super) Arc<Surface>);

/// Names one window of AppKit's while it is open.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Handle(usize);

/// A window of AppKit's with what is in it, closed when dropped, whichever
/// thread that is on.
#[derive(Debug)]
pub(super) struct Native(MainThreadBound<Parts>);

/// What a window is made of.
struct Parts {
    /// The window itself refers to it only for as long as it is there.
    _delegate: Retained<WindowDelegate>,
    view: Retained<View>,
    window: Retained<WindowClass>,
}

/// What a window shares with the event loop.
#[derive(Debug)]
pub(super) struct Surface {
    pub(super) handle: Handle,
    native: Native,
    /// The window it belongs to.
    parent: Option<Handle>,
    status: Mutex<Status>,
}

/// Where the pointer is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PointerPlace {
    /// The window it is over, this one or a popup.
    pub(super) over: Handle,
    /// Where in this one.
    pub(super) position: PhysicalPosition<f64>,
}

/// Whether a window fills the screen, which AppKit takes its time over.
#[derive(Debug, Default)]
struct Fullscreen {
    /// Whether it does, or will once it has changed.
    is_on: bool,
    /// Whether it is changing.
    is_changing: bool,
    /// What was asked for while it was changing.
    wanted: Option<bool>,
}

/// What is known of a window now.
#[derive(Debug)]
pub(super) struct Status {
    /// The buttons held that were pressed over it.
    pub(super) buttons: Vec<PointerButton>,
    pub(super) cursor: CursorIcon,
    pub(super) focused: bool,
    fullscreen: Fullscreen,
    pub(super) ime_allowed: bool,
    /// How far above others it is.
    level: NSWindowLevel,
    pub(super) option_as_alt: OptionAsAlt,
    /// Where the pointer is in it or a popup of it, if it is.
    pub(super) pointer: Option<PointerPlace>,
    /// Where its corner was when it was last told.
    position: PhysicalPosition<i32>,
    /// Whether it is to be drawn.
    pub(super) redraw: bool,
    /// Where a window without a frame goes back to from filling the desktop,
    /// while it does.
    restored: Option<NSRect>,
    /// The frame it has except while it fills the screen.
    restored_style: Option<NSWindowStyleMask>,
    pub(super) scale_factor: f64,
    pub(super) scheme: ColorScheme,
    /// Its size without the frame.
    pub(super) size: PhysicalSize<u32>,
    /// Whether it is to leave the keyboard where it is as it is first shown.
    stays_behind: bool,
    /// Where text is typed in it.
    pub(super) text_area: Option<(PhysicalPosition<f32>, PhysicalSize<f32>)>,
}

// ========================================================================
// Window Implementations
// ========================================================================

impl Window {
    // --------------------------------------------------------------------
    // What it is
    // --------------------------------------------------------------------

    /// The user's choice of light or dark windows.
    pub(crate) fn color_scheme(&self) -> Option<ColorScheme> {
        Some(self.0.status().scheme)
    }

    /// Whether it has the keyboard.
    pub(crate) fn has_focus(&self) -> bool {
        self.0.status().focused
    }

    /// Its name.
    pub(crate) fn id(&self) -> WindowId {
        self.0.handle.name()
    }

    /// Its size without the frame.
    pub(crate) fn inner_size(&self) -> PhysicalSize<u32> {
        self.0.status().size
    }

    /// Whether it fills the screen, covering the menu bar and the Dock.
    pub(crate) fn is_fullscreen(&self) -> bool {
        self.0.status().fullscreen.is_on
    }

    /// Whether it is shown. Only over one that is can a popup open.
    pub(crate) fn is_on_screen(&self) -> bool {
        self.0.window().isVisible()
    }

    /// Whether it fills the desktop.
    pub(crate) fn is_maximized(&self) -> bool {
        let window = self.0.window();
        match window.styleMask().contains(NSWindowStyleMask::Titled) {
            true => !self.is_fullscreen() && window.isZoomed(),
            false => self.0.status().restored.is_some(),
        }
    }

    /// Where its outer top left corner is.
    pub(crate) fn outer_position(&self) -> Option<PhysicalPosition<i32>> {
        Some(self.0.corner())
    }

    /// Its physical pixels per logical pixel.
    pub(crate) fn scale_factor(&self) -> f64 {
        self.0.status().scale_factor
    }

    // --------------------------------------------------------------------
    // Drawing
    // --------------------------------------------------------------------

    /// macOS has no word on when to draw next: presenting waits instead.
    pub(crate) fn pre_present_notify(&self) {}

    /// Asks for an event to draw it.
    pub(crate) fn request_redraw(&self) {
        self.0.status().redraw = true;
    }

    // --------------------------------------------------------------------
    // What is asked of it
    // --------------------------------------------------------------------

    /// Lets the user move it with the pointer, whose button is down. Does
    /// nothing when none is.
    pub(crate) fn drag(&self) {
        let is_held = self.0.status().buttons.contains(&PointerButton::Left);
        let press = self.0.view().press().filter(|_| is_held);
        if let Some(press) = press {
            self.0.window().performWindowDragWithEvent(&press);
            // The release is the drag's.
            if let Some(client) = Client::of_thread() {
                client.lose_pointer(&self.0);
            }
        }
    }

    /// Nothing: macOS has the user resize a window by its edges itself, also
    /// one without a frame, and no app can start it.
    pub(crate) fn drag_resize(&self, edge: ResizeDirection) {
        log::debug!("macOS resizes a window itself, not from {edge:?}");
    }

    /// Raises it and gives it the keyboard.
    pub(crate) fn focus(&self) {
        let window = self.0.window();
        if window.isMiniaturized() {
            window.deminiaturize(None);
        }
        // What replaces it only asks, and the user may be in another app.
        #[allow(deprecated)]
        NSApplication::sharedApplication(main_thread()).activateIgnoringOtherApps(true);
        window.makeKeyAndOrderFront(None);
    }

    /// MacOS has the app ask, not a window.
    pub(crate) fn keep_awake(&self, _awake: bool) {}

    /// Minimizes it.
    pub(crate) fn minimize(&self) {
        self.0.window().miniaturize(None);
    }

    /// Bounces the app's icon in the Dock once, unless the user is in the app.
    pub(crate) fn request_attention(&self) {
        NSApplication::sharedApplication(main_thread())
            .requestUserAttention(NSRequestUserAttentionType::InformationalRequest);
    }

    /// Gives it `size` without the frame, its top left corner kept.
    pub(crate) fn resize(&self, size: LogicalSize<u32>) {
        let window = self.0.window();
        let before = window.frame();
        let mut content = window.contentRectForFrameRect(before);
        content.size = NSSize::new(size.width.into(), size.height.into());
        let mut frame = window.frameRectForContentRect(content);
        frame.origin.x = before.origin.x;
        frame.origin.y = before.origin.y + before.size.height - frame.size.height;
        window.setFrame_display(frame, true);
    }

    /// Whether it stays above other windows.
    pub(crate) fn set_always_on_top(&self, on_top: bool) {
        let level = level_of(on_top);
        self.0.status().level = level;
        // Filling the screen it is at the level of others, until after.
        if !self.is_fullscreen() {
            self.0.window().setLevel(level);
        }
    }

    /// Shows the pointer over it as `cursor`.
    pub(crate) fn set_cursor(&self, cursor: CursorIcon) {
        let (before, is_over) = {
            let mut status = self.0.status();
            let before = std::mem::replace(&mut status.cursor, cursor);
            (before, status.pointer.is_some())
        };
        if before != cursor {
            let view = self.0.view();
            self.0.window().invalidateCursorRectsForView(view);
            // It looks at those only once the pointer moves.
            if is_over {
                pointer::cursor_of(cursor).set();
            }
        }
    }

    /// Fills the screen with it, or puts it back.
    pub(crate) fn set_fullscreen(&self, fullscreen: bool) {
        self.0.set_fullscreen(fullscreen);
    }

    /// Nothing: on macOS apps have icons, and windows do not.
    pub(crate) fn set_icon(&self, _icon: Option<&IconPixels>) {}

    /// Lets an input method compose in it, or passes keys through.
    pub(crate) fn set_ime_allowed(&self, allowed: bool) {
        self.0.status().ime_allowed = allowed;
        if !allowed {
            self.0.view().stop_composing();
        }
    }

    /// Has an input method keep its candidates beside the area of `size` at
    /// `position`.
    pub(crate) fn set_ime_area(&self, position: PhysicalPosition<f32>, size: PhysicalSize<f32>) {
        self.0.status().text_area = Some((position, size));
        if let Some(context) = self.0.view().inputContext() {
            context.invalidateCharacterCoordinates();
        }
    }

    /// Fills the desktop with it, or puts it back.
    pub(crate) fn set_maximized(&self, maximized: bool) {
        self.0.set_maximized(maximized, self.is_maximized());
    }

    /// Has the user resize it within `limits` only.
    pub(crate) fn set_limits(&self, limits: SizeLimits) {
        self.0.set_limits(limits);
    }

    /// Makes the Option keys `keys` names act as Alt.
    pub(crate) fn set_option_as_alt(&self, keys: OptionAsAlt) {
        self.0.status().option_as_alt = keys;
    }

    /// Moves its outer top left corner to `position` on the desktop.
    pub(crate) fn set_position(&self, position: LogicalPosition<i32>) {
        self.0.move_to(position);
    }

    /// The system draws the title bar and follows the user's settings.
    pub(crate) fn set_scheme(&self, _scheme: ColorScheme) {}

    /// Names it `title`.
    pub(crate) fn set_title(&self, title: &str) {
        self.0.window().setTitle(&NSString::from_str(title));
    }

    /// Whether what is left transparent shows the desktop.
    pub(crate) fn set_transparent(&self, transparent: bool) {
        set_transparent(self.0.window(), transparent);
    }

    /// Shows it or hides it.
    pub(crate) fn set_visible(&self, visible: bool) {
        let window = self.0.window();
        if !visible {
            window_class::detach(window);
            window.orderOut(None);
            return;
        }
        // Taken out first: showing it calls back into its status.
        let stays_behind = std::mem::take(&mut self.0.status().stays_behind);
        match stays_behind {
            true => window.orderFront(None),
            false => window.makeKeyAndOrderFront(None),
        }
        // Only now: one that belongs to another shows as soon as it does.
        let parent = self.0.parent.and_then(|parent| {
            let client = Client::of_thread()?;
            client.surface(parent)
        });
        if let Some(parent) = parent {
            window_class::attach(window, parent.window());
        }
    }
}

impl HasDisplayHandle for Window {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::appkit())
    }
}

impl HasWindowHandle for Window {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        self.0.native.lend()
    }
}

// ========================================================================
// Handle Implementations
// ========================================================================

impl Handle {
    /// The name of `window`.
    pub(super) fn of(window: &NSWindow) -> Self {
        Self(ptr::from_ref(window).addr())
    }

    /// The window's name in this layer.
    pub(super) fn name(self) -> WindowId {
        WindowId::from(self.0 as u64)
    }
}

// ========================================================================
// Native Implementations
// ========================================================================

impl Native {
    /// `window` showing the `part` of misty's window it is, of which the
    /// event loop hears.
    pub(super) fn new(window: Retained<WindowClass>, part: Part) -> Self {
        let mtm = main_thread();
        let view = View::new(part, mtm);
        view.setWantsLayer(true);
        window.setContentView(Some(&view));
        window.setInitialFirstResponder(Some(&view));
        let delegate = WindowDelegate::install(&window, part);
        let parts = Parts {
            _delegate: delegate,
            view,
            window,
        };
        Self(MainThreadBound::new(parts, mtm))
    }

    /// What is in it.
    pub(super) fn view(&self) -> &View {
        &self.0.get(main_thread()).view
    }

    /// The window.
    pub(super) fn window(&self) -> &WindowClass {
        &self.0.get(main_thread()).window
    }

    /// It as something draws through it.
    pub(super) fn lend(&self) -> Result<WindowHandle<'_>, HandleError> {
        let mtm = MainThreadMarker::new().ok_or(HandleError::Unavailable)?;
        Ok(view::lend(&self.0.get(mtm).view))
    }
}

impl Drop for Native {
    fn drop(&mut self) {
        self.0.get_on_main(|parts| {
            let window = &parts.window;
            window.setDelegate(None);
            window_class::detach(window);
            window.close();
        });
    }
}

// ========================================================================
// Surface Implementations
// ========================================================================

impl Surface {
    // --------------------------------------------------------------------
    // Opening
    // --------------------------------------------------------------------

    /// Opens a window with `attributes`, hidden, which has its place and
    /// looks once it is settled, and stays above `parent` once it shows.
    pub(super) fn open(attributes: &WindowAttributes, parent: Option<Handle>) -> Self {
        let mtm = main_thread();
        let size = NSSize::new(attributes.size.width.into(), attributes.size.height.into());
        let window = window_class::open(size, style_of(attributes), true, mtm);
        let handle = Handle::of(&window);
        let native = Native::new(window, Part::Window(handle));
        let status = Status {
            buttons: Vec::new(),
            cursor: CursorIcon::Default,
            focused: false,
            fullscreen: Fullscreen::default(),
            ime_allowed: false,
            level: level_of(attributes.always_on_top),
            option_as_alt: attributes.option_as_alt,
            pointer: None,
            position: PhysicalPosition::new(0, 0),
            redraw: false,
            restored: None,
            restored_style: None,
            scale_factor: native.window().backingScaleFactor(),
            scheme: view::scheme_of(native.view()),
            size: PhysicalSize::new(0, 0),
            stays_behind: !attributes.active,
            text_area: None,
        };
        Self {
            handle,
            native,
            parent,
            status: Mutex::new(status),
        }
    }

    /// Gives it what `attributes` ask for, now that the loop knows it.
    pub(super) fn settle(&self, attributes: &WindowAttributes) {
        let window = self.window();
        window.setLevel(level_of(attributes.always_on_top));
        window.setTitle(&NSString::from_str(&attributes.title));
        // Misty's tabs are inside its windows.
        window.setTabbingMode(NSWindowTabbingMode::Disallowed);
        window.setRestorable(false);
        if attributes.rounded && !attributes.decorations {
            hide_title_bar(window);
        }
        set_transparent(window, attributes.transparent);
        self.set_limits(attributes.limits);
        match attributes.position {
            Some(position) => self.move_to(position),
            None => window.center(),
        }
        if attributes.maximized {
            self.set_maximized(true, false);
        }
        self.view().accept_drags();
        self.measure();
        self.status().position = self.corner();
    }

    // --------------------------------------------------------------------
    // What it is
    // --------------------------------------------------------------------

    /// What is known of it now.
    pub(super) fn status(&self) -> MutexGuard<'_, Status> {
        self.status.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What is in it.
    pub(super) fn view(&self) -> &View {
        self.native.view()
    }

    /// AppKit's window.
    pub(super) fn window(&self) -> &WindowClass {
        self.native.window()
    }

    /// Where its outer top left corner is.
    fn corner(&self) -> PhysicalPosition<i32> {
        let scale_factor = self.window().backingScaleFactor();
        desktop::corner_of(self.window().frame(), scale_factor)
    }

    /// Where the top left corner of its content is.
    pub(super) fn content_corner(&self) -> PhysicalPosition<i32> {
        let window = self.window();
        let content = window.contentRectForFrameRect(window.frame());
        desktop::corner_of(content, window.backingScaleFactor())
    }

    /// Where in it `point` of the desktop is.
    pub(super) fn position_of(&self, point: NSPoint) -> PhysicalPosition<f64> {
        let point = self.window().convertPointFromScreen(point);
        let point = self.view().convertPoint_fromView(point, None);
        let scale_factor = self.status().scale_factor;
        PhysicalPosition::new(point.x * scale_factor, point.y * scale_factor)
    }

    // --------------------------------------------------------------------
    // What happens to it
    // --------------------------------------------------------------------

    /// Measures it anew and says whether its size changed.
    pub(super) fn measure(&self) -> bool {
        let size = self.view().frame().size;
        let mut status = self.status();
        let pixels = |points: f64| (points * status.scale_factor).round() as u32;
        let size = PhysicalSize::new(pixels(size.width), pixels(size.height));
        let before = std::mem::replace(&mut status.size, size);
        before != size
    }

    /// Where it was moved to, if it was since this was last asked.
    pub(super) fn take_move(&self) -> Option<PhysicalPosition<i32>> {
        let position = self.corner();
        let before = std::mem::replace(&mut self.status().position, position);
        (before != position).then_some(position)
    }

    /// Notes that AppKit began having it fill the screen, or stop.
    pub(super) fn begin_fullscreen(&self, fullscreen: bool) {
        let mut status = self.status();
        status.fullscreen.is_changing = true;
        status.fullscreen.is_on = fullscreen;
    }

    /// Notes that AppKit is done having it fill the screen, or stop, and does
    /// what was asked for meanwhile.
    pub(super) fn end_fullscreen(&self, fullscreen: bool) {
        let (style, wanted) = {
            let mut status = self.status();
            status.fullscreen.is_changing = false;
            status.fullscreen.is_on = fullscreen;
            let style = match fullscreen {
                true => None,
                false => status.restored_style.take(),
            };
            (style, status.fullscreen.wanted.take())
        };
        if !fullscreen {
            let level = self.status().level;
            self.window().setLevel(level);
        }
        if let Some(style) = style {
            self.set_style(style);
        }
        if let Some(wanted) = wanted {
            self.set_fullscreen(wanted);
        }
    }

    // --------------------------------------------------------------------
    // What is asked of it
    // --------------------------------------------------------------------

    /// Fills the screen with it, or puts it back.
    fn set_fullscreen(&self, fullscreen: bool) {
        {
            let state = &mut self.status().fullscreen;
            if state.is_changing {
                state.wanted = Some(fullscreen);
                return;
            }
            if state.is_on == fullscreen {
                return;
            }
            state.is_on = fullscreen;
        }
        let window = self.window();
        if fullscreen {
            // Only a window with a frame can.
            let style = window.styleMask();
            let needed = NSWindowStyleMask::Titled | NSWindowStyleMask::Resizable;
            if !style.contains(needed) {
                self.status().restored_style = Some(style);
                self.set_style(style | needed);
            }
            window.setLevel(NSNormalWindowLevel);
        }
        window.toggleFullScreen(None);
    }

    /// Fills the desktop with it, or puts it back; it `is_maximized` now.
    fn set_maximized(&self, maximized: bool, is_maximized: bool) {
        if maximized == is_maximized {
            return;
        }
        let window = self.window();
        if window.styleMask().contains(NSWindowStyleMask::Titled) {
            window.zoom(None);
            return;
        }
        // AppKit does it only to those with a title bar.
        if maximized {
            if let Some(screen) = window.screen() {
                self.status().restored = Some(window.frame());
                window.setFrame_display(screen.visibleFrame(), true);
            }
            return;
        }
        let restored = self.status().restored.take();
        if let Some(restored) = restored {
            window.setFrame_display(restored, true);
        }
    }

    /// Moves its outer top left corner to `position` on the desktop.
    fn move_to(&self, position: LogicalPosition<i32>) {
        let corner = desktop::point_at(position.x.into(), position.y.into());
        self.window().setFrameTopLeftPoint(corner);
    }

    /// Has the user resize it within `limits` only.
    fn set_limits(&self, limits: SizeLimits) {
        let window = self.window();
        let points = |size: LogicalSize<u32>| NSSize::new(size.width.into(), size.height.into());
        window.setContentMinSize(limits.min.map_or(NSSize::ZERO, points));
        // What AppKit itself has for no limit.
        let any = NSSize::new(f64::from(f32::MAX), f64::from(f32::MAX));
        window.setContentMaxSize(limits.max.map_or(any, points));
        let mut style = window.styleMask();
        let is_full = {
            let mut status = self.status();
            let is_full = status.fullscreen.is_on || status.fullscreen.is_changing;
            if is_full {
                style = status.restored_style.unwrap_or(style);
                style.remove(NSWindowStyleMask::FullScreen);
            }
            style.set(NSWindowStyleMask::Resizable, limits.resizable);
            // Only one that can be resized fills the screen.
            if is_full {
                status.restored_style = Some(style);
            }
            is_full
        };
        if !is_full && style != window.styleMask() {
            self.set_style(style);
        }
    }

    /// Gives it the frame `style`.
    fn set_style(&self, style: NSWindowStyleMask) {
        self.window().setStyleMask(style);
        // It loses the keyboard with its old frame.
        self.window().makeFirstResponder(Some(self.view()));
    }
}

// ========================================================================
// Client Implementations
// ========================================================================

impl Client {
    /// Has `surface` be drawn anew.
    pub(super) fn redraw(&self, surface: &Surface) {
        surface.status().redraw = true;
        super::app::wake();
    }

    /// Follows the size of `surface`.
    pub(super) fn follow_size(&self, surface: &Surface) {
        if surface.measure() {
            self.add(surface.handle, WindowEvent::Resized);
        }
    }

    /// Follows the pixels per point of `surface`.
    pub(super) fn follow_scale(&self, surface: &Surface) {
        let scale_factor = surface.window().backingScaleFactor();
        let before = std::mem::replace(&mut surface.status().scale_factor, scale_factor);
        if before != scale_factor {
            surface.measure();
            let event = WindowEvent::ScaleFactorChanged(scale_factor);
            self.add(surface.handle, event);
            self.add(surface.handle, WindowEvent::Resized);
        }
    }

    /// Follows the user's choice of light or dark windows.
    pub(super) fn follow_scheme(&self, surface: &Surface) {
        let scheme = view::scheme_of(surface.view());
        let before = std::mem::replace(&mut surface.status().scheme, scheme);
        if before != scheme {
            self.add(surface.handle, WindowEvent::SchemeChanged(scheme));
        }
    }

    /// Follows where `surface` is.
    pub(super) fn follow_place(&self, surface: &Surface) {
        if let Some(position) = surface.take_move() {
            self.add(surface.handle, WindowEvent::Moved(position));
        }
    }

    /// Follows `surface` gaining the keyboard, or losing it.
    pub(super) fn follow_focus(&self, surface: &Surface, focused: bool) {
        if !focused {
            surface.view().stop_composing();
            // Their release goes to another window.
            self.set_modifiers(surface.handle, super::super::Modifiers::default());
        }
        let before = std::mem::replace(&mut surface.status().focused, focused);
        if before != focused {
            self.add(surface.handle, WindowEvent::Focused(focused));
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Whether what `window` leaves transparent shows what is under it.
pub(super) fn set_transparent(window: &NSWindow, transparent: bool) {
    window.setOpaque(!transparent);
    let color = match transparent {
        true => NSColor::clearColor(),
        false => NSColor::windowBackgroundColor(),
    };
    window.setBackgroundColor(Some(&color));
}

/// How far above others a window is.
fn level_of(on_top: bool) -> NSWindowLevel {
    match on_top {
        true => NSFloatingWindowLevel,
        false => NSNormalWindowLevel,
    }
}

/// The frame of a window with `attributes`.
fn style_of(attributes: &WindowAttributes) -> NSWindowStyleMask {
    let style = NSWindowStyleMask::Miniaturizable | NSWindowStyleMask::Resizable;
    let framed = style | NSWindowStyleMask::Closable | NSWindowStyleMask::Titled;
    match (attributes.decorations, attributes.rounded) {
        (true, _) => framed,
        // The system rounds the corners of a window with a frame only.
        (false, true) => framed | NSWindowStyleMask::FullSizeContentView,
        (false, false) => style,
    }
}

/// Hides the title bar of `window`, under which its content goes, so that it
/// has the system's corners and shadow and no more of its frame.
fn hide_title_bar(window: &NSWindow) {
    window.setTitlebarAppearsTransparent(true);
    window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    for button in [
        NSWindowButton::CloseButton,
        NSWindowButton::MiniaturizeButton,
        NSWindowButton::ZoomButton,
    ] {
        if let Some(button) = window.standardWindowButton(button) {
            button.setHidden(true);
        }
    }
}
