//! The mouse and its wheel over a window, and what the pointer looks like.

use objc2::available;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSCursor, NSCursorFrameResizeDirections, NSCursorFrameResizePosition, NSEvent,
};
use objc2_foundation::NSPoint;

use super::super::{CursorIcon, PointerButton, WheelDelta, WindowEvent};
use super::event_loop::Client;
use super::window::{Handle, PointerPlace, Surface};

// ========================================================================
// Client Implementations
// ========================================================================

impl Client {
    /// Follows the pointer to `place` of `surface`, over that or a popup.
    pub(super) fn follow_move(&self, surface: &Surface, place: PointerPlace) {
        let before = surface.status().pointer.replace(place);
        if before.is_none_or(|before| before.position != place.position) {
            self.add(surface.handle, WindowEvent::PointerMoved(place.position));
        }
    }

    /// Notes that the pointer left `over`, which is `surface` or a popup of
    /// it; it may have come to the other already.
    pub(super) fn follow_leave(&self, surface: &Surface, over: Handle) {
        let is_gone = {
            let pointer = &mut surface.status().pointer;
            pointer.take_if(|place| place.over == over).is_some()
        };
        if is_gone {
            self.add(surface.handle, WindowEvent::PointerLeft);
        }
    }

    /// Follows the button AppKit calls `number`, pressed or released.
    pub(super) fn follow_button(&self, surface: &Surface, number: isize, pressed: bool) {
        let button = button_of(number);
        {
            let held = &mut surface.status().buttons;
            // The release was told when the press went to another.
            if !pressed && !held.contains(&button) {
                return;
            }
            held.retain(|other| *other != button);
            if pressed {
                held.push(button);
            }
        }
        let event = WindowEvent::PointerButton(button, pressed);
        self.add(surface.handle, event);
    }

    /// Lets go of the buttons held on `surface`, whose release goes to
    /// another: the system, moving the window, or a drag.
    pub(super) fn lose_pointer(&self, surface: &Surface) {
        let held = std::mem::take(&mut surface.status().buttons);
        for button in held {
            let event = WindowEvent::PointerButton(button, false);
            self.add(surface.handle, event);
        }
    }

    /// Has a press on the frame of `surface`, at `point` of the desktop,
    /// reach it when a popup is open.
    pub(super) fn follow_press_on_frame(&self, surface: &Surface, point: NSPoint) {
        let window = surface.handle;
        if !self.has_popups(window) {
            return;
        }
        for event in [
            WindowEvent::PointerMoved(surface.position_of(point)),
            WindowEvent::PointerButton(PointerButton::Left, true),
            WindowEvent::PointerButton(PointerButton::Left, false),
            WindowEvent::PointerLeft,
        ] {
            self.add(window, event);
        }
    }

    /// Follows the wheel, or two fingers on a touchpad, over `surface`.
    pub(super) fn follow_wheel(&self, surface: &Surface, event: &NSEvent) {
        let (x, y) = (event.scrollingDeltaX(), event.scrollingDeltaY());
        // Two fingers put on the touchpad say so before they move.
        if (x, y) == (0.0, 0.0) {
            return;
        }
        let delta = match event.hasPreciseScrollingDeltas() {
            true => {
                let scale_factor = surface.status().scale_factor;
                WheelDelta::Pixels(x * scale_factor, y * scale_factor)
            }
            false => WheelDelta::Lines(x as f32, y as f32),
        };
        self.add(surface.handle, WindowEvent::Wheel(delta));
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The button AppKit calls `number`.
fn button_of(number: isize) -> PointerButton {
    match number {
        0 => PointerButton::Left,
        1 => PointerButton::Right,
        2 => PointerButton::Middle,
        3 => PointerButton::Back,
        4 => PointerButton::Forward,
        number => PointerButton::Other(u16::try_from(number).unwrap_or(u16::MAX)),
    }
}

/// The system's pointer that is `icon`, or the arrow where it has none.
// Those that replace the ones for resizing came with macOS 15.
#[allow(deprecated)]
pub(super) fn cursor_of(icon: CursorIcon) -> Retained<NSCursor> {
    match icon {
        CursorIcon::Alias => NSCursor::dragLinkCursor(),
        CursorIcon::AllScroll | CursorIcon::Grab | CursorIcon::Move => NSCursor::openHandCursor(),
        CursorIcon::Cell | CursorIcon::Crosshair => NSCursor::crosshairCursor(),
        CursorIcon::ColResize
        | CursorIcon::EResize
        | CursorIcon::EwResize
        | CursorIcon::WResize => NSCursor::resizeLeftRightCursor(),
        CursorIcon::ContextMenu => NSCursor::contextualMenuCursor(),
        CursorIcon::Copy => NSCursor::dragCopyCursor(),
        CursorIcon::Grabbing => NSCursor::closedHandCursor(),
        CursorIcon::NResize
        | CursorIcon::NsResize
        | CursorIcon::RowResize
        | CursorIcon::SResize => NSCursor::resizeUpDownCursor(),
        CursorIcon::NeResize | CursorIcon::NeswResize | CursorIcon::SwResize => {
            corner_cursor(NSCursorFrameResizePosition::TopRight)
        }
        CursorIcon::NoDrop | CursorIcon::NotAllowed => NSCursor::operationNotAllowedCursor(),
        CursorIcon::NwResize | CursorIcon::NwseResize | CursorIcon::SeResize => {
            corner_cursor(NSCursorFrameResizePosition::TopLeft)
        }
        CursorIcon::Pointer => NSCursor::pointingHandCursor(),
        CursorIcon::Text => NSCursor::IBeamCursor(),
        CursorIcon::VerticalText => NSCursor::IBeamCursorForVerticalLayout(),
        // `CursorIcon` is non-exhaustive, and macOS has none for the rest,
        // for being busy among them.
        _ => NSCursor::arrowCursor(),
    }
}

/// The pointer for resizing from the corner at `position` or the one across.
fn corner_cursor(position: NSCursorFrameResizePosition) -> Retained<NSCursor> {
    if available!(macos = 15.0) {
        let both = NSCursorFrameResizeDirections::All;
        NSCursor::frameResizeCursorFromPosition_inDirections(position, both)
    } else {
        NSCursor::arrowCursor()
    }
}
