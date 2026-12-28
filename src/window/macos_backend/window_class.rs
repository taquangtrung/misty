//! Misty's class of window, and what hears of what happens to one.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSBackingStoreType, NSEvent, NSEventType, NSResponder, NSWindow, NSWindowDelegate,
    NSWindowOrderingMode, NSWindowStyleMask,
};
use objc2_foundation::{NSNotification, NSPoint, NSRect, NSSize};

use super::super::WindowEvent;
use super::event_loop::Client;
use super::view::Part;
use super::window::{Handle, Surface};

// ========================================================================
// Data Structures
// ========================================================================

/// What misty's class of window knows of one.
#[derive(Debug)]
pub(super) struct Manner {
    /// Whether it can have the keyboard.
    takes_keyboard: bool,
}

define_class!(
    // SAFETY: NSWindow can be extended, and this class has no `Drop`.
    #[unsafe(super(NSWindow, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Manner]
    /// A window, with or without a frame.
    #[derive(Debug)]
    pub(super) struct WindowClass;

    impl WindowClass {
        // SAFETY: NSWindow's method has these types.
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key_window(&self) -> bool {
            self.ivars().takes_keyboard
        }

        // SAFETY: NSWindow's method has these types.
        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main_window(&self) -> bool {
            self.ivars().takes_keyboard
        }

        // SAFETY: NSWindow's method has these types.
        #[unsafe(method(sendEvent:))]
        fn send_event(&self, event: &NSEvent) {
            if event.r#type() == NSEventType::LeftMouseDown {
                self.note_press(event);
            }
            // SAFETY: hands NSWindow the event it was given.
            unsafe { msg_send![super(self), sendEvent: event] }
        }
    }
);

define_class!(
    // SAFETY: NSObject asks nothing of a class that extends it, and this one
    // has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Part]
    /// Hears what happens to a window.
    #[derive(Debug)]
    pub(super) struct WindowDelegate;

    // SAFETY: NSObject has all of it.
    unsafe impl NSObjectProtocol for WindowDelegate {}

    // SAFETY: the methods have the types the protocol gives them.
    unsafe impl NSWindowDelegate for WindowDelegate {
        #[unsafe(method(windowShouldClose:))]
        fn should_close(&self, _: &AnyObject) -> bool {
            self.tell(|client, surface| client.add(surface.handle, WindowEvent::CloseRequested));
            false
        }

        // SAFETY: as above.
        #[unsafe(method(windowDidMove:))]
        fn did_move(&self, _: &NSNotification) {
            self.tell(Client::follow_place);
        }

        // SAFETY: as above.
        #[unsafe(method(windowDidResize:))]
        fn did_resize(&self, _: &NSNotification) {
            self.tell(Client::follow_place);
        }

        // SAFETY: as above.
        #[unsafe(method(windowDidBecomeKey:))]
        fn did_become_key(&self, _: &NSNotification) {
            self.tell(|client, surface| client.follow_focus(surface, true));
        }

        // SAFETY: as above.
        #[unsafe(method(windowDidResignKey:))]
        fn did_resign_key(&self, _: &NSNotification) {
            self.tell(|client, surface| client.follow_focus(surface, false));
        }

        // SAFETY: as above.
        #[unsafe(method(windowDidChangeOcclusionState:))]
        fn did_change_occlusion_state(&self, _: &NSNotification) {
            // Nothing can be drawn on it while it cannot be seen. A popup or
            // a label is drawn with its window.
            if let Some(client) = Client::of_thread()
                && let Some(surface) = client.surface(self.ivars().owner())
            {
                client.redraw(&surface);
            }
        }

        // SAFETY: as above.
        #[unsafe(method(windowWillEnterFullScreen:))]
        fn will_enter_full_screen(&self, _: &NSNotification) {
            self.tell(|_, surface| surface.begin_fullscreen(true));
        }

        // SAFETY: as above.
        #[unsafe(method(windowDidEnterFullScreen:))]
        fn did_enter_full_screen(&self, _: &NSNotification) {
            self.finish_fullscreen(true);
        }

        // SAFETY: as above.
        #[unsafe(method(windowDidFailToEnterFullScreen:))]
        fn did_fail_to_enter_full_screen(&self, _: &NSWindow) {
            self.finish_fullscreen(false);
        }

        // SAFETY: as above.
        #[unsafe(method(windowWillExitFullScreen:))]
        fn will_exit_full_screen(&self, _: &NSNotification) {
            self.tell(|_, surface| surface.begin_fullscreen(false));
        }

        // SAFETY: as above.
        #[unsafe(method(windowDidExitFullScreen:))]
        fn did_exit_full_screen(&self, _: &NSNotification) {
            self.finish_fullscreen(false);
        }

        // SAFETY: as above.
        #[unsafe(method(windowDidFailToExitFullScreen:))]
        fn did_fail_to_exit_full_screen(&self, _: &NSWindow) {
            self.finish_fullscreen(true);
        }
    }
);

// ========================================================================
// WindowClass Implementations
// ========================================================================

impl WindowClass {
    /// Has a press on the frame reach the window when a popup is open, so a
    /// menu closes as it does on a press beside it.
    fn note_press(&self, event: &NSEvent) {
        let is_inside = self.contentView().is_some_and(|view| {
            let at = view.convertPoint_fromView(event.locationInWindow(), None);
            let size = view.frame().size;
            (0.0..size.width).contains(&at.x) && (0.0..size.height).contains(&at.y)
        });
        if !is_inside
            && let Some(client) = Client::of_thread()
            && let Some(surface) = client.surface(Handle::of(self))
        {
            let at = self.convertPointToScreen(event.locationInWindow());
            client.follow_press_on_frame(&surface, at);
        }
    }
}

// ========================================================================
// WindowDelegate Implementations
// ========================================================================

impl WindowDelegate {
    /// Makes one that hears of `window`, which is `part` of one of misty's,
    /// for as long as it is kept.
    pub(super) fn install(window: &NSWindow, part: Part) -> Retained<Self> {
        let this = Self::alloc(window.mtm()).set_ivars(part);
        // SAFETY: NSObject's `init` takes nothing and gives the object.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        window.setDelegate(Some(ProtocolObject::from_ref(&*this)));
        this
    }

    /// Tells the event loop of the window, unless it is only a popup's.
    fn tell(&self, tell: impl FnOnce(&Client, &Surface)) {
        if let Part::Window(handle) = *self.ivars()
            && let Some(client) = Client::of_thread()
            && let Some(surface) = client.surface(handle)
        {
            tell(&client, &surface);
        }
    }

    /// Notes that the window now fills the screen, or does not.
    fn finish_fullscreen(&self, fullscreen: bool) {
        self.tell(|client, surface| {
            surface.end_fullscreen(fullscreen);
            // So the app looks at what it is now.
            client.add(surface.handle, WindowEvent::Resized);
        });
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Opens a window with room for `size`, hidden, with the frame `style`.
pub(super) fn open(
    size: NSSize,
    style: NSWindowStyleMask,
    takes_keyboard: bool,
    mtm: MainThreadMarker,
) -> Retained<WindowClass> {
    let this = WindowClass::alloc(mtm).set_ivars(Manner { takes_keyboard });
    let content = NSRect::new(NSPoint::ZERO, size);
    // SAFETY: NSWindow's own way to make one, given the types it takes.
    let window: Retained<WindowClass> = unsafe {
        msg_send![
            super(this),
            initWithContentRect: content,
            styleMask: style,
            backing: NSBackingStoreType::Buffered,
            defer: false,
        ]
    };
    // SAFETY: it is kept here, so AppKit is not to let go of it too.
    unsafe { window.setReleasedWhenClosed(false) };
    window
}

/// Shows `window` right above `owner`, with which it moves from here on.
pub(super) fn attach(window: &NSWindow, owner: &NSWindow) {
    // SAFETY: both are open, and a window is taken off its owner before it
    // closes.
    unsafe { owner.addChildWindow_ordered(window, NSWindowOrderingMode::Above) };
}

/// Takes `window` off the window it was attached to, if it was.
pub(super) fn detach(window: &NSWindow) {
    if let Some(owner) = window.parentWindow() {
        owner.removeChildWindow(window);
    }
}
