//! Two fingers pinching a touchpad.

use smithay_client_toolkit::globals::GlobalData;
use smithay_client_toolkit::reexports::client::{Connection, Dispatch, QueueHandle};
use smithay_client_toolkit::reexports::protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gesture_pinch_v1::{self, ZwpPointerGesturePinchV1};
use smithay_client_toolkit::reexports::protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gestures_v1::{self, ZwpPointerGesturesV1};

use super::super::WindowEvent;
use super::super::linux::Pinch;
use super::state::State;

// ========================================================================
// What the compositor says
// ========================================================================

impl Dispatch<ZwpPointerGesturePinchV1, GlobalData> for State {
    fn event(
        state: &mut Self,
        _: &ZwpPointerGesturePinchV1,
        event: zwp_pointer_gesture_pinch_v1::Event,
        _: &GlobalData,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwp_pointer_gesture_pinch_v1::Event::Begin { surface, .. } => {
                let target = state.target_of(&surface);
                state.pinch = target.map(|(window, _)| Pinch::over(window.id));
            }
            zwp_pointer_gesture_pinch_v1::Event::Update { scale, .. } => {
                if let Some(pinch) = &mut state.pinch
                    && let Some(grown) = pinch.step_to(scale)
                {
                    let event = WindowEvent::Pinched(grown);
                    state.events.push_back((pinch.window, event));
                }
            }
            zwp_pointer_gesture_pinch_v1::Event::End { .. } => state.pinch = None,
            _ => {}
        }
    }
}

impl Dispatch<ZwpPointerGesturesV1, GlobalData> for State {
    fn event(
        _: &mut Self,
        _: &ZwpPointerGesturesV1,
        _: zwp_pointer_gestures_v1::Event,
        _: &GlobalData,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
