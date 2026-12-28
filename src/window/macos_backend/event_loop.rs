//! The event loop. AppKit runs its own and calls misty's classes, which add
//! what happened to a queue; a turn hands the queue on each time that loop
//! is about to sleep, also while the user resizes a window or a menu is
//! open.

use std::any::Any;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::VecDeque;
use std::fmt::{self, Debug, Formatter};
use std::panic::{self, AssertUnwindSafe};
use std::rc::{Rc, Weak as LocalWeak};
use std::sync::{Arc, Weak};
use std::time::Instant;

use objc2::MainThreadMarker;
use objc2::rc::{Retained, autoreleasepool};
use objc2_app_kit::{NSApplication, NSEvent};
use raw_window_handle::{HandleError, HasDisplayHandle};

use super::super::mailbox::{Mailbox, Posted};
use super::super::turns::Turns;
use super::super::{
    BarMenu, DragData, DragLabel, LoopHandler, Modifiers, Monitor, PopupAttributes, SystemError,
    WindowAttributes, WindowEvent, WindowId, backend,
};
use super::app::{self, Alarm, AppDelegate, KeyWatch, Observer};
use super::drag_icon::IconSurface;
use super::menu::MenuKeeper;
use super::popup::PopupSurface;
use super::window::{Handle, Surface};
use super::{DragIcon, PopupWindow, Proxy, RawEvent, Window, desktop, keyboard};

// ========================================================================
// Data Structures
// ========================================================================

/// An event loop, not yet running, whose proxies post `T`.
pub(crate) struct EventLoop<T: 'static> {
    client: Rc<Client>,
    mailbox: Mailbox<T>,
    mtm: MainThreadMarker,
}

/// The running event loop, lent to its handler for one call.
#[derive(Clone, Copy)]
pub(crate) struct ActiveLoop<'a>(&'a Client);

/// macOS has one display server, and no handle for it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DisplayHandle;

/// What the loop shares with misty's AppKit classes. No cell stays borrowed
/// over a call into AppKit, which may call one of them.
pub(super) struct Client {
    alarm: Alarm,
    /// The items chosen from the menu bar and not handed on yet.
    chosen: RefCell<VecDeque<usize>>,
    /// When the handler is to be called next, if nothing happens before.
    deadline: Cell<Option<Instant>>,
    /// The label of the drag out of a window, while there is one.
    pub(super) drag_label: RefCell<Option<Arc<IconSurface>>>,
    /// What happened and was not handed on yet.
    events: RefCell<VecDeque<(WindowId, WindowEvent)>>,
    /// Whether the handler asked for the loop to end.
    exiting: Cell<bool>,
    /// Whether the user's session ends, and the handler was not told yet.
    is_session_ending: Cell<bool>,
    /// Whether the app has launched, before which no window can be opened.
    is_started: Cell<bool>,
    /// Hears of the menu bar, once menus were given for it.
    menus: OnceCell<Retained<MenuKeeper>>,
    /// The modifiers held, as the windows were told.
    pub(super) modifiers: Cell<Modifiers>,
    /// The popups opened, some of which may be gone.
    popups: RefCell<Vec<Weak<PopupSurface>>>,
    /// The windows opened, some of which may be gone.
    surfaces: RefCell<Vec<Weak<Surface>>>,
    turns: Turns,
}

thread_local! {
    /// The loop of this thread, where misty's classes find it.
    static CLIENT: RefCell<LocalWeak<Client>> = RefCell::default();
}

// ========================================================================
// EventLoop Implementations
// ========================================================================

impl<T: 'static> EventLoop<T> {
    /// An event loop; one for the life of the program, made on its main
    /// thread.
    pub(crate) fn new() -> Result<Self, SystemError> {
        let mtm = MainThreadMarker::new()
            .ok_or("macOS has windows on the main thread only: run the app from `main`")?;
        let alarm = Alarm::new().ok_or("the main run loop takes no timer")?;
        let client = Rc::new(Client {
            alarm,
            chosen: RefCell::default(),
            deadline: Cell::default(),
            drag_label: RefCell::default(),
            events: RefCell::default(),
            exiting: Cell::default(),
            is_session_ending: Cell::default(),
            is_started: Cell::default(),
            menus: OnceCell::new(),
            modifiers: Cell::default(),
            popups: RefCell::default(),
            surfaces: RefCell::default(),
            turns: Turns::default(),
        });
        CLIENT.set(Rc::downgrade(&client));
        Ok(Self {
            client,
            mailbox: Mailbox::new(app::wake),
            mtm,
        })
    }

    /// A proxy posting to this loop.
    pub(crate) fn proxy(&self) -> Proxy<T> {
        self.mailbox.proxy()
    }

    /// Runs until the handler has it exit.
    pub(crate) fn run(self, handler: &mut impl LoopHandler<T>) -> Result<(), SystemError> {
        let client = &*self.client;
        let app = NSApplication::sharedApplication(self.mtm);
        let _delegate = AppDelegate::install(&app);
        let _observer = Observer::new().ok_or("the main run loop takes no observer")?;
        let _key_watch = KeyWatch::new();
        let mut is_resumed = false;
        let mut panic: Option<Box<dyn Any + Send>> = None;
        let mut turn = || {
            // A panic is not to go through AppKit's code, so it waits until
            // that has returned.
            let taken = panic::catch_unwind(AssertUnwindSafe(|| {
                if !std::mem::replace(&mut is_resumed, true) {
                    handler.resumed(client.lent());
                }
                self.take_turn(handler);
            }));
            if let Err(payload) = taken {
                panic = Some(payload);
                client.exiting.set(true);
            }
        };
        client.turns.during(&mut turn, || app.run());
        match panic {
            Some(payload) => panic::resume_unwind(payload),
            None => Ok(()),
        }
    }

    /// Hands on what was posted and what happened, has the windows that want
    /// it drawn, and asks when to go on.
    fn take_turn(&self, handler: &mut impl LoopHandler<T>) {
        let client = &*self.client;
        while let Some(posted) = self.mailbox.take() {
            match posted {
                Posted::Access(window, request) => {
                    handler.access_requested(client.lent(), window, request);
                }
                Posted::Proxy(posted) => handler.posted(client.lent(), posted),
            }
        }
        if client.is_session_ending.take() {
            handler.session_ending(client.lent());
        }
        // Read anew each time: a handler that opens a window adds to them.
        loop {
            let next = client.events.borrow_mut().pop_front();
            let Some((window, event)) = next else {
                break;
            };
            client.tell(handler, window, &event);
        }
        loop {
            let next = client.chosen.borrow_mut().pop_front();
            let Some(index) = next else {
                break;
            };
            handler.menu_chosen(client.lent(), index);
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

    /// Whether a popup is open over `owner`.
    pub(super) fn has_popups(&self, owner: Handle) -> bool {
        let popups = self.popups.borrow();
        let mut open = popups.iter().filter_map(Weak::upgrade);
        open.any(|popup| popup.owner == owner)
    }

    /// Adds `event`, which happened to `window`.
    pub(super) fn add(&self, window: Handle, event: WindowEvent) {
        self.events.borrow_mut().push_back((window.name(), event));
        app::wake();
    }

    /// Whether the menu bar shows the key pressed in `event`.
    pub(super) fn is_menu_key(&self, event: &NSEvent) -> bool {
        let menus = self.menus.get();
        menus.is_some_and(|menus| keyboard::shown_key(event).is_some_and(|key| menus.shows(key)))
    }

    /// Adds that the user chose the item at `index` from the menu bar.
    pub(super) fn choose(&self, index: usize) {
        self.chosen.borrow_mut().push_back(index);
        app::wake();
    }

    /// Has turns be taken from here on.
    pub(super) fn start(&self) {
        self.is_started.set(true);
        app::wake();
    }

    /// Asks every window to close, as its own button would, and says whether
    /// there was any.
    pub(super) fn ask_all_to_close(&self) -> bool {
        let open: Vec<Arc<Surface>> = {
            let surfaces = self.surfaces.borrow();
            surfaces.iter().filter_map(Weak::upgrade).collect()
        };
        for surface in &open {
            self.add(surface.handle, WindowEvent::CloseRequested);
        }
        !open.is_empty()
    }

    /// Tells the handler that the user's session ends, before returning.
    pub(super) fn end_session(&self) {
        self.is_session_ending.set(true);
        self.turn_inside();
    }

    /// Takes a turn from inside AppKit's loop, and has that loop come back
    /// when there is more to do.
    pub(super) fn turn_inside(&self) {
        if !self.is_started.get() || self.exiting.get() {
            return;
        }
        // That loop may go on for long without freeing what a frame leaves.
        if !autoreleasepool(|_| self.turns.take()) {
            return;
        }
        if self.exiting.get() {
            app::stop(&NSApplication::sharedApplication(app::main_thread()));
        } else if self.has_work() {
            app::wake();
        } else {
            self.alarm.set(self.deadline.get());
        }
    }

    /// Whether there is something to hand on without waiting.
    fn has_work(&self) -> bool {
        let is_waiting = |surface: Arc<Surface>| surface.status().redraw;
        !self.events.borrow().is_empty()
            || !self.chosen.borrow().is_empty()
            || self
                .surfaces
                .borrow()
                .iter()
                .filter_map(Weak::upgrade)
                .any(is_waiting)
    }

    /// The loop as a handler is lent it.
    fn lent(&self) -> backend::ActiveLoop<'_> {
        backend::ActiveLoop::MacOs(ActiveLoop(self))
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
            let found = open.find(|surface| surface.handle.name() == parent.window)?;
            Some(found.handle)
        });
        let surface = Arc::new(Surface::open(attributes, parent));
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
    pub(crate) fn open_popup(self, parent: &Window, attributes: &PopupAttributes) -> PopupWindow {
        let popup = Arc::new(PopupSurface::open(&parent.0, attributes));
        self.0.popups.borrow_mut().push(Arc::downgrade(&popup));
        PopupWindow(popup)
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

    /// Shows `menus` in the menu bar, after the app's own.
    pub(crate) fn set_menu_bar(self, menus: &[BarMenu]) {
        let new_keeper = || MenuKeeper::new(app::main_thread());
        self.0.menus.get_or_init(new_keeper).show(menus);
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
        desktop::monitors()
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
        Ok(raw_window_handle::DisplayHandle::appkit())
    }
}
