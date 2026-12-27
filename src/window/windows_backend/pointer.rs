//! The mouse, its wheel, and fingers over a window.

use super::super::{PhysicalPosition, PointerButton, Touch, TouchPhase, WheelDelta, WindowEvent};
use super::event_loop::Client;
use super::system::{self, Finger, Handle};
use super::window::Surface;

// ========================================================================
// Client Implementations
// ========================================================================

impl Client {
    /// Follows the pointer to `x`, `y` in `surface`.
    pub(super) fn follow_move(&self, surface: &Surface, (x, y): (i32, i32)) {
        let was_inside = {
            let mut status = surface.status();
            // Windows says so again when a window under it changed.
            if status.pointer == Some((x, y)) {
                return;
            }
            status.pointer.replace((x, y)).is_some()
        };
        if !was_inside {
            system::watch_leave(surface.handle);
        }
        let position = PhysicalPosition::new(f64::from(x), f64::from(y));
        self.add(surface.handle, WindowEvent::PointerMoved(position));
    }

    /// Notes that the pointer left `surface`.
    pub(super) fn follow_leave(&self, surface: &Surface) {
        surface.status().pointer = None;
        self.add(surface.handle, WindowEvent::PointerLeft);
    }

    /// Follows `button` pressed or released over `surface`. The pointer is
    /// its own until every button is up, also past its edges.
    pub(super) fn follow_button(&self, surface: &Surface, button: PointerButton, pressed: bool) {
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
            (false, true) => system::hold_pointer(surface.handle),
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

    /// Follows `fingers` on `window`.
    pub(super) fn follow_fingers(&self, window: Handle, fingers: Vec<Finger>) {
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
                position,
            };
            self.add(window, WindowEvent::Touched(touch));
        }
    }
}
