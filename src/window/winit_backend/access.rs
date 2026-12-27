//! Accessibility over AccessKit's winit adapter.

use accesskit::TreeUpdate;
use accesskit_winit::{Adapter, WindowEvent as Asked};

use super::super::AccessRequest;
use super::{ActiveLoop, Proxy, RawEvent, Window};

// ========================================================================
// Data Structures
// ========================================================================

/// Shows one window's accessibility tree to assistive technologies.
pub(crate) struct AccessAdapter(Adapter);

// ========================================================================
// AccessAdapter Implementations
// ========================================================================

impl AccessAdapter {
    /// The adapter of `window`, which must not have been shown yet; what is
    /// asked of the window comes through the loop of `proxy`.
    pub(crate) fn new<T: Send + 'static>(
        event_loop: ActiveLoop<'_>,
        window: &Window,
        proxy: &Proxy<T>,
    ) -> Self {
        Self(Adapter::with_event_loop_proxy(
            event_loop.0,
            &window.0,
            proxy.0.clone(),
        ))
    }

    /// Follows `event`, which happened to its `window`.
    pub(crate) fn follow(&mut self, window: &Window, event: RawEvent<'_>) {
        self.0.process_event(&window.0, event.0);
    }

    /// Sends the tree `update` makes, if anything listens.
    pub(crate) fn update_if_active(&mut self, update: impl FnOnce() -> TreeUpdate) {
        self.0.update_if_active(update);
    }
}

// ========================================================================
// Functions
// ========================================================================

/// What `asked` asks.
pub(super) fn request_of(asked: Asked) -> AccessRequest {
    match asked {
        Asked::AccessibilityDeactivated => AccessRequest::Deactivated,
        Asked::ActionRequested(request) => AccessRequest::Action(request),
        Asked::InitialTreeRequested => AccessRequest::InitialTree,
    }
}
