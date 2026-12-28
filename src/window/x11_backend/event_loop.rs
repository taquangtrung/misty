//! The event loop: sleeps until the X server or a proxy has something to
//! say, or the handler's deadline comes.

use std::cell::{Cell, RefCell};
use std::fmt::{self, Debug, Formatter};
use std::os::fd::AsFd;
use std::sync::Arc;
use std::time::Instant;

use x11rb::connection::Connection;

use super::super::linux::{Mailbox, Posted, Proxy, RawEvent, sleep};
use super::super::{
    DragData, DragLabel, LoopHandler, Monitor, PhysicalPosition, PopupAttributes, SystemError,
    WindowAttributes, WindowEvent, WindowId, backend,
};
use super::popup::PopupSurface;
use super::server::Server;
use super::state::State;
use super::window::Surface;
use super::{DisplayHandle, DragIcon, PopupWindow, Window};

// ========================================================================
// Data Structures
// ========================================================================

/// An event loop, not yet running, whose proxies post `T`.
pub(crate) struct EventLoop<T: 'static> {
    client: Client,
    mailbox: Mailbox<T>,
}

/// The running event loop, lent to its handler for one call.
#[derive(Clone, Copy)]
pub(crate) struct ActiveLoop<'a>(&'a Client);

/// The connection to the X server and what it has said. The cell is
/// borrowed only while no handler runs, so a handler may open windows.
struct Client {
    /// Whether the handler asked for the loop to end.
    exiting: Cell<bool>,
    server: Arc<Server>,
    state: RefCell<State>,
}

// ========================================================================
// EventLoop Implementations
// ========================================================================

impl<T: 'static> EventLoop<T> {
    /// An event loop connected to the X server of `DISPLAY`.
    pub(crate) fn new() -> Result<Self, SystemError> {
        let server = Arc::new(Server::connect()?);
        let state = State::new(Arc::clone(&server))?;
        Ok(Self {
            client: Client {
                exiting: Cell::new(false),
                server,
                state: RefCell::new(state),
            },
            mailbox: Mailbox::new()?,
        })
    }

    /// A proxy posting to this loop.
    pub(crate) fn proxy(&self) -> Proxy<T> {
        self.mailbox.proxy()
    }

    /// Runs until the handler has it exit.
    pub(crate) fn run(self, handler: &mut impl LoopHandler<T>) -> Result<(), SystemError> {
        let client = &self.client;
        handler.resumed(client.lent());
        while !client.exiting.get() {
            self.deliver(handler);
            if client.exiting.get() {
                break;
            }
            let deadline = handler.about_to_wait(client.lent());
            if client.exiting.get() {
                break;
            }
            self.wait(deadline)?;
        }
        client.server.connection.flush()?;
        Ok(())
    }

    /// Hands on what was posted and what happened, then has the windows that
    /// want it drawn.
    fn deliver(&self, handler: &mut impl LoopHandler<T>) {
        let client = &self.client;
        for posted in self.mailbox.take() {
            match posted {
                Posted::Access(window, request) => {
                    handler.access_requested(client.lent(), window, request);
                }
                Posted::Proxy(posted) => handler.posted(client.lent(), posted),
            }
        }
        // Read anew each time: a handler that opens a window adds to them.
        loop {
            let next = client.state.borrow_mut().events.pop_front();
            let Some((window, event)) = next else {
                break;
            };
            client.tell(handler, WindowId::from(u64::from(window)), &event);
        }
        for window in client.take_redraws() {
            client.tell(handler, window.name(), &WindowEvent::RedrawRequested);
            window.finish_resize();
        }
        client.state.borrow_mut().drop_closed();
    }

    /// Sleeps until there is something to deliver or `deadline` comes, and
    /// takes in what the server said.
    fn wait(&self, deadline: Option<Instant>) -> Result<(), SystemError> {
        let connection = &self.client.server.connection;
        let mut state = self.client.state.borrow_mut();
        // Sending may read as well, and what was read is not waited for. The
        // input method is told again after each read, as it may be ready for
        // more only then.
        loop {
            state.apply_text_wish();
            connection.flush()?;
            if !state.take_in()? {
                break;
            }
        }
        if state.has_work() {
            return Ok(());
        }
        let ready = sleep(
            &[connection.stream().as_fd(), self.mailbox.as_fd()],
            deadline,
        )?;
        if ready.last() == Some(&true) {
            self.mailbox.drain_wakes()?;
        }
        state.take_in()?;
        Ok(())
    }
}

// ========================================================================
// Client Implementations
// ========================================================================

impl Client {
    /// The loop as a handler is lent it.
    fn lent(&self) -> backend::ActiveLoop<'_> {
        backend::ActiveLoop::X11(ActiveLoop(self))
    }

    /// Tells `handler` that `event` happened to `window`.
    fn tell<T>(&self, handler: &mut impl LoopHandler<T>, window: WindowId, event: &WindowEvent) {
        let raw = backend::RawEvent::Own(RawEvent(event));
        handler.window_event(self.lent(), window, event, raw);
    }

    /// The windows to draw now, whose requests this answers.
    fn take_redraws(&self) -> Vec<Arc<Surface>> {
        let state = self.state.borrow();
        state
            .surfaces()
            .filter(|window| std::mem::take(&mut window.status().redraw))
            .collect()
    }
}

impl State {
    /// Whether there is something to deliver without waiting.
    fn has_work(&self) -> bool {
        !self.events.is_empty() || self.surfaces().any(|window| window.status().redraw)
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
        let mut state = self.0.state.borrow_mut();
        let position = attributes.position.unwrap_or_default();
        let scale_factor = state.scale_at(PhysicalPosition::new(position.x, position.y));
        let surface = Arc::new(Surface::open(&self.0.server, attributes, scale_factor)?);
        state.windows.push(Arc::downgrade(&surface));
        Ok(Window(surface))
    }

    /// Opens a popup with `attributes` over `parent`.
    pub(crate) fn open_popup(
        self,
        parent: &Window,
        attributes: &PopupAttributes,
    ) -> Result<PopupWindow, SystemError> {
        let popup = Arc::new(PopupSurface::open(&parent.0, attributes)?);
        self.0.state.borrow_mut().add_popup(&popup);
        Ok(PopupWindow(popup))
    }

    /// Has the press held on `window` drag `data` to other apps, with
    /// `label` beside the pointer.
    pub(crate) fn drag_out(
        self,
        window: &Window,
        data: &DragData,
        label: &DragLabel,
    ) -> Option<DragIcon> {
        let mut state = self.0.state.borrow_mut();
        state.drag_out(window.0.id, data, label)
    }

    /// Moves and sizes `popup` as `attributes` over `parent` now say.
    pub(crate) fn move_popup(
        self,
        popup: &PopupWindow,
        parent: &Window,
        attributes: &PopupAttributes,
    ) -> Result<(), SystemError> {
        popup.0.move_to(&parent.0, attributes)
    }

    /// The connection to the X server.
    pub(crate) fn display(self) -> DisplayHandle {
        DisplayHandle(Arc::clone(&self.0.server))
    }

    /// Has the loop end after this call.
    pub(crate) fn exit(self) {
        self.0.exiting.set(true);
    }

    /// The displays there are now.
    pub(crate) fn monitors(self) -> Vec<Monitor> {
        let state = self.0.state.borrow();
        let chosen = state.chosen_scale();
        let monitors = state.monitors.iter().map(|monitor| Monitor {
            scale_factor: chosen.unwrap_or(monitor.scale_factor),
            ..*monitor
        });
        monitors.collect()
    }
}

impl Debug for ActiveLoop<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("ActiveLoop").finish_non_exhaustive()
    }
}
