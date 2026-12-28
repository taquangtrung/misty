//! Brings a window to the front. A compositor allows it only to an app that
//! shows, by a token, that the user has just used it.

use std::{env, mem};

use smithay_client_toolkit::activation::{ActivationHandler, RequestData, RequestDataExt};
use smithay_client_toolkit::delegate_activation;
use smithay_client_toolkit::reexports::client::QueueHandle;
use smithay_client_toolkit::reexports::client::protocol::wl_seat::WlSeat;
use smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface;

use super::super::WindowId;
use super::state::State;
use super::window::Surface;

// ========================================================================
// Constants
// ========================================================================

/// Where what started the app leaves the token for its first window.
const STARTUP_TOKEN: &str = "XDG_ACTIVATION_TOKEN";

// ========================================================================
// Data Structures
// ========================================================================

/// A token asked for, to bring `window` to the front with.
pub(super) struct Raise {
    request: RequestData,
    window: WindowId,
}

// ========================================================================
// State Implementations
// ========================================================================

impl State {
    /// Asks to bring the windows that want it to the front, or to have them
    /// marked for the user.
    pub(super) fn apply_raises(&mut self, queue: &QueueHandle<Self>) {
        for window in self.surfaces() {
            let (is_raised, is_marked, is_focused) = {
                let mut status = window.status();
                let is_raised = mem::take(&mut status.raise);
                let is_marked = mem::take(&mut status.attention);
                (is_raised, is_marked, status.focused)
            };
            if is_focused || !(is_raised || is_marked) {
                continue;
            }
            let Some(activation) = &self.activation else {
                log::debug!("the compositor lets no app bring its windows to the front");
                continue;
            };
            let user = self.keys.focus.and_then(|id| self.window(id));
            // Without a sign of the user, the compositor only marks it.
            let press = self.last_used.clone().filter(|_| is_raised);
            let request = RequestData {
                app_id: None,
                seat_and_serial: press.map(|press| (press.seat, press.serial)),
                surface: user
                    .filter(|_| is_raised)
                    .map(|user| user.wl_surface().clone()),
            };
            let raise = Raise {
                request,
                window: window.id,
            };
            activation.request_token_with_data(queue, raise);
        }
    }

    /// Brings `window`, the first opened, to the front, when what started the
    /// app left a token for it.
    pub(super) fn raise_first(&self, window: &Surface) {
        if let (Some(activation), Ok(token)) = (&self.activation, env::var(STARTUP_TOKEN)) {
            activation.activate::<Self>(window.wl_surface(), token);
        }
    }
}

// ========================================================================
// What the compositor says
// ========================================================================

impl RequestDataExt for Raise {
    fn app_id(&self) -> Option<&str> {
        self.request.app_id()
    }

    fn seat_and_serial(&self) -> Option<(&WlSeat, u32)> {
        self.request.seat_and_serial()
    }

    fn surface(&self) -> Option<&WlSurface> {
        self.request.surface()
    }
}

impl ActivationHandler for State {
    type RequestData = Raise;

    fn new_token(&mut self, token: String, raise: &Raise) {
        if let (Some(activation), Some(window)) = (&self.activation, self.window(raise.window)) {
            activation.activate::<Self>(window.wl_surface(), token);
        }
    }
}

delegate_activation!(State, Raise);
