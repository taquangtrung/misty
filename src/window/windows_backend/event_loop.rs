//! The event loop. What Windows says of a window comes as calls of its
//! procedure, which adds it to a queue; a turn of the loop hands the queue
//! on. While the user moves or sizes a window, or has a menu open, a loop of
//! the system's runs instead, and the turns are taken by a message to the
//! loop's own window that each event posts.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fmt::{self, Debug, Formatter};
use std::rc::{Rc, Weak as LocalWeak};
use std::sync::{Arc, Weak};
use std::time::Instant;

use raw_window_handle::{HandleError, HasDisplayHandle};

use super::super::mailbox::{Mailbox, Posted};
use super::super::turns::Turns;
use super::super::{
    DragData, DragLabel, LoopHandler, Monitor, PopupAttributes, SystemError, WindowAttributes,
    WindowEvent, WindowId, backend,
};
use super::drag::DragOut;
use super::keyboard::Keyboard;
use super::popup::PopupSurface;
use super::system::{self, Handle, Timer};
use super::window::Surface;
use super::{DragIcon, PopupWindow, Proxy, RawEvent, Window};

// ========================================================================
// Data Structures
// ========================================================================

/// An event loop, not yet running, whose proxies post `T`.
pub(crate) struct EventLoop<T: 'static> {
    client: Rc<Client>,
    mailbox: Mailbox<T>,
}

/// The running event loop, lent to its handler for one call.
#[derive(Clone, Copy)]
pub(crate) struct ActiveLoop<'a>(&'a Client);

/// Windows has one display server, and no handle for it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DisplayHandle;

/// What the loop shares with the procedure of its windows. No cell stays
/// borrowed over a call into the system, which may call the procedure.
pub(super) struct Client {
    /// When the handler is to be called next, if nothing happens before.
    deadline: Cell<Option<Instant>>,
    /// The drag to begin once this turn is over.
    pub(super) drag_out: RefCell<Option<DragOut>>,
    /// What happened and was not handed on yet.
    events: RefCell<VecDeque<(WindowId, WindowEvent)>>,
    /// Whether the handler asked for the loop to end.
    exiting: Cell<bool>,
    /// The loop's own window, never shown, which wakes it.
    hub: Handle,
    /// Whether a message to take a turn is under way.
    is_waking: Cell<bool>,
    pub(super) keyboard: RefCell<Keyboard>,
    /// The popups opened, some of which may be gone.
    popups: RefCell<Vec<Weak<PopupSurface>>>,
    /// The windows opened, some of which may be gone.
    surfaces: RefCell<Vec<Weak<Surface>>>,
    turns: Turns,
}

thread_local! {
    /// The loop of this thread, where the procedure finds it.
    static CLIENT: RefCell<LocalWeak<Client>> = RefCell::default();
}

// ========================================================================
// EventLoop Implementations
// ========================================================================

impl<T: 'static> EventLoop<T> {
    /// An event loop for the windows of this thread.
    pub(crate) fn new() -> Result<Self, SystemError> {
        system::prepare()?;
        let hub = system::open_hub()?;
        let client = Rc::new(Client {
            deadline: Cell::default(),
            drag_out: RefCell::default(),
            events: RefCell::default(),
            exiting: Cell::default(),
            hub,
            is_waking: Cell::default(),
            keyboard: RefCell::default(),
            popups: RefCell::default(),
            surfaces: RefCell::default(),
            turns: Turns::default(),
        });
        CLIENT.set(Rc::downgrade(&client));
        Ok(Self {
            mailbox: Mailbox::new(move || system::wake(hub)),
            client,
        })
    }

    /// A proxy posting to this loop.
    pub(crate) fn proxy(&self) -> Proxy<T> {
        self.mailbox.proxy()
    }

    /// Runs until the handler has it exit.
    pub(crate) fn run(self, handler: &mut impl LoopHandler<T>) -> Result<(), SystemError> {
        let client = &*self.client;
        handler.resumed(client.lent());
        let timer = Timer::new();
        let mut turn = || self.take_turn(handler);
        client.turns.during(&mut turn, || {
            while !client.exiting.get() {
                client.turns.take();
                client.run_drag_out();
                if client.exiting.get() {
                    break;
                }
                if !client.has_work() {
                    timer.sleep_until(client.deadline.get());
                }
                system::dispatch_waiting(client.hub);
            }
        });
        Ok(())
    }

    /// Hands on what was posted and what happened, has the windows that want
    /// it drawn, and asks when to go on.
    fn take_turn(&self, handler: &mut impl LoopHandler<T>) {
        let client = &*self.client;
        client.is_waking.set(false);
        while let Some(posted) = self.mailbox.take() {
            match posted {
                Posted::Access(window, request) => {
                    handler.access_requested(client.lent(), window, request);
                }
                Posted::Proxy(posted) => handler.posted(client.lent(), posted),
            }
        }
        // Read anew each time: a handler that opens a window adds to them.
        loop {
            let next = client.events.borrow_mut().pop_front();
            let Some((window, event)) = next else {
                break;
            };
            client.tell(handler, window, &event);
        }
        for window in client.take_redraws() {
            client.tell(handler, window, &WindowEvent::RedrawRequested);
        }
        client
            .surfaces
            .borrow_mut()
            .retain(|window| window.strong_count() > 0);
        client
            .popups
            .borrow_mut()
            .retain(|popup| popup.strong_count() > 0);
        if !client.exiting.get() {
            client.deadline.set(handler.about_to_wait(client.lent()));
        }
    }
}

// ========================================================================
// Client Implementations
// ========================================================================

impl Client {
    /// The loop of this thread, while there is one.
    pub(super) fn of_thread() -> Option<Rc<Self>> {
        CLIENT.with_borrow(LocalWeak::upgrade)
    }

    /// The window with `handle`.
    pub(super) fn surface(&self, handle: Handle) -> Option<Arc<Surface>> {
        let surfaces = self.surfaces.borrow();
        let mut open = surfaces.iter().filter_map(Weak::upgrade);
        open.find(|surface| surface.handle == handle)
    }

    /// The popups open over `owner`.
    pub(super) fn popups_of(&self, owner: Handle) -> Vec<Arc<PopupSurface>> {
        let popups = self.popups.borrow();
        let open = popups.iter().filter_map(Weak::upgrade);
        open.filter(|popup| popup.owner == owner).collect()
    }

    /// The popup with `handle`.
    pub(super) fn popup(&self, handle: Handle) -> Option<Arc<PopupSurface>> {
        let popups = self.popups.borrow();
        let mut open = popups.iter().filter_map(Weak::upgrade);
        open.find(|popup| popup.handle == handle)
    }

    /// Adds `event`, which happened to `window`.
    pub(super) fn add(&self, window: Handle, event: WindowEvent) {
        self.events.borrow_mut().push_back((window.name(), event));
        self.wake();
    }

    /// Has a turn be taken soon, also while a loop of the system's runs.
    pub(super) fn wake(&self) {
        if !self.is_waking.replace(true) {
            system::wake(self.hub);
        }
    }

    /// Takes a turn from inside a loop of the system's own, and has that
    /// loop come back when there is more to do.
    pub(super) fn turn_inside(&self) {
        if !self.turns.take() || self.exiting.get() {
            return;
        }
        // By the timer in any case: that loop would take a message again and
        // again before the user's next move of the mouse.
        let now = self.has_work().then(Instant::now);
        system::wake_at(self.hub, now.or(self.deadline.get()));
    }

    /// Whether there is something to hand on without waiting.
    fn has_work(&self) -> bool {
        let is_waiting = |surface: Arc<Surface>| surface.status().redraw;
        !self.events.borrow().is_empty()
            || self
                .surfaces
                .borrow()
                .iter()
                .filter_map(Weak::upgrade)
                .any(is_waiting)
    }

    /// The loop as a handler is lent it.
    fn lent(&self) -> backend::ActiveLoop<'_> {
        backend::ActiveLoop::Windows(ActiveLoop(self))
    }

    /// Tells `handler` that `event` happened to `window`.
    fn tell<T>(&self, handler: &mut impl LoopHandler<T>, window: WindowId, event: &WindowEvent) {
        let raw = backend::RawEvent::Own(RawEvent(event));
        handler.window_event(self.lent(), window, event, raw);
    }

    /// The windows to draw now, whose requests this answers.
    fn take_redraws(&self) -> Vec<WindowId> {
        self.surfaces
            .borrow()
            .iter()
            .filter_map(Weak::upgrade)
            .filter(|surface| std::mem::take(&mut surface.status().redraw))
            .map(|surface| surface.handle.name())
            .collect()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        system::close(self.hub);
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
        let parent = attributes.parent.and_then(|parent| {
            let surfaces = self.0.surfaces.borrow();
            let mut open = surfaces.iter().filter_map(Weak::upgrade);
            open.find(|surface| surface.handle.name() == parent.window)
        });
        let surface = Arc::new(Surface::open(attributes, parent.as_deref())?);
        self.0.surfaces.borrow_mut().push(Arc::downgrade(&surface));
        surface.settle(attributes);
        Ok(Window(surface))
    }

    /// Has the press held on `window` drag `data` to other apps, with
    /// `label` beside the pointer.
    pub(crate) fn drag_out(
        self,
        window: &Window,
        data: &DragData,
        label: &DragLabel,
    ) -> Option<DragIcon> {
        self.0.drag_out(&window.0, data, label)
    }

    /// Opens a popup with `attributes` over `parent`, whose input comes as
    /// the parent's.
    pub(crate) fn open_popup(
        self,
        parent: &Window,
        attributes: &PopupAttributes,
    ) -> Result<PopupWindow, SystemError> {
        let popup = Arc::new(PopupSurface::open(&parent.0, attributes)?);
        self.0.popups.borrow_mut().push(Arc::downgrade(&popup));
        Ok(PopupWindow(popup))
    }

    /// Moves and sizes `popup` as `attributes` over `parent` now say.
    pub(crate) fn move_popup(
        self,
        popup: &PopupWindow,
        parent: &Window,
        attributes: &PopupAttributes,
    ) {
        popup.0.move_to(&parent.0, attributes);
    }

    /// The connection to the window system.
    pub(crate) fn display(self) -> DisplayHandle {
        DisplayHandle
    }

    /// Has the loop end after this call.
    pub(crate) fn exit(self) {
        self.0.exiting.set(true);
    }

    /// The displays there are now.
    pub(crate) fn monitors(self) -> Vec<Monitor> {
        system::monitors()
    }
}

impl Debug for ActiveLoop<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("ActiveLoop").finish_non_exhaustive()
    }
}

// ========================================================================
// DisplayHandle Implementations
// ========================================================================

impl HasDisplayHandle for DisplayHandle {
    fn display_handle(&self) -> Result<raw_window_handle::DisplayHandle<'_>, HandleError> {
        Ok(raw_window_handle::DisplayHandle::windows())
    }
}
