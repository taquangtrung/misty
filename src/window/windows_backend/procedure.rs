//! What misty's windows do with each message Windows sends them.

use super::super::{LogicalSize, Modifiers, PhysicalPosition, PhysicalSize, WindowEvent};
use super::event_loop::Client;
use super::popup::PopupSurface;
use super::system::{self, Answer, Handle, Message};
use super::window::{PointerPlace, Surface};

// ========================================================================
// Client Implementations
// ========================================================================

impl Client {
    /// Follows `message` to the window `handle`, and says what Windows is
    /// to do about it.
    pub(super) fn answer(&self, handle: Handle, message: Message<'_>) -> Answer {
        if let Some(surface) = self.surface(handle) {
            return self.follow(&surface, message);
        }
        let popup = self.popup(handle);
        let owner = popup.as_ref().and_then(|popup| self.surface(popup.owner));
        match (popup, owner) {
            (Some(popup), Some(owner)) => self.follow_on_popup(&owner, &popup, message),
            _ => Answer::Default,
        }
    }

    /// Follows `message` to `popup`, whose input is that of `owner`.
    fn follow_on_popup(
        &self,
        owner: &Surface,
        popup: &PopupSurface,
        message: Message<'_>,
    ) -> Answer {
        let corner = popup.place().position;
        match message {
            // The keyboard stays with the owner.
            Message::Activating => return Answer::Done(system::WITHOUT_KEYBOARD),
            Message::Button(button, pressed) => {
                self.follow_button(owner, popup.handle, button, pressed);
            }
            Message::CursorWanted => {
                system::show_cursor(owner.status().cursor);
                return Answer::Done(1);
            }
            Message::Fingers(fingers) => self.follow_fingers(owner.handle, corner, fingers),
            Message::PointerLeft => self.follow_leave(owner, popup.handle),
            Message::PointerLost => self.lose_pointer(owner),
            Message::PointerMoved((x, y)) => {
                let place = PointerPlace {
                    over: popup.handle,
                    position: (x + corner.x, y + corner.y),
                };
                self.follow_move(owner, place);
            }
            Message::RedrawWanted => {
                system::accept_drawing(popup.handle);
                owner.status().redraw = true;
                self.wake();
            }
            Message::Wheel { notches, sideways } => {
                self.follow_wheel(owner.handle, notches, sideways);
            }
            _ => return Answer::Default,
        }
        Answer::Done(0)
    }

    /// Follows `message` to `surface`.
    fn follow(&self, surface: &Surface, message: Message<'_>) -> Answer {
        let window = surface.handle;
        match message {
            Message::Activating => {}
            Message::Button(button, pressed) => {
                self.follow_button(surface, window, button, pressed);
                return Answer::Done(0);
            }
            Message::Character(unit) => {
                self.follow_character(window, unit);
                return Answer::Done(0);
            }
            // It closes when the app drops it.
            Message::Close => {
                self.add(window, WindowEvent::CloseRequested);
                return Answer::Done(0);
            }
            Message::ComposingEnded => {
                self.stop_composing(surface);
                return Answer::Done(0);
            }
            Message::ComposingStarted => {
                self.start_composing(surface);
                return Answer::Done(0);
            }
            Message::Composed(composed) => {
                self.follow_composing(surface, composed);
                return Answer::Done(0);
            }
            Message::CursorWanted => {
                system::show_cursor(surface.status().cursor);
                return Answer::Done(1);
            }
            Message::Fingers(fingers) => {
                self.follow_fingers(window, PhysicalPosition::new(0, 0), fingers);
                return Answer::Done(0);
            }
            Message::Focused(focused) => self.follow_focus(surface, focused),
            Message::FrameActive if !surface.decorations => return Answer::WithoutFrame,
            Message::FrameActive => {}
            Message::FrameArea(area) if !surface.decorations => {
                if surface.status().restored.is_none() {
                    match system::is_maximized(window) {
                        // The system puts the edges it takes the window to
                        // have past those of the display.
                        true => area.fill_desktop(),
                        // What is left to the frame has it cast a shadow.
                        false => area.slip_down(),
                    }
                }
                return Answer::Done(0);
            }
            Message::FrameArea(_) => {}
            Message::FramePressed => self.follow_press_on_frame(surface),
            Message::Key(key) => {
                self.follow_key(window, key);
                if system::is_system_menu_chord(key) {
                    if surface.decorations {
                        system::open_system_menu(window);
                    }
                    return Answer::Done(0);
                }
                // The system closes a window at Alt+F4.
                return match key.with_alt && !system::enters_menu(key) {
                    true => Answer::Default,
                    false => Answer::Done(0),
                };
            }
            Message::LayoutChanged => self.keyboard.borrow_mut().forget_layout(),
            // An app has no menu of the system's for a lone Alt to open.
            Message::MenuByKey => return Answer::Done(0),
            Message::Moved => {
                let content = system::content_position(window);
                for popup in self.popups_of(window) {
                    popup.follow(content);
                }
                if let Some(position) = surface.outer_position() {
                    self.add(window, WindowEvent::Moved(position));
                }
            }
            Message::PointerLeft => self.follow_leave(surface, window),
            Message::PointerLost => self.lose_pointer(surface),
            Message::PointerMoved(position) => {
                let place = PointerPlace {
                    over: window,
                    position,
                };
                self.follow_move(surface, place);
            }
            Message::RedrawWanted => {
                system::accept_drawing(window);
                surface.status().redraw = true;
                self.wake();
                return Answer::Done(0);
            }
            Message::ScaleChanged(scale_factor, area) => {
                surface.status().scale_factor = scale_factor;
                self.add(window, WindowEvent::ScaleFactorChanged(scale_factor));
                system::place(window, area);
                return Answer::Done(0);
            }
            Message::SettingsChanged => self.follow_scheme(surface),
            Message::SizeLimits(limits) => {
                let (smallest, largest) = surface.size_limits();
                if smallest.is_some() || largest.is_some() {
                    limits.set(smallest, largest);
                    return Answer::Done(0);
                }
            }
            Message::Sized => self.follow_size(surface),
            Message::Wheel { notches, sideways } => {
                self.follow_wheel(window, notches, sideways);
                return Answer::Done(0);
            }
            Message::Other => {}
        }
        Answer::Default
    }

    /// Follows the keyboard to `surface` or away from it.
    fn follow_focus(&self, surface: &Surface, focused: bool) {
        surface.status().focused = focused;
        self.add(surface.handle, WindowEvent::Focused(focused));
        match focused {
            true => self.follow_modifiers(surface.handle),
            false => self.set_modifiers(surface.handle, Modifiers::default()),
        }
    }

    /// Follows the user's choice of light or dark windows.
    fn follow_scheme(&self, surface: &Surface) {
        let scheme = system::color_scheme();
        let before = surface.status().scheme.replace(scheme);
        if before != Some(scheme) {
            system::set_scheme(surface.handle, scheme);
            self.add(surface.handle, WindowEvent::SchemeChanged(scheme));
        }
    }

    /// Follows the size of `surface`; one minimized keeps the size it has
    /// when it comes back.
    fn follow_size(&self, surface: &Surface) {
        if system::is_minimized(surface.handle) {
            return;
        }
        let size = system::inner_size(surface.handle);
        let before = std::mem::replace(&mut surface.status().size, size);
        if before != size {
            self.add(surface.handle, WindowEvent::Resized);
            surface.status().redraw = true;
            self.wake();
        }
    }
}

// ========================================================================
// Surface Implementations
// ========================================================================

impl Surface {
    /// Where its outer top left corner is, or `None` while it is minimized.
    pub(super) fn outer_position(&self) -> Option<PhysicalPosition<i32>> {
        (!system::is_minimized(self.handle)).then(|| system::outer_position(self.handle))
    }

    /// The smallest and the largest the user may make it, its frame
    /// included, where there is a limit.
    fn size_limits(&self) -> (Option<PhysicalSize<u32>>, Option<PhysicalSize<u32>>) {
        let (limits, scale_factor) = {
            let status = self.status();
            (status.limits, status.scale_factor)
        };
        let whole = |size: LogicalSize<u32>| self.with_frame(size.to_physical(scale_factor));
        (limits.min.map(whole), limits.max.map(whole))
    }
}
