//! Accessibility over AccessKit's adapter for the Linux desktop.

use accesskit::{
    ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, Rect, TreeUpdate,
};
use accesskit_unix::Adapter;

use super::super::{AccessRequest, WindowEvent, WindowId};
use super::Proxy;

// ========================================================================
// Data Structures
// ========================================================================

/// Shows one window's accessibility tree to assistive technologies.
pub(crate) struct AccessAdapter(Adapter);

/// A window event; these backends have none but the layer's own.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RawEvent<'a>(pub(crate) &'a WindowEvent);

/// Posts what is asked of one window, from the adapter's thread.
struct Asker<T: 'static> {
    proxy: Proxy<T>,
    window: WindowId,
}

// ========================================================================
// AccessAdapter Implementations
// ========================================================================

impl AccessAdapter {
    /// The adapter of `window`; what is asked of the window comes through
    /// the loop of `proxy`.
    pub(crate) fn new<T: Send + 'static>(window: WindowId, proxy: &Proxy<T>) -> Self {
        let asker = || Asker {
            proxy: proxy.clone(),
            window,
        };
        Self(Adapter::new(asker(), asker(), asker()))
    }

    /// Follows `event`, which happened to its window.
    pub(crate) fn follow(&mut self, event: RawEvent<'_>) {
        if let WindowEvent::Focused(focused) = event.0 {
            self.0.update_window_focus_state(*focused);
        }
    }

    /// Follows `event` where windows know their place on the desktop: the
    /// `bounds` of its window, with the frame and without, each left, top,
    /// right, and bottom.
    pub(crate) fn follow_bounds(
        &mut self,
        event: RawEvent<'_>,
        bounds: impl FnOnce() -> ([f64; 4], [f64; 4]),
    ) {
        if matches!(event.0, WindowEvent::Moved(_) | WindowEvent::Resized) {
            let (outer, inner) = bounds();
            let rect = |[left, top, right, bottom]: [f64; 4]| Rect::new(left, top, right, bottom);
            self.0.set_root_window_bounds(rect(outer), rect(inner));
        }
    }

    /// Sends the tree `update` makes, if anything listens.
    pub(crate) fn update_if_active(&mut self, update: impl FnOnce() -> TreeUpdate) {
        self.0.update_if_active(update);
    }
}

// ========================================================================
// Asker Implementations
// ========================================================================

impl<T: Send + 'static> ActionHandler for Asker<T> {
    fn do_action(&mut self, request: ActionRequest) {
        self.proxy.ask(self.window, AccessRequest::Action(request));
    }
}

impl<T: Send + 'static> ActivationHandler for Asker<T> {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.proxy.ask(self.window, AccessRequest::InitialTree);
        None
    }
}

impl<T: Send + 'static> DeactivationHandler for Asker<T> {
    fn deactivate_accessibility(&mut self) {
        self.proxy.ask(self.window, AccessRequest::Deactivated);
    }
}
