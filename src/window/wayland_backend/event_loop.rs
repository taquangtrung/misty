//! The event loop: sleeps until the compositor or a proxy has something to
//! say, a key repeats, or the handler's deadline comes.

use std::cell::{Cell, RefCell};
use std::fmt::{self, Debug, Formatter};
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use raw_window_handle::{self as handles, HandleError, HasDisplayHandle};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use smithay_client_toolkit::globals::GlobalData;
use smithay_client_toolkit::reexports::client::globals::registry_queue_init;
use smithay_client_toolkit::reexports::client::{Connection, EventQueue, backend::WaylandError};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shell::xdg::XdgSurface;
use smithay_client_toolkit::shell::xdg::popup::Popup;
use smithay_client_toolkit::shell::xdg::window::WindowDecorations;
use wayland_backend::client::Backend;

use super::super::{
    AccessRequest, CursorIcon, LogicalSize, LoopHandler, Monitor, PhysicalPosition, PhysicalSize,
    PopupAttributes, SystemError, WindowAttributes, WindowEvent, WindowId, backend,
};
use super::popup::{LogicalRect, PopupStatus, PopupSurface, positioner};
use super::state::State;
use super::text_input::TextWish;
use super::title_bar::TitleBar;
use super::window::{Status, Surface};
use super::{PopupWindow, RawEvent, Window};

// ========================================================================
// Data Structures
// ========================================================================

/// An event loop, not yet running, whose proxies post `T`.
pub(crate) struct EventLoop<T: 'static> {
    client: Client,
    inbox: Receiver<Posted<T>>,
    proxy: Proxy<T>,
    /// Readable when a proxy has posted.
    woken: UnixStream,
}

/// The running event loop, lent to its handler for one call.
#[derive(Clone, Copy)]
pub(crate) struct ActiveLoop<'a>(&'a Client);

/// Posts to an event loop from any thread.
pub(crate) struct Proxy<T: 'static> {
    outbox: Sender<Posted<T>>,
    wake: Arc<UnixStream>,
}

/// The event loop's connection to the compositor, to draw through.
#[derive(Clone, Debug)]
pub(crate) struct DisplayHandle(Backend);

/// The connection to the compositor and what it has said. Its cells are
/// borrowed only while no handler runs, so a handler may open windows.
struct Client {
    connection: Connection,
    /// Whether the handler asked for the loop to end.
    exiting: Cell<bool>,
    /// The number of the last window opened.
    last_window: Cell<u64>,
    queue: RefCell<EventQueue<State>>,
    state: RefCell<State>,
}

/// What the event loop's inbox holds.
enum Posted<T> {
    /// What an assistive technology asked of a window.
    Access(WindowId, AccessRequest),
    /// What a proxy posted.
    Proxy(T),
}

// ========================================================================
// EventLoop Implementations
// ========================================================================

impl<T: 'static> EventLoop<T> {
    /// An event loop connected to the compositor of `WAYLAND_DISPLAY`.
    pub(crate) fn new() -> Result<Self, SystemError> {
        let connection = Connection::connect_to_env()?;
        let (globals, mut queue) = registry_queue_init::<State>(&connection)?;
        let mut state = State::new(&globals, &queue.handle())?;
        // Hears of the displays before the first window asks.
        queue.roundtrip(&mut state)?;
        let (outbox, inbox) = mpsc::channel();
        let (woken, wake) = UnixStream::pair()?;
        woken.set_nonblocking(true)?;
        wake.set_nonblocking(true)?;
        Ok(Self {
            client: Client {
                connection,
                exiting: Cell::new(false),
                last_window: Cell::new(0),
                queue: RefCell::new(queue),
                state: RefCell::new(state),
            },
            inbox,
            proxy: Proxy {
                outbox,
                wake: Arc::new(wake),
            },
            woken,
        })
    }

    /// A proxy posting to this loop.
    pub(crate) fn proxy(&self) -> Proxy<T> {
        self.proxy.clone()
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
        client.connection.flush().or_else(accept_full)?;
        Ok(())
    }

    /// Hands on what was posted and what happened, then has the windows that
    /// want it drawn.
    fn deliver(&self, handler: &mut impl LoopHandler<T>) {
        let client = &self.client;
        for posted in self.inbox.try_iter() {
            match posted {
                Posted::Access(window, request) => {
                    handler.access_requested(client.lent(), window, request);
                }
                Posted::Proxy(posted) => handler.posted(client.lent(), posted),
            }
        }
        client.state.borrow_mut().repeat_key(Instant::now());
        // Read anew each time: a handler that opens a window adds to them.
        loop {
            let next = client.state.borrow_mut().events.pop_front();
            let Some((window, event)) = next else {
                break;
            };
            client.tell(handler, window, &event);
        }
        for window in client.take_redraws() {
            client.tell(handler, window, &WindowEvent::RedrawRequested);
        }
        let mut state = client.state.borrow_mut();
        state.windows.retain(|window| window.strong_count() > 0);
        state.popups.retain(|popup| popup.strong_count() > 0);
    }

    /// Sleeps until there is something to deliver or `deadline` comes, and
    /// takes in what the compositor said.
    fn wait(&self, deadline: Option<Instant>) -> Result<(), SystemError> {
        let client = &self.client;
        let mut queue = client.queue.borrow_mut();
        let mut state = client.state.borrow_mut();
        state.apply_cursor(&client.connection);
        state.apply_text_wish();
        state.apply_raises(&queue.handle());
        client.connection.flush().or_else(accept_full)?;
        // Without a guard there are events read already.
        if let Some(guard) = queue.prepare_read() {
            let deadline = match state.has_work() {
                true => Some(Instant::now()),
                false => earliest(deadline, state.keys.next_repeat()),
            };
            let timeout = deadline
                .map(|deadline| deadline.saturating_duration_since(Instant::now()))
                .map(timespec);
            let connection = guard.connection_fd();
            let files = state.drag.as_ref().and_then(|drag| drag.list.as_ref());
            let mut waited = vec![
                PollFd::new(&connection, PollFlags::IN),
                PollFd::from_borrowed_fd(self.woken.as_fd(), PollFlags::IN),
            ];
            waited.extend(files.map(|files| PollFd::new(files, PollFlags::IN)));
            match poll(&mut waited, timeout.as_ref()) {
                Ok(_) | Err(Errno::INTR) => {}
                Err(error) => return Err(error.into()),
            }
            let has_come =
                |index: usize| waited.get(index).is_some_and(|fd| !fd.revents().is_empty());
            let (said, posted, files) = (has_come(0), has_come(1), has_come(2));
            drop(waited);
            if said {
                match guard.read() {
                    Ok(_) => {}
                    Err(error) => accept_full(error)?,
                }
            }
            if posted {
                self.drain_wakes()?;
            }
            if files {
                state.read_drag();
            }
        }
        queue.dispatch_pending(&mut state)?;
        Ok(())
    }

    /// Empties the stream the proxies wake the loop through.
    fn drain_wakes(&self) -> Result<(), SystemError> {
        let mut bytes = [0; 64];
        loop {
            match (&self.woken).read(&mut bytes) {
                Ok(0) => return Ok(()),
                Ok(_) => {}
                Err(error) if error.kind() == ErrorKind::WouldBlock => return Ok(()),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(error.into()),
            }
        }
    }
}

// ========================================================================
// Client Implementations
// ========================================================================

impl Client {
    /// The loop as a handler is lent it.
    fn lent(&self) -> backend::ActiveLoop<'_> {
        backend::ActiveLoop::Own(ActiveLoop(self))
    }

    /// Tells `handler` that `event` happened to `window`.
    fn tell<T>(&self, handler: &mut impl LoopHandler<T>, window: WindowId, event: &WindowEvent) {
        let raw = backend::RawEvent::Own(RawEvent(event));
        handler.window_event(self.lent(), window, event, raw);
    }

    /// The windows to draw now, whose requests this answers.
    fn take_redraws(&self) -> Vec<WindowId> {
        let state = self.state.borrow();
        let mut redraws = Vec::new();
        for window in state.surfaces() {
            let shows_with_frame = window.title_bar().draw();
            let mut status = window.status();
            status.redraw |= shows_with_frame;
            if status.wants_drawing() {
                status.redraw = false;
                redraws.push(window.id);
            }
        }
        redraws
    }
}

impl State {
    /// Whether there is something to deliver without waiting.
    fn has_work(&self) -> bool {
        !self.events.is_empty()
            || self
                .surfaces()
                .any(|window| window.status().wants_drawing() || window.title_bar().is_dirty())
    }
}

impl Status {
    /// Whether a redraw was asked for and may be done now.
    fn wants_drawing(&self) -> bool {
        self.redraw && self.configured && !self.waiting
    }
}

// ========================================================================
// ActiveLoop Implementations
// ========================================================================

impl ActiveLoop<'_> {
    /// Opens a window with `attributes`, returning once the compositor has
    /// said how big it is. It shows with its first frame.
    pub(crate) fn create_window(
        self,
        attributes: &WindowAttributes,
    ) -> Result<Window, SystemError> {
        let client = self.0;
        let mut queue = client.queue.borrow_mut();
        let mut state = client.state.borrow_mut();
        let handle = queue.handle();
        let decorations = match attributes.decorations {
            true => WindowDecorations::RequestServer,
            false => WindowDecorations::ClientOnly,
        };
        let surface = state.compositor.create_surface(&handle);
        let viewport = state
            .viewporter
            .as_ref()
            .map(|viewporter| viewporter.get_viewport(&surface, &handle, GlobalData));
        // A fractional scale is shown through a viewport.
        let fractional_scale = state
            .fractional_scales
            .as_ref()
            .filter(|_| viewport.is_some())
            .map(|scales| scales.get_fractional_scale(&surface, &handle, surface.clone()));
        let toplevel = state.shell.create_window(surface, decorations, &handle);
        toplevel.set_title(attributes.title.as_str());
        if let Some(app_id) = &attributes.app_id {
            toplevel.set_app_id(app_id.as_str());
        }
        if attributes.maximized {
            toplevel.set_maximized();
        }
        toplevel.commit();
        let id = client.last_window.get() + 1;
        client.last_window.set(id);
        let surface = Arc::new(Surface {
            backend: client.connection.backend(),
            compositor: Arc::clone(&state.compositor),
            fractional_scale,
            id: WindowId::from(id),
            min_size: attributes.min_size,
            press: Arc::clone(&state.press),
            queue: handle,
            status: Mutex::new(Status {
                configured: false,
                cursor: CursorIcon::Default,
                focused: false,
                fullscreen: false,
                maximized: attributes.maximized,
                raise: false,
                redraw: false,
                restored: attributes.size,
                scale_factor: 1.0,
                size: attributes.size,
                text: TextWish::default(),
                transparent: attributes.transparent,
                waiting: false,
            }),
            title_bar: Mutex::new(TitleBar::new(&attributes.title, attributes.decorations)),
            toplevel,
            viewport,
        });
        state.windows.push(Arc::downgrade(&surface));
        if id == 1 {
            state.raise_first(&surface);
        }
        while !surface.status().configured {
            queue.roundtrip(&mut state)?;
        }
        Ok(Window(surface))
    }

    /// Opens a popup with `attributes` over `parent`, returning once the
    /// compositor has placed it. It shows with its first frame.
    pub(crate) fn open_popup(
        self,
        parent: &Window,
        attributes: &PopupAttributes,
    ) -> Result<PopupWindow, SystemError> {
        let client = self.0;
        let mut queue = client.queue.borrow_mut();
        let mut state = client.state.borrow_mut();
        let handle = queue.handle();
        let Status {
            scale_factor, size, ..
        } = *parent.0.status();
        let anchor = LogicalRect::covering(
            attributes.anchor_position,
            attributes.anchor_size,
            scale_factor,
        );
        // A submenu goes over the menu its item is in, not the window.
        let over = state
            .open_popups()
            .filter(|popup| popup.owner == parent.0.id)
            .filter_map(|popup| popup.rect().map(|rect| (popup, rect)))
            .filter(|(_, rect)| anchor.is_in(rect))
            .last();
        let (parent_surface, parent_rect) = match &over {
            Some((popup, rect)) => (popup.popup.xdg_surface(), *rect),
            None => {
                let rect = parent.0.title_bar().around(size);
                (parent.0.toplevel.xdg_surface(), rect)
            }
        };
        // Rounded up, so nothing at the edge is cut.
        let mut size: LogicalSize<i32> = LogicalSize::<f64>::new(
            (attributes.size.width / scale_factor).ceil(),
            (attributes.size.height / scale_factor).ceil(),
        )
        .cast();
        if let Some((width, height)) = state.largest_display() {
            size.width = size.width.min(width);
            size.height = size.height.min(height);
        }
        let positioner = positioner(&state.shell, attributes.edge, anchor, parent_rect, size)?;
        let surface = state.compositor.create_surface(&handle);
        let viewport = state
            .viewporter
            .as_ref()
            .map(|viewporter| viewporter.get_viewport(&surface, &handle, GlobalData));
        let popup = Popup::from_surface(
            Some(parent_surface),
            &positioner,
            &handle,
            surface,
            &state.shell,
        )?;
        popup.wl_surface().commit();
        let popup = Arc::new(PopupSurface {
            backend: client.connection.backend(),
            owner: parent.0.id,
            parent_position: parent_rect.position,
            popup,
            scale_factor,
            status: Mutex::new(PopupStatus::Waiting),
            viewport,
        });
        state.popups.push(Arc::downgrade(&popup));
        while *popup.status() == PopupStatus::Waiting {
            queue.roundtrip(&mut state)?;
        }
        Ok(PopupWindow(popup))
    }

    /// The connection to the compositor.
    pub(crate) fn display(self) -> DisplayHandle {
        DisplayHandle(self.0.connection.backend())
    }

    /// Has the loop end after this call.
    pub(crate) fn exit(self) {
        self.0.exiting.set(true);
    }

    /// The displays there are now, each of the size and place the desktop
    /// is laid out with.
    pub(crate) fn monitors(self) -> Vec<Monitor> {
        let state = self.0.state.borrow();
        let outputs = state.outputs.outputs();
        outputs
            .filter_map(|output| state.outputs.info(&output))
            .filter_map(|info| {
                let mode = info.modes.iter().find(|mode| mode.current)?;
                let (width, height) = mode.dimensions;
                let (x, y) = info.logical_position.unwrap_or(info.location);
                Some(Monitor {
                    position: PhysicalPosition::new(x * info.scale_factor, y * info.scale_factor),
                    scale_factor: f64::from(info.scale_factor),
                    size: PhysicalSize::new(width.unsigned_abs(), height.unsigned_abs()),
                })
            })
            .collect()
    }
}

impl Debug for ActiveLoop<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("ActiveLoop").finish_non_exhaustive()
    }
}

// ========================================================================
// Proxy Implementations
// ========================================================================

impl<T: 'static> Proxy<T> {
    /// Posts `posted`, waking the loop; it comes back once the loop has
    /// ended.
    pub(crate) fn send(&self, posted: T) -> Result<(), T> {
        self.post(Posted::Proxy(posted))
            .map_err(|returned| match returned {
                Posted::Proxy(posted) => posted,
                Posted::Access(..) => unreachable!("what a proxy posts comes back as it was"),
            })
    }

    /// Posts what an assistive technology asked of `window`.
    pub(super) fn ask(&self, window: WindowId, request: AccessRequest) {
        // A loop that has ended has no window left to ask.
        let _ = self.post(Posted::Access(window, request));
    }

    /// Posts `posted` and wakes the loop.
    fn post(&self, posted: Posted<T>) -> Result<(), Posted<T>> {
        self.outbox.send(posted).map_err(|error| error.0)?;
        // A full stream wakes the loop as well as one more byte would.
        let _ = (&*self.wake).write(&[0]);
        Ok(())
    }
}

impl<T: 'static> Clone for Proxy<T> {
    fn clone(&self) -> Self {
        Self {
            outbox: self.outbox.clone(),
            wake: Arc::clone(&self.wake),
        }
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
    fn display_handle(&self) -> Result<handles::DisplayHandle<'_>, HandleError> {
        self.0.display_handle()
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The sooner of two deadlines, either of which may be none.
fn earliest(first: Option<Instant>, second: Option<Instant>) -> Option<Instant> {
    [first, second].into_iter().flatten().min()
}

/// Takes a socket that is full, or has nothing to read, for no error: the
/// next turn of the loop tries again.
fn accept_full(error: WaylandError) -> Result<(), WaylandError> {
    match error {
        WaylandError::Io(error) if error.kind() == ErrorKind::WouldBlock => Ok(()),
        error => Err(error),
    }
}

/// `duration` as the system takes it.
fn timespec(duration: Duration) -> Timespec {
    Timespec {
        tv_nsec: duration.subsec_nanos().into(),
        tv_sec: i64::try_from(duration.as_secs()).unwrap_or(i64::MAX),
    }
}
