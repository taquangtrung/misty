//! The event loop over winit's.

use std::fmt::{self, Debug, Formatter};

use accesskit_winit::Event as AccessEvent;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{
    self, ActiveEventLoop, ControlFlow, EventLoopClosed, EventLoopProxy, OwnedDisplayHandle,
};
use winit::monitor::MonitorHandle;
use winit::raw_window_handle::{self, HandleError, HasDisplayHandle};
use winit::window;

use super::super::{LoopHandler, Monitor, SystemError, WindowAttributes, backend};
use super::access::request_of;
use super::event::event_of;
use super::window::id_of;
use super::{RawEvent, Window};

// ========================================================================
// Data Structures
// ========================================================================

/// An event loop, not yet running, whose proxies post `T`.
pub(crate) struct EventLoop<T: 'static>(event_loop::EventLoop<Posted<T>>);

/// The running event loop, lent to its handler for one call.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ActiveLoop<'a>(pub(super) &'a ActiveEventLoop);

/// Posts to an event loop from any thread.
pub(crate) struct Proxy<T: 'static>(pub(super) EventLoopProxy<Posted<T>>);

/// The event loop's connection to the window system, to draw through.
#[derive(Clone, Debug)]
pub(crate) struct DisplayHandle(OwnedDisplayHandle);

/// What the event loop's inbox holds.
#[derive(Debug)]
pub(super) enum Posted<T> {
    /// What an assistive technology asked, from an accessibility adapter.
    Access(AccessEvent),
    /// What a proxy posted.
    Proxy(T),
}

/// Hands winit's calls on to a [`LoopHandler`].
struct Bridge<'a, H>(&'a mut H);

// ========================================================================
// EventLoop Implementations
// ========================================================================

impl<T: 'static> EventLoop<T> {
    /// An event loop; one for the life of the program, made on its main
    /// thread.
    pub(crate) fn new() -> Result<Self, SystemError> {
        Ok(Self(event_loop::EventLoop::with_user_event().build()?))
    }

    /// A proxy posting to this loop.
    pub(crate) fn proxy(&self) -> Proxy<T> {
        Proxy(self.0.create_proxy())
    }

    /// Runs until the handler has it exit.
    pub(crate) fn run(self, handler: &mut impl LoopHandler<T>) -> Result<(), SystemError> {
        Ok(self.0.run_app(&mut Bridge(handler))?)
    }
}

// ========================================================================
// ActiveLoop Implementations
// ========================================================================

impl ActiveLoop<'_> {
    /// Opens a window with `attributes`, hidden.
    pub(crate) fn create_window(
        self,
        attributes: &WindowAttributes,
    ) -> Result<Window, SystemError> {
        Window::open(self.0, attributes)
    }

    /// The connection to the window system.
    pub(crate) fn display(self) -> DisplayHandle {
        DisplayHandle(self.0.owned_display_handle())
    }

    /// Has the loop end after this call.
    pub(crate) fn exit(self) {
        self.0.exit();
    }

    /// The displays there are now.
    pub(crate) fn monitors(self) -> Vec<Monitor> {
        let monitor_of = |monitor: MonitorHandle| Monitor {
            position: monitor.position(),
            scale_factor: monitor.scale_factor(),
            size: monitor.size(),
        };
        self.0.available_monitors().map(monitor_of).collect()
    }
}

// ========================================================================
// Proxy Implementations
// ========================================================================

impl<T: 'static> Proxy<T> {
    /// Posts `posted`, waking the loop; it comes back once the loop has
    /// ended.
    pub(crate) fn send(&self, posted: T) -> Result<(), T> {
        self.0
            .send_event(Posted::Proxy(posted))
            .map_err(|EventLoopClosed(returned)| match returned {
                Posted::Proxy(posted) => posted,
                Posted::Access(_) => unreachable!("what a proxy posts comes back as it was"),
            })
    }
}

impl<T: 'static> Clone for Proxy<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: 'static> Debug for Proxy<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("Proxy").finish_non_exhaustive()
    }
}

// ========================================================================
// DisplayHandle Implementations
// ========================================================================

impl HasDisplayHandle for DisplayHandle {
    fn display_handle(&self) -> Result<raw_window_handle::DisplayHandle<'_>, HandleError> {
        self.0.display_handle()
    }
}

// ========================================================================
// Posted Implementations
// ========================================================================

impl<T> From<AccessEvent> for Posted<T> {
    fn from(event: AccessEvent) -> Self {
        Self::Access(event)
    }
}

// ========================================================================
// Bridge Implementations
// ========================================================================

impl<T: 'static, H: LoopHandler<T>> ApplicationHandler<Posted<T>> for Bridge<'_, H> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.0.resumed(lent(event_loop));
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Posted<T>) {
        let event_loop = lent(event_loop);
        match event {
            Posted::Access(event) => {
                let request = request_of(event.window_event);
                self.0
                    .access_requested(event_loop, id_of(event.window_id), request);
            }
            Posted::Proxy(posted) => self.0.posted(event_loop, posted),
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window: window::WindowId,
        event: WindowEvent,
    ) {
        self.0.window_event(
            lent(event_loop),
            id_of(window),
            &event_of(&event),
            backend::RawEvent::Winit(RawEvent(&event)),
        );
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let deadline = self.0.about_to_wait(lent(event_loop));
        event_loop.set_control_flow(deadline.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

// ========================================================================
// Functions
// ========================================================================

/// `event_loop` as a handler is lent it.
fn lent(event_loop: &ActiveEventLoop) -> backend::ActiveLoop<'_> {
    backend::ActiveLoop::Winit(ActiveLoop(event_loop))
}
