//! winit's window events as this layer's.

use winit::event::{self, ElementState, Ime, MouseButton, MouseScrollDelta};
use winit::keyboard::ModifiersState;
use winit::window::Theme;

use super::super::{
    ColorScheme, ImeEvent, Modifiers, PointerButton, Touch, TouchPhase, WheelDelta, WindowEvent,
};
use super::keys;

// ========================================================================
// Data Structures
// ========================================================================

/// A window event as winit gave it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RawEvent<'a>(pub(super) &'a event::WindowEvent);

// ========================================================================
// Functions
// ========================================================================

/// What `event` says.
pub(super) fn event_of(event: &event::WindowEvent) -> WindowEvent {
    use event::WindowEvent as Raw;
    match event {
        Raw::CloseRequested => WindowEvent::CloseRequested,
        Raw::CursorLeft { .. } => WindowEvent::PointerLeft,
        Raw::CursorMoved { position, .. } => WindowEvent::PointerMoved(*position),
        Raw::DroppedFile(path) => WindowEvent::FileDropped(path.clone()),
        Raw::Focused(focused) => WindowEvent::Focused(*focused),
        Raw::HoveredFile(path) => WindowEvent::FileHovered(path.clone()),
        Raw::HoveredFileCancelled => WindowEvent::FileHoverCancelled,
        Raw::Ime(ime) => WindowEvent::Ime(ime_of(ime)),
        Raw::KeyboardInput {
            event,
            is_synthetic,
            ..
        } => WindowEvent::Key(keys::key_event(event, *is_synthetic)),
        Raw::ModifiersChanged(held) => WindowEvent::ModifiersChanged(modifiers_of(held.state())),
        Raw::MouseInput { button, state, .. } => {
            WindowEvent::PointerButton(button_of(*button), *state == ElementState::Pressed)
        }
        Raw::MouseWheel { delta, .. } => WindowEvent::Wheel(match delta {
            MouseScrollDelta::LineDelta(x, y) => WheelDelta::Lines(*x, *y),
            MouseScrollDelta::PixelDelta(by) => WheelDelta::Pixels(by.x, by.y),
        }),
        Raw::Moved(position) => WindowEvent::Moved(*position),
        Raw::PinchGesture { delta, .. } => WindowEvent::Pinched(*delta),
        // macOS lets nothing be drawn on a window until it can be seen.
        Raw::Occluded(false) | Raw::RedrawRequested => WindowEvent::RedrawRequested,
        Raw::Resized(_) => WindowEvent::Resized,
        Raw::ScaleFactorChanged { scale_factor, .. } => {
            WindowEvent::ScaleFactorChanged(*scale_factor)
        }
        Raw::ThemeChanged(theme) => WindowEvent::SchemeChanged(scheme_of(*theme)),
        Raw::Touch(touch) => WindowEvent::Touched(touch_of(touch)),
        Raw::ActivationTokenDone { .. }
        | Raw::AxisMotion { .. }
        | Raw::CursorEntered { .. }
        | Raw::Destroyed
        | Raw::DoubleTapGesture { .. }
        | Raw::Occluded(true)
        | Raw::PanGesture { .. }
        | Raw::RotationGesture { .. }
        | Raw::TouchpadPressure { .. } => WindowEvent::Other,
    }
}

/// The scheme `theme` is.
pub(super) fn scheme_of(theme: Theme) -> ColorScheme {
    match theme {
        Theme::Dark => ColorScheme::Dark,
        Theme::Light => ColorScheme::Light,
    }
}

/// The button `button` is.
fn button_of(button: MouseButton) -> PointerButton {
    match button {
        MouseButton::Back => PointerButton::Back,
        MouseButton::Forward => PointerButton::Forward,
        MouseButton::Left => PointerButton::Left,
        MouseButton::Middle => PointerButton::Middle,
        MouseButton::Other(number) => PointerButton::Other(number),
        MouseButton::Right => PointerButton::Right,
    }
}

/// What `ime` did.
fn ime_of(ime: &Ime) -> ImeEvent {
    match ime {
        Ime::Commit(text) => ImeEvent::Commit(text.clone()),
        Ime::Disabled => ImeEvent::Disabled,
        Ime::Enabled => ImeEvent::Enabled,
        Ime::Preedit(text, cursor) => ImeEvent::Preedit {
            cursor: *cursor,
            text: text.clone(),
        },
    }
}

/// The modifiers `state` holds.
fn modifiers_of(state: ModifiersState) -> Modifiers {
    Modifiers {
        alt: state.alt_key(),
        ctrl: state.control_key(),
        logo: state.super_key(),
        shift: state.shift_key(),
    }
}

/// The step `touch` is.
fn touch_of(touch: &event::Touch) -> Touch {
    Touch {
        id: touch.id,
        phase: match touch.phase {
            event::TouchPhase::Cancelled => TouchPhase::Cancelled,
            event::TouchPhase::Ended => TouchPhase::Ended,
            event::TouchPhase::Moved => TouchPhase::Moved,
            event::TouchPhase::Started => TouchPhase::Started,
        },
        position: touch.location,
    }
}
