//! The mouse, its wheel, and fingers over a window.

use super::super::{PhysicalPosition, PointerButton, Touch, TouchPhase, WheelDelta, WindowEvent};
use super::event_loop::Client;
use super::system::{self, Finger, Handle};
use super::window::{PointerPlace, Surface};

// ========================================================================
// Client Implementations
// ========================================================================

impl Client {
    /// Follows the pointer to `place` of `surface`, over that or a popup.
    pub(super) fn follow_move(&self, surface: &Surface, place: PointerPlace) {
        let was_there = {
            let mut status = surface.status();
            // Windows says so again when a window under it changed.
            if status.pointer == Some(place) {
                return;
            }
            let before = status.pointer.replace(place);
            before.is_some_and(|before| before.over == place.over)
        };
        if !was_there {
            system::watch_leave(place.over);
        }
        let (x, y) = place.position;
        let position = PhysicalPosition::new(f64::from(x), f64::from(y));
        self.add(surface.handle, WindowEvent::PointerMoved(position));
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

    /// Follows `button` pressed or released over `over`, which is `surface` or
    /// a popup of it. The pointer is its own until every button is up, also
    /// past its edges.
    pub(super) fn follow_button(
        &self,
        surface: &Surface,
        over: Handle,
        button: PointerButton,
        pressed: bool,
    ) {
        self.follow_modifiers(surface.handle);
        let (was_held, is_held) = {
            let held = &mut surface.status().buttons;
            // The press went to another, or was let go of for it already.
            if !pressed && !held.contains(&button) {
                return;
            }
            let was_held = !held.is_empty();
            held.retain(|other| *other != button);
            if pressed {
                held.push(button);
            }
            (was_held, !held.is_empty())
        };
        let event = WindowEvent::PointerButton(button, pressed);
        self.add(surface.handle, event);
        match (was_held, is_held) {
            (false, true) => system::hold_pointer(over),
            (true, false) => system::release_pointer(),
            (true, true) | (false, false) => {}
        }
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

    /// Has a press on the frame of `surface` reach it when a popup is open,
    /// so a menu closes as it does on a press beside it.
    pub(super) fn follow_press_on_frame(&self, surface: &Surface) {
        let window = surface.handle;
        if self.popups_of(window).is_empty() {
            return;
        }
        let (x, y) = system::pointer_in(window);
        let position = PhysicalPosition::new(f64::from(x), f64::from(y));
        for event in [
            WindowEvent::PointerMoved(position),
            WindowEvent::PointerButton(PointerButton::Left, true),
            WindowEvent::PointerButton(PointerButton::Left, false),
            WindowEvent::PointerLeft,
        ] {
            self.add(window, event);
        }
    }

    /// Follows the wheel, turned `notches` away from the user, or to the
    /// right when `sideways`.
    pub(super) fn follow_wheel(&self, window: Handle, notches: f32, sideways: bool) {
        self.follow_modifiers(window);
        let delta = match sideways {
            true => WheelDelta::Lines(-notches, 0.0),
            false => WheelDelta::Lines(0.0, notches),
        };
        self.add(window, WindowEvent::Wheel(delta));
    }

    /// Follows `fingers` on `window`, or on a popup whose top left corner is at
    /// `corner` in it.
    pub(super) fn follow_fingers(
        &self,
        window: Handle,
        corner: PhysicalPosition<i32>,
        fingers: Vec<Finger>,
    ) {
        for Finger {
            id,
            lifted,
            position,
            touched,
        } in fingers
        {
            let phase = match (touched, lifted) {
                (true, _) => TouchPhase::Started,
                (false, true) => TouchPhase::Ended,
                (false, false) => TouchPhase::Moved,
            };
            let touch = Touch {
                id: id.into(),
                phase,
                position: PhysicalPosition::new(
                    position.x + f64::from(corner.x),
                    position.y + f64::from(corner.y),
                ),
            };
            self.add(window, WindowEvent::Touched(touch));
        }
    }
}
