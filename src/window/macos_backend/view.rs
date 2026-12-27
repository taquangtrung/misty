//! What is in a window: the view that is drawn on, hears the mouse and the
//! keys, takes the text of input methods, and is dragged over and from.

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;

use accesskit::{ActionHandler, ActivationHandler};
use accesskit_macos::SubclassingAdapter;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send,
};
use objc2_app_kit::{
    NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication,
    NSDragOperation, NSDraggingContext, NSDraggingDestination, NSDraggingInfo, NSDraggingSession,
    NSDraggingSource, NSEvent, NSResponder, NSTextInputClient, NSTrackingArea,
    NSTrackingAreaOptions, NSView,
};
use objc2_foundation::{
    NSArray, NSAttributedString, NSAttributedStringKey, NSNotFound, NSPoint, NSRange,
    NSRangePointer, NSRect, NSSize, NSString, NSUInteger,
};
use raw_window_handle::{AppKitWindowHandle, RawWindowHandle, WindowHandle};

use super::super::{ColorScheme, WindowEvent};
use super::event_loop::Client;
use super::pasteboard;
use super::pointer::cursor_of;
use super::text_input::Composing;
use super::window::{Handle, PointerPlace, Surface};

// ========================================================================
// Data Structures
// ========================================================================

/// The part of one of misty's windows that a window of AppKit's is.
#[derive(Clone, Copy, Debug)]
pub(super) enum Part {
    /// Something beside this window: a popup of it or a label dragged from
    /// it.
    Beside(Handle),
    /// This window itself.
    Window(Handle),
}

/// What a view keeps.
#[derive(Debug)]
pub(super) struct Kept {
    composing: RefCell<Composing>,
    part: Cell<Part>,
    /// The press held, or else the last, which a drag begins with.
    press: RefCell<Option<Retained<NSEvent>>>,
    /// Whether misty takes what is dragged over it.
    takes_drag: Cell<bool>,
}

define_class!(
    // SAFETY: NSView can be extended, and this class has no `Drop`.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Kept]
    /// The content of a window.
    #[derive(Debug)]
    pub(super) struct View;

    // SAFETY: NSObject has all of it.
    unsafe impl NSObjectProtocol for View {}

    /// Its place and looks.
    impl View {
        // SAFETY: NSView's methods have these types.
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        // SAFETY: NSView's methods have these types.
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _: Option<&NSEvent>) -> bool {
            true
        }

        // The app says where its window is moved by.
        #[unsafe(method(mouseDownCanMoveWindow))]
        fn mouse_down_can_move_window(&self) -> bool {
            false
        }

        // SAFETY: NSView's method has these types.
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _: NSRect) {
            self.tell(|client, surface| {
                client.redraw(surface);
                // A window being resized shows the frame of its new size.
                client.turn_inside();
            });
        }

        // SAFETY: NSView's method has these types, and is called with what
        // this one was.
        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
            self.tell_of_window(Client::follow_size);
        }

        // SAFETY: NSView's method has these types.
        #[unsafe(method(viewDidChangeBackingProperties))]
        fn did_change_backing_properties(&self) {
            self.tell_of_window(Client::follow_scale);
        }

        // SAFETY: NSView's method has these types, and is called as this one
        // was.
        #[unsafe(method(viewDidChangeEffectiveAppearance))]
        fn did_change_effective_appearance(&self) {
            let _: () = unsafe { msg_send![super(self), viewDidChangeEffectiveAppearance] };
            self.tell_of_window(Client::follow_scheme);
        }

        // SAFETY: NSView's methods have these types.
        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            self.tell(|_, surface| {
                let cursor = cursor_of(surface.status().cursor);
                self.addCursorRect_cursor(self.bounds(), &cursor);
            });
        }

        // SAFETY: as above.
        #[unsafe(method(cursorUpdate:))]
        fn cursor_update(&self, _: &NSEvent) {
            self.tell(|_, surface| cursor_of(surface.status().cursor).set());
        }
    }

    /// The mouse.
    impl View {
        // SAFETY: NSResponder's methods for events all have these types.
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            *self.ivars().press.borrow_mut() = Some(event.retain());
            self.follow_button(event, true);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            self.follow_button(event, false);
        }

        // SAFETY: as above.
        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, event: &NSEvent) {
            self.follow_button(event, true);
        }

        #[unsafe(method(rightMouseUp:))]
        fn right_mouse_up(&self, event: &NSEvent) {
            self.follow_button(event, false);
        }

        // SAFETY: as above.
        #[unsafe(method(otherMouseDown:))]
        fn other_mouse_down(&self, event: &NSEvent) {
            self.follow_button(event, true);
        }

        #[unsafe(method(otherMouseUp:))]
        fn other_mouse_up(&self, event: &NSEvent) {
            self.follow_button(event, false);
        }

        // SAFETY: as above.
        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            self.follow_pointer(event);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            self.follow_pointer(event);
        }

        // SAFETY: as above.
        #[unsafe(method(rightMouseDragged:))]
        fn right_mouse_dragged(&self, event: &NSEvent) {
            self.follow_pointer(event);
        }

        #[unsafe(method(otherMouseDragged:))]
        fn other_mouse_dragged(&self, event: &NSEvent) {
            self.follow_pointer(event);
        }

        // SAFETY: as above.
        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, event: &NSEvent) {
            self.follow_pointer(event);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _: &NSEvent) {
            self.tell(|client, surface| client.follow_leave(surface, self.over()));
        }

        // SAFETY: as above.
        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            self.follow_pointer(event);
            self.tell(|client, surface| client.follow_wheel(surface, event));
        }

        #[unsafe(method(magnifyWithEvent:))]
        fn magnify(&self, event: &NSEvent) {
            self.follow_pointer(event);
            self.tell(|client, surface| {
                client.add(surface.handle, WindowEvent::Pinched(event.magnification()));
            });
        }
    }

    /// The keys.
    impl View {
        // SAFETY: NSResponder's methods for events all have these types.
        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            self.tell(|client, surface| self.press_key(client, surface, event));
        }

        #[unsafe(method(keyUp:))]
        fn key_up(&self, event: &NSEvent) {
            let is_composing = self.ivars().composing.borrow().is_composing();
            self.tell(|client, surface| {
                client.follow_modifiers(surface.handle, event);
                if !is_composing {
                    client.follow_key(surface, event, false);
                }
            });
        }

        // SAFETY: as above.
        #[unsafe(method(flagsChanged:))]
        fn flags_changed(&self, event: &NSEvent) {
            self.tell(|client, surface| client.follow_modifiers(surface.handle, event));
        }

        // Cmd+. comes as this alone. Escape does not get here, as a key's
        // commands are only noted.
        // SAFETY: NSResponder's method has these types.
        #[unsafe(method(cancelOperation:))]
        fn cancel_operation(&self, _: Option<&AnyObject>) {
            let event = NSApplication::sharedApplication(self.mtm()).currentEvent();
            if let Some(event) = event.filter(|event| super::keyboard::is_press(event)) {
                self.tell(|client, surface| {
                    client.follow_modifiers(surface.handle, &event);
                    client.follow_key(surface, &event, true);
                });
            }
        }

        // Has Ctrl+Tab and Ctrl+Escape come as keys too.
        // SAFETY: AppKit asks it with an event and takes a yes or no.
        #[unsafe(method(_wantsKeyDownForEvent:))]
        fn wants_key_down(&self, _: &NSEvent) -> bool {
            true
        }
    }

    // SAFETY: the methods have the types the protocol gives them, and the
    // ranges are ones of the text marked, or none.
    unsafe impl NSTextInputClient for View {
        #[unsafe(method(insertText:replacementRange:))]
        fn insert_text(&self, text: &AnyObject, _: NSRange) {
            let text = string_of(text);
            let inserted = self.ivars().composing.borrow_mut().insert(text);
            if let Some(text) = inserted {
                // Typed by no key: the emoji picker, or dictation.
                self.tell(|client, surface| client.commit(surface, text));
            }
        }

        // SAFETY: as above.
        #[unsafe(method(doCommandBySelector:))]
        fn do_command(&self, _: Sel) {
            self.ivars().composing.borrow_mut().note_command();
        }

        // SAFETY: as above.
        #[unsafe(method(setMarkedText:selectedRange:replacementRange:))]
        fn set_marked_text(&self, text: &AnyObject, selected: NSRange, _: NSRange) {
            let text = string_of(text);
            // One key can end a syllable and begin the next.
            let inserted = self.ivars().composing.borrow_mut().take_inserted();
            if let Some(inserted) = inserted {
                self.tell(|client, surface| client.commit(surface, inserted));
            }
            let was_composing = self.ivars().composing.borrow_mut().mark(&text);
            let selected = (
                selected.location,
                selected.location.saturating_add(selected.length),
            );
            self.tell(|client, surface| {
                client.compose(surface, text, selected, was_composing);
            });
        }

        // SAFETY: as above.
        #[unsafe(method(unmarkText))]
        fn unmark_text(&self) {
            // AppKit takes the text marked as typed from here on.
            let text = self.ivars().composing.borrow_mut().take_marked();
            if let Some(text) = text {
                self.tell(|client, surface| client.finish_composing(surface, Some(text)));
            }
        }

        // SAFETY: as above.
        #[unsafe(method(hasMarkedText))]
        fn has_marked_text(&self) -> bool {
            self.ivars().composing.borrow().is_composing()
        }

        // SAFETY: as above.
        #[unsafe(method(markedRange))]
        fn marked_range(&self) -> NSRange {
            match self.ivars().composing.borrow().length() {
                0 => nowhere(),
                length => NSRange::new(0, length),
            }
        }

        // SAFETY: as above.
        #[unsafe(method(selectedRange))]
        fn selected_range(&self) -> NSRange {
            nowhere()
        }

        // SAFETY: as above.
        #[unsafe(method_id(validAttributesForMarkedText))]
        fn valid_attributes(&self) -> Retained<NSArray<NSAttributedStringKey>> {
            NSArray::new()
        }

        // SAFETY: as above.
        #[unsafe(method_id(attributedSubstringForProposedRange:actualRange:))]
        fn substring(&self, _: NSRange, _: NSRangePointer) -> Option<Retained<NSAttributedString>> {
            None
        }

        // SAFETY: as above.
        #[unsafe(method(characterIndexForPoint:))]
        fn character_index(&self, _: NSPoint) -> NSUInteger {
            0
        }

        // SAFETY: as above.
        #[unsafe(method(firstRectForCharacterRange:actualRange:))]
        fn first_rect(&self, _: NSRange, _: NSRangePointer) -> NSRect {
            self.text_rect().unwrap_or(NSRect::ZERO)
        }
    }

    // SAFETY: the methods have the types the protocol gives them.
    unsafe impl NSDraggingDestination for View {
        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            let data = pasteboard::read(&info.draggingPasteboard());
            self.ivars().takes_drag.set(data.is_some());
            let Some(data) = data else {
                return NSDragOperation::None;
            };
            self.tell(|client, surface| {
                client.follow_drag_in(surface, self.on_desktop(info), data);
            });
            NSDragOperation::Copy
        }

        // SAFETY: as above.
        #[unsafe(method(draggingUpdated:))]
        fn dragging_updated(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            if !self.ivars().takes_drag.get() {
                return NSDragOperation::None;
            }
            self.tell(|client, surface| client.follow_drag_over(surface, self.on_desktop(info)));
            NSDragOperation::Copy
        }

        // SAFETY: as above.
        #[unsafe(method(draggingExited:))]
        fn dragging_exited(&self, _: Option<&ProtocolObject<dyn NSDraggingInfo>>) {
            if self.ivars().takes_drag.take() {
                self.tell(|client, surface| client.follow_drag_out(surface));
            }
        }

        // SAFETY: as above.
        #[unsafe(method(prepareForDragOperation:))]
        fn prepare_drag(&self, _: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            true
        }

        // SAFETY: as above.
        #[unsafe(method(performDragOperation:))]
        fn perform_drag(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            let data = pasteboard::read(&info.draggingPasteboard());
            let is_taken = data.is_some();
            if let Some(data) = data {
                self.tell(|client, surface| {
                    client.follow_drop(surface, self.on_desktop(info), data);
                });
            }
            is_taken
        }
    }

    // SAFETY: the methods have the types the protocol gives them.
    unsafe impl NSDraggingSource for View {
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn source_operations(
            &self,
            _: &NSDraggingSession,
            _: NSDraggingContext,
        ) -> NSDragOperation {
            NSDragOperation::Copy
        }

        // SAFETY: as above.
        #[unsafe(method(draggingSession:movedToPoint:))]
        fn session_moved(&self, _: &NSDraggingSession, point: NSPoint) {
            if let Some(client) = Client::of_thread() {
                client.move_drag_label(point);
            }
        }

        // SAFETY: as above.
        #[unsafe(method(draggingSession:endedAtPoint:operation:))]
        fn session_ended(&self, _: &NSDraggingSession, _: NSPoint, _: NSDragOperation) {
            if let Some(client) = Client::of_thread() {
                client.end_drag();
            }
        }
    }
);

// ========================================================================
// Part Implementations
// ========================================================================

impl Part {
    /// The window it is of.
    pub(super) fn owner(self) -> Handle {
        match self {
            Self::Beside(handle) | Self::Window(handle) => handle,
        }
    }
}

// ========================================================================
// View Implementations
// ========================================================================

impl View {
    /// The content of a window that is `part` of one of misty's.
    pub(super) fn new(part: Part, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Kept {
            composing: RefCell::default(),
            part: Cell::new(part),
            press: RefCell::default(),
            takes_drag: Cell::default(),
        });
        // SAFETY: NSView's own way to make one, given the type it takes.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] };
        let options = NSTrackingAreaOptions::ActiveAlways
            | NSTrackingAreaOptions::CursorUpdate
            | NSTrackingAreaOptions::EnabledDuringMouseDrag
            | NSTrackingAreaOptions::InVisibleRect
            | NSTrackingAreaOptions::MouseEnteredAndExited
            | NSTrackingAreaOptions::MouseMoved;
        // SAFETY: the owner has the methods for the events asked for, and the
        // area goes with the view.
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                NSRect::ZERO,
                options,
                Some(&this),
                None,
            )
        };
        this.addTrackingArea(&area);
        this
    }

    /// The last press of the left button on it.
    pub(super) fn press(&self) -> Option<Retained<NSEvent>> {
        self.ivars().press.borrow().clone()
    }

    /// Notes `press`, made on a popup of its window.
    fn keep_press(&self, press: &NSEvent) {
        *self.ivars().press.borrow_mut() = Some(press.retain());
    }

    /// Lets things be dropped on it.
    pub(super) fn accept_drags(&self) {
        self.registerForDraggedTypes(&pasteboard::kinds());
    }

    /// Has the input method let go of what it is composing.
    pub(super) fn stop_composing(&self) {
        let marked = self.ivars().composing.borrow_mut().take_marked();
        if marked.is_none() {
            return;
        }
        if let Some(context) = self.inputContext() {
            context.discardMarkedText();
        }
        self.tell(|client, surface| client.finish_composing(surface, None));
    }

    /// Tells the event loop of the window it is of, itself or as a popup.
    fn tell(&self, tell: impl FnOnce(&Client, &Surface)) {
        if let Some(client) = Client::of_thread()
            && let Some(surface) = client.surface(self.ivars().part.get().owner())
        {
            tell(&client, &surface);
        }
    }

    /// Tells the event loop of its window, unless it is only a popup's.
    fn tell_of_window(&self, tell: impl FnOnce(&Client, &Surface)) {
        if matches!(self.ivars().part.get(), Part::Window(_)) {
            self.tell(tell);
        }
    }

    /// The window of AppKit's it is in.
    fn over(&self) -> Handle {
        let window = self.window();
        window.map_or(self.ivars().part.get().owner(), |window| {
            Handle::of(&window)
        })
    }

    /// Where on the desktop the thing dragged over it is.
    fn on_desktop(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSPoint {
        let at = info.draggingLocation();
        self.window()
            .map_or(at, |window| window.convertPointToScreen(at))
    }

    /// Follows the pointer to where `event` was.
    fn follow_pointer(&self, event: &NSEvent) {
        let Some(window) = self.window() else {
            return;
        };
        let at = window.convertPointToScreen(event.locationInWindow());
        self.tell(|client, surface| {
            let place = PointerPlace {
                over: Handle::of(&window),
                position: surface.position_of(at),
            };
            client.follow_modifiers(surface.handle, event);
            client.follow_move(surface, place);
            // The system keeps the shape only over a window that takes keys.
            if matches!(self.ivars().part.get(), Part::Beside(_)) {
                cursor_of(surface.status().cursor).set();
            }
        });
    }

    /// Follows the button of `event`, pressed or released.
    fn follow_button(&self, event: &NSEvent, pressed: bool) {
        self.follow_pointer(event);
        self.tell(|client, surface| {
            if pressed && let Some(press) = self.press() {
                surface.view().keep_press(&press);
            }
            client.follow_button(surface, event.buttonNumber(), pressed);
        });
    }

    /// Follows the key of `event`, pressed: what the input method makes of
    /// it, where there is one, or else the key.
    fn press_key(&self, client: &Client, surface: &Surface, event: &NSEvent) {
        client.follow_modifiers(surface.handle, event);
        if !surface.takes_text_of(event) {
            client.follow_key(surface, event, true);
            return;
        }
        self.ivars().composing.borrow_mut().begin_key();
        self.interpretKeyEvents(&NSArray::from_slice(&[event]));
        let typed = event.characters().map(|typed| typed.to_string());
        let outcome = {
            let mut composing = self.ivars().composing.borrow_mut();
            composing.end_key(&typed.unwrap_or_default())
        };
        if let Some(text) = outcome.commit {
            client.commit(surface, text);
        }
        if outcome.is_key {
            client.follow_key(surface, event, true);
        }
    }

    /// Where on the desktop text is typed.
    fn text_rect(&self) -> Option<NSRect> {
        let client = Client::of_thread()?;
        let surface = client.surface(self.ivars().part.get().owner())?;
        let rect = {
            let status = surface.status();
            let (position, size) = status.text_area?;
            let points = |pixels: f32| f64::from(pixels) / status.scale_factor;
            NSRect::new(
                NSPoint::new(points(position.x), points(position.y)),
                NSSize::new(points(size.width), points(size.height)),
            )
        };
        let rect = self.convertRect_toView(rect, None);
        Some(self.window()?.convertRectToScreen(rect))
    }
}

// ========================================================================
// Functions
// ========================================================================

/// `view` as something draws through it.
pub(super) fn lend(view: &View) -> WindowHandle<'_> {
    let handle = AppKitWindowHandle::new(NonNull::from(view).cast());
    // SAFETY: the view is there for as long as it is borrowed.
    unsafe { WindowHandle::borrow_raw(RawWindowHandle::AppKit(handle)) }
}

/// An adapter that shows assistive technologies what is in `view`.
pub(super) fn adapt(
    view: &View,
    activation: impl ActivationHandler + 'static,
    action: impl ActionHandler + 'static,
) -> SubclassingAdapter {
    let view = NonNull::from(view).cast().as_ptr();
    // SAFETY: the view is there, and the adapter keeps it from here on.
    unsafe { SubclassingAdapter::new(view, activation, action) }
}

/// Whether `view` is to look light or dark.
pub(super) fn scheme_of(view: &NSView) -> ColorScheme {
    // SAFETY: constants of AppKit's, which it never changes.
    let (light, dark) = unsafe { (NSAppearanceNameAqua, NSAppearanceNameDarkAqua) };
    let best = view
        .effectiveAppearance()
        .bestMatchFromAppearancesWithNames(&NSArray::from_slice(&[light, dark]));
    match best.is_some_and(|best| *best == *dark) {
        true => ColorScheme::Dark,
        false => ColorScheme::Light,
    }
}

/// The text of `text`, which AppKit gives with looks or without.
fn string_of(text: &AnyObject) -> String {
    let plain = text.downcast_ref::<NSString>().map(ToString::to_string);
    let styled = || text.downcast_ref::<NSAttributedString>();
    plain
        .or_else(|| styled().map(|text| text.string().to_string()))
        .unwrap_or_default()
}

/// No range at all.
fn nowhere() -> NSRange {
    NSRange::new(NSNotFound as NSUInteger, 0)
}
