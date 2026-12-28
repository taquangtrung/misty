//! A window on the X server, which a window manager frames and places.

use std::env;
use std::num::NonZeroU32;
use std::path::Path;
use std::process;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle, WindowHandle,
    XcbWindowHandle,
};
use rustix::system::uname;
use x11rb::connection::Connection;
use x11rb::errors::ConnectionError;
use x11rb::properties::{WmHints, WmSizeHints, WmSizeHintsSpecification};
use x11rb::protocol::screensaver::ConnectionExt as _;
use x11rb::protocol::sync::{ConnectionExt as _, Counter, Int64};
use x11rb::protocol::xinput::{
    ConnectionExt as _, Device, EventMask as InputEvents, GESTURE_PINCH_BEGIN_EVENT,
    GESTURE_PINCH_END_EVENT, GESTURE_PINCH_UPDATE_EVENT, XIEventMask,
};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ChangeWindowAttributesAux, ConfigureWindowAux, ConnectionExt as _,
    CreateWindowAux, EventMask, Gravity, KeyButMask, PropMode, StackMode, UnmapNotifyEvent,
    WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use super::super::{
    ColorScheme, CursorIcon, IconPixels, LogicalPosition, LogicalSize, OptionAsAlt,
    PhysicalPosition, PhysicalSize, ResizeDirection, SizeLimits, SystemError, WindowAttributes,
    WindowId,
};
use super::server::Server;
use super::text_input::TextWish;

// ========================================================================
// Constants
// ========================================================================

/// The version of the drag and drop protocol spoken.
pub(super) const DRAG_VERSION: u32 = 5;

/// What a window manager is told: to take a state away or give it, and that
/// it is an app that asks, not a pager.
const REMOVE_STATE: u32 = 0;
const ADD_STATE: u32 = 1;
const FROM_APP: u32 = 1;

/// How a window manager is asked to minimize a window.
const MINIMIZED: u32 = 3;

/// How a window manager is asked to move a window with the pointer rather
/// than resize it.
const MOVE: u32 = 8;

/// The hints for a window without a frame: that the third number counts,
/// which is no decorations.
const NO_DECORATIONS: [u32; 5] = [2, 0, 0, 0, 0];

/// The bits of a color in the 32 a window's icon has for each pixel.
const ALPHA_SHIFT: u32 = 24;
const RED_SHIFT: u32 = 16;
const GREEN_SHIFT: u32 = 8;

/// The steps of a touchpad's pinch, which the server sends all or none of.
const PINCH_EVENTS: [u16; 3] = [
    GESTURE_PINCH_BEGIN_EVENT,
    GESTURE_PINCH_UPDATE_EVENT,
    GESTURE_PINCH_END_EVENT,
];

// ========================================================================
// Data Structures
// ========================================================================

/// An open window, closed when dropped.
#[derive(Debug)]
pub(crate) struct Window(pub(super) Arc<Surface>);

/// What a window shares with the event loop.
#[derive(Debug)]
pub(super) struct Surface {
    /// Counts the sizes the window has drawn itself at, where it can.
    counter: Option<Counter>,
    /// The window's number on the server.
    pub(super) id: u32,
    /// Whether it is to be answered before the window it belongs to.
    is_modal: bool,
    pub(super) server: Arc<Server>,
    /// What changes while the window is open.
    status: Mutex<Status>,
    /// Whether the task bar lists it.
    taskbar: bool,
}

/// What changes while a window is open.
#[derive(Clone, Copy, Debug)]
pub(super) struct Status {
    /// Whether it stays above other windows.
    above: bool,
    /// Whether it keeps the screen awake.
    awake: bool,
    /// The shape the pointer has over the window.
    pub(super) cursor: CursorIcon,
    /// Whether it has the keyboard.
    pub(super) focused: bool,
    /// How wide the frame around it is.
    pub(super) frame: FrameWidths,
    /// Whether it fills the screen.
    pub(super) fullscreen: bool,
    /// The sizes the user may give it.
    limits: SizeLimits,
    /// Whether the window manager has put it on the screen.
    pub(super) mapped: bool,
    /// Whether it fills the desktop.
    pub(super) maximized: bool,
    /// Where its content is on the desktop.
    pub(super) position: PhysicalPosition<i32>,
    /// Whether a redraw was asked for and not yet told.
    pub(super) redraw: bool,
    /// How far the window manager's wait for the window to draw itself at a
    /// new size has come.
    pub(super) resize: ResizeWait,
    /// Its physical pixels per logical pixel.
    pub(super) scale_factor: f64,
    /// Whether it was asked to show.
    shown: bool,
    /// Its size.
    pub(super) size: PhysicalSize<u32>,
    /// Whether and where text is composed in it.
    pub(super) text: TextWish,
    /// Whether the user is pointed to it, until it has the keyboard.
    urgent: bool,
}

/// How wide the frame a window manager put around a window is on each side.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct FrameWidths {
    pub(super) bottom: u32,
    pub(super) left: u32,
    pub(super) right: u32,
    pub(super) top: u32,
}

/// A window manager's wait for a window to draw itself at a new size, so
/// that its frame and its content change together.
#[derive(Clone, Copy, Debug, Default)]
pub(super) enum ResizeWait {
    /// It waits for none.
    #[default]
    None,
    /// It said a new size comes, to be answered with this number.
    Announced(Int64),
    /// The size came; the next frame has it.
    Sized(Int64),
}

// ========================================================================
// Window Implementations
// ========================================================================

impl Window {
    // --------------------------------------------------------------------
    // What it is
    // --------------------------------------------------------------------

    /// X11 does not say here; the desktop's settings do.
    pub(crate) fn color_scheme(&self) -> Option<ColorScheme> {
        None
    }

    /// Whether it has the keyboard.
    pub(crate) fn has_focus(&self) -> bool {
        self.0.status().focused
    }

    /// Its name.
    pub(crate) fn id(&self) -> WindowId {
        self.0.name()
    }

    /// Its size without the frame.
    pub(crate) fn inner_size(&self) -> PhysicalSize<u32> {
        self.0.status().size
    }

    /// Whether it fills the screen, covering the task bar.
    pub(crate) fn is_fullscreen(&self) -> bool {
        self.0.status().fullscreen
    }

    /// Whether it fills the desktop.
    pub(crate) fn is_maximized(&self) -> bool {
        self.0.status().maximized
    }

    /// Where its outer top left corner is.
    pub(crate) fn outer_position(&self) -> Option<PhysicalPosition<i32>> {
        Some(self.0.status().outer_position())
    }

    /// Whether the window manager has put it on the screen. A popup opened
    /// before would be under it, beside where it was then.
    pub(crate) fn is_on_screen(&self) -> bool {
        self.0.status().mapped
    }

    /// Its physical pixels per logical pixel.
    pub(crate) fn scale_factor(&self) -> f64 {
        self.0.status().scale_factor
    }

    /// Its id on the X server.
    pub(crate) fn x11_id(&self) -> Option<u32> {
        Some(self.0.id)
    }

    /// Its corners on the desktop, left, top, right, and bottom: with the
    /// frame, then without.
    pub(crate) fn bounds(&self) -> ([f64; 4], [f64; 4]) {
        let Status {
            frame,
            position,
            size,
            ..
        } = *self.0.status();
        let (left, top) = (f64::from(position.x), f64::from(position.y));
        let (right, bottom) = (left + f64::from(size.width), top + f64::from(size.height));
        let outer = [
            left - f64::from(frame.left),
            top - f64::from(frame.top),
            right + f64::from(frame.right),
            bottom + f64::from(frame.bottom),
        ];
        (outer, [left, top, right, bottom])
    }

    // --------------------------------------------------------------------
    // Drawing
    // --------------------------------------------------------------------

    /// X11 has no word on when to draw next: presenting waits instead.
    pub(crate) fn pre_present_notify(&self) {}

    /// Asks for an event to draw it.
    pub(crate) fn request_redraw(&self) {
        self.0.status().redraw = true;
    }

    // --------------------------------------------------------------------
    // What is asked of it
    // --------------------------------------------------------------------

    /// Lets the user move it with the pointer, whose button is down. Does
    /// nothing when none is.
    pub(crate) fn drag(&self) {
        self.0.move_or_resize(MOVE);
    }

    /// Lets the user resize it from `edge`, as [`Window::drag`] moves it.
    pub(crate) fn drag_resize(&self, edge: ResizeDirection) {
        self.0.move_or_resize(match edge {
            ResizeDirection::NorthWest => 0,
            ResizeDirection::North => 1,
            ResizeDirection::NorthEast => 2,
            ResizeDirection::East => 3,
            ResizeDirection::SouthEast => 4,
            ResizeDirection::South => 5,
            ResizeDirection::SouthWest => 6,
            ResizeDirection::West => 7,
        });
    }

    /// Raises it and gives it the keyboard.
    pub(crate) fn focus(&self) {
        let server = &self.0.server;
        server.ask(|_| {
            let data = [FROM_APP, x11rb::CURRENT_TIME, x11rb::NONE, 0, 0];
            server.tell_manager(self.0.id, server.atoms._NET_ACTIVE_WINDOW, data)
        });
    }

    /// Keeps the server's own screen saver off, or no longer.
    pub(crate) fn keep_awake(&self, awake: bool) {
        self.0.keep_awake(awake);
    }

    /// Minimizes it.
    pub(crate) fn minimize(&self) {
        let server = &self.0.server;
        server.ask(|_| {
            let data = [MINIMIZED, 0, 0, 0, 0];
            server.tell_manager(self.0.id, server.atoms.WM_CHANGE_STATE, data)
        });
    }

    /// Marks it as wanting the user, until it has the keyboard.
    pub(crate) fn request_attention(&self) {
        self.0.set_urgent(true);
    }

    /// Gives it `size` without the frame.
    pub(crate) fn resize(&self, size: LogicalSize<u32>) {
        let size: PhysicalSize<u32> = size.to_physical(self.scale_factor());
        self.0.server.ask(|connection| {
            // The hints first: a window manager holds the new size to them.
            self.0.write_size_hints(None, size)?;
            self.0.write_size(connection, size)
        });
    }

    /// Whether it stays above other windows.
    pub(crate) fn set_always_on_top(&self, on_top: bool) {
        // Kept for when it shows again as well: the manager forgets it.
        self.0.status().above = on_top;
        let above = self.0.server.atoms._NET_WM_STATE_ABOVE;
        self.0.set_state(on_top, [above, x11rb::NONE], |_| {});
    }

    /// Shows the pointer over it as `cursor`.
    pub(crate) fn set_cursor(&self, cursor: CursorIcon) {
        let before = {
            let mut status = self.0.status();
            std::mem::replace(&mut status.cursor, cursor)
        };
        if before != cursor
            && let Some(cursor) = self.0.server.cursor(cursor)
        {
            let shown = ChangeWindowAttributesAux::new().cursor(cursor);
            self.0.server.ask(|connection| {
                connection.change_window_attributes(self.0.id, &shown)?;
                Ok(())
            });
        }
    }

    /// Fills the screen with it, or puts it back.
    pub(crate) fn set_fullscreen(&self, fullscreen: bool) {
        let state = self.0.server.atoms._NET_WM_STATE_FULLSCREEN;
        self.0
            .set_state(fullscreen, [state, x11rb::NONE], |status| {
                status.fullscreen = fullscreen;
            });
    }

    /// Shows `icon` for it, or the system's default.
    pub(crate) fn set_icon(&self, icon: Option<&IconPixels>) {
        let server = &self.0.server;
        server.ask(|connection| {
            match icon {
                Some(icon) => {
                    connection.change_property32(
                        PropMode::REPLACE,
                        self.0.id,
                        server.atoms._NET_WM_ICON,
                        AtomEnum::CARDINAL,
                        &icon_numbers(icon),
                    )?;
                }
                None => {
                    connection.delete_property(self.0.id, server.atoms._NET_WM_ICON)?;
                }
            }
            Ok(())
        });
    }

    /// Lets an input method compose in it, told by the event loop.
    pub(crate) fn set_ime_allowed(&self, allowed: bool) {
        self.0.status().text.allowed = allowed;
    }

    /// Has an input method keep its candidates beside the area of `size` at
    /// `position`, told by the event loop.
    pub(crate) fn set_ime_area(&self, position: PhysicalPosition<f32>, size: PhysicalSize<f32>) {
        let spot = PhysicalPosition::new(position.x, position.y + size.height);
        self.0.status().text.spot = spot.cast();
    }

    /// Fills the desktop with it, or puts it back.
    pub(crate) fn set_maximized(&self, maximized: bool) {
        let atoms = &self.0.server.atoms;
        let states = [
            atoms._NET_WM_STATE_MAXIMIZED_HORZ,
            atoms._NET_WM_STATE_MAXIMIZED_VERT,
        ];
        self.0
            .set_state(maximized, states, |status| status.maximized = maximized);
    }

    /// Has the user resize it within `limits` only.
    pub(crate) fn set_limits(&self, limits: SizeLimits) {
        let size = {
            let mut status = self.0.status();
            status.limits = limits;
            status.size
        };
        self.0.server.ask(|_| self.0.write_size_hints(None, size));
    }

    /// Only macOS has Option keys.
    pub(crate) fn set_option_as_alt(&self, _keys: OptionAsAlt) {}

    /// Moves its outer top left corner to `position` on the desktop.
    pub(crate) fn set_position(&self, position: LogicalPosition<i32>) {
        let position: PhysicalPosition<i32> = position.to_physical(self.scale_factor());
        let moved = ConfigureWindowAux::new().x(position.x).y(position.y);
        self.0.server.ask(|connection| {
            connection.configure_window(self.0.id, &moved)?;
            Ok(())
        });
    }

    /// The window manager draws its title bar, in colors of its own.
    pub(crate) fn set_scheme(&self, _scheme: ColorScheme) {}

    /// Names it `title`.
    pub(crate) fn set_title(&self, title: &str) {
        self.0.server.ask(|_| self.0.write_title(title));
    }

    /// Whether what is left transparent shows the desktop is settled as an
    /// X11 window opens.
    pub(crate) fn set_transparent(&self, _transparent: bool) {}

    /// Shows it or hides it.
    pub(crate) fn set_visible(&self, visible: bool) {
        {
            let mut status = self.0.status();
            if status.shown == visible {
                return;
            }
            status.shown = visible;
        }
        self.0.server.ask(|connection| match visible {
            true => self.0.show(connection),
            false => self.0.hide(connection),
        });
        // What asks the window manager over another connection, to put the
        // window behind another say, comes after this.
        if let Err(error) = self.0.server.settle() {
            log::warn!("the window may show late: {error}");
        }
    }
}

impl HasDisplayHandle for Window {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        self.0.server.display_handle()
    }
}

impl HasWindowHandle for Window {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        handle_of(&self.0.id)
    }
}

// ========================================================================
// Surface Implementations
// ========================================================================

impl Surface {
    /// Opens a window on `server` with `attributes`, hidden, for a display
    /// at `scale_factor`.
    pub(super) fn open(
        server: &Arc<Server>,
        attributes: &WindowAttributes,
        scale_factor: f64,
    ) -> Result<Self, SystemError> {
        let connection = &server.connection;
        let id = connection.generate_id()?;
        let position: PhysicalPosition<i32> = attributes
            .position
            .unwrap_or(LogicalPosition::new(0, 0))
            .to_physical(scale_factor);
        let size: PhysicalSize<u32> = attributes.size.to_physical(scale_factor);
        let size = PhysicalSize::new(size.width.max(1), size.height.max(1));
        let visual = server.visual(attributes.transparent);
        let events = EventMask::EXPOSURE
            | EventMask::FOCUS_CHANGE
            | EventMask::KEY_PRESS
            | EventMask::KEY_RELEASE
            | EventMask::PROPERTY_CHANGE
            | EventMask::STRUCTURE_NOTIFY;
        // Left without a background, and with what is drawn kept in its
        // corner, so that nothing flashes while it is resized.
        let shown = CreateWindowAux::new()
            .bit_gravity(Gravity::NORTH_WEST)
            .border_pixel(0)
            .colormap(visual.colormap)
            .event_mask(events);
        connection
            .create_window(
                visual.depth,
                id,
                server.root,
                i16::try_from(position.x).unwrap_or(0),
                i16::try_from(position.y).unwrap_or(0),
                shortened(size.width),
                shortened(size.height),
                0,
                WindowClass::INPUT_OUTPUT,
                visual.id,
                &shown,
            )?
            .check()?;
        select_pointer(server, id)?;
        let counter = match server.syncs {
            true => {
                let counter = connection.generate_id()?;
                connection.sync_create_counter(counter, Int64 { hi: 0, lo: 0 })?;
                Some(counter)
            }
            false => None,
        };
        let surface = Self {
            counter,
            id,
            is_modal: attributes.parent.is_some_and(|parent| parent.is_blocked),
            server: Arc::clone(server),
            status: Mutex::new(Status {
                above: attributes.always_on_top,
                awake: false,
                cursor: CursorIcon::Default,
                focused: false,
                frame: FrameWidths::default(),
                fullscreen: false,
                limits: attributes.limits,
                mapped: false,
                maximized: attributes.maximized,
                position,
                redraw: false,
                resize: ResizeWait::None,
                scale_factor,
                shown: false,
                size,
                text: TextWish::default(),
                urgent: false,
            }),
            taskbar: attributes.taskbar,
        };
        surface.describe(attributes)?;
        surface.write_size_hints(attributes.position.map(|_| position), size)?;
        server.settle()?;
        Ok(surface)
    }

    /// The window's name to the rest of misty.
    pub(super) fn name(&self) -> WindowId {
        WindowId::from(u64::from(self.id))
    }

    /// What changes while the window is open, for one use; a panic while it
    /// was held left it usable.
    pub(super) fn status(&self) -> MutexGuard<'_, Status> {
        self.status.lock().unwrap_or_else(PoisonError::into_inner)
    }

    // --------------------------------------------------------------------
    // What the window manager is told
    // --------------------------------------------------------------------

    /// Tells the window manager what the window is, from `attributes`.
    fn describe(&self, attributes: &WindowAttributes) -> Result<(), SystemError> {
        let Server {
            atoms, connection, ..
        } = &*self.server;
        let id = self.id;
        let write = |name: Atom, kind: AtomEnum, values: &[u32]| {
            connection
                .change_property32(PropMode::REPLACE, id, name, kind, values)
                .map(|_| ())
        };
        self.write_title(&attributes.title)?;
        let class = attributes.app_id.clone().unwrap_or_else(program_name);
        connection.change_property8(
            PropMode::REPLACE,
            id,
            AtomEnum::WM_CLASS,
            AtomEnum::STRING,
            format!("{class}\0{class}\0").as_bytes(),
        )?;
        let answers = [
            atoms.WM_DELETE_WINDOW,
            atoms._NET_WM_PING,
            atoms._NET_WM_SYNC_REQUEST,
        ];
        let answered = match self.counter {
            Some(counter) => {
                write(
                    atoms._NET_WM_SYNC_REQUEST_COUNTER,
                    AtomEnum::CARDINAL,
                    &[counter],
                )?;
                &answers[..]
            }
            None => &answers[..2],
        };
        write(atoms.WM_PROTOCOLS, AtomEnum::ATOM, answered)?;
        // A process is known by its number and its machine.
        write(atoms._NET_WM_PID, AtomEnum::CARDINAL, &[process::id()])?;
        connection.change_property8(
            PropMode::REPLACE,
            id,
            AtomEnum::WM_CLIENT_MACHINE,
            AtomEnum::STRING,
            uname().nodename().to_bytes(),
        )?;
        // Window managers keep utility windows off the task bar.
        let kind = match (self.is_modal, attributes.taskbar) {
            (true, _) => atoms._NET_WM_WINDOW_TYPE_DIALOG,
            (false, true) => atoms._NET_WM_WINDOW_TYPE_NORMAL,
            (false, false) => atoms._NET_WM_WINDOW_TYPE_UTILITY,
        };
        if let Some(parent) = &attributes.parent {
            // Every window of the app is one of this server's.
            let parent = u64::from(parent.window) as u32;
            let kind = AtomEnum::WINDOW;
            write(AtomEnum::WM_TRANSIENT_FOR.into(), kind, &[parent])?;
        }
        write(atoms._NET_WM_WINDOW_TYPE, AtomEnum::ATOM, &[kind])?;
        write(atoms.XdndAware, AtomEnum::ATOM, &[DRAG_VERSION])?;
        if !attributes.decorations {
            let kind = atoms._MOTIF_WM_HINTS;
            connection.change_property32(PropMode::REPLACE, id, kind, kind, &NO_DECORATIONS)?;
        }
        if let Some(icon) = &attributes.icon {
            write(atoms._NET_WM_ICON, AtomEnum::CARDINAL, &icon_numbers(icon))?;
        }
        let mut hints = WmHints::new();
        hints.input = Some(true);
        hints.set(connection, id)?;
        Ok(())
    }

    /// Names the window `title`, in both the old way and the one for text
    /// of every language.
    fn write_title(&self, title: &str) -> Result<(), ConnectionError> {
        let Server {
            atoms, connection, ..
        } = &*self.server;
        for name in [atoms._NET_WM_NAME, AtomEnum::WM_NAME.into()] {
            connection.change_property8(
                PropMode::REPLACE,
                self.id,
                name,
                atoms.UTF8_STRING,
                title.as_bytes(),
            )?;
        }
        Ok(())
    }

    /// Tells the window manager how small and large the window may be, how
    /// large it is going to be, `size`, and, when the app chose it, where it
    /// goes.
    fn write_size_hints(
        &self,
        position: Option<PhysicalPosition<i32>>,
        size: PhysicalSize<u32>,
    ) -> Result<(), ConnectionError> {
        let Status {
            limits,
            scale_factor,
            ..
        } = *self.status();
        let mut hints = WmSizeHints::new();
        let pixels = |limit: LogicalSize<u32>| {
            let limit: PhysicalSize<i32> = limit.to_physical(scale_factor);
            (limit.width, limit.height)
        };
        let whole = (size.width.cast_signed(), size.height.cast_signed());
        (hints.min_size, hints.max_size) = match limits.resizable {
            true => (limits.min.map(pixels), limits.max.map(pixels)),
            false => (Some(whole), Some(whole)),
        };
        hints.position = position.map(|at| (WmSizeHintsSpecification::UserSpecified, at.x, at.y));
        hints.size = Some((WmSizeHintsSpecification::ProgramSpecified, whole.0, whole.1));
        hints.win_gravity = Some(Gravity::NORTH_WEST);
        hints.set_normal_hints(&self.server.connection, self.id)?;
        Ok(())
    }

    /// Asks for the window to be `size` large.
    fn write_size(
        &self,
        connection: &RustConnection,
        size: PhysicalSize<u32>,
    ) -> Result<(), ConnectionError> {
        let sized = ConfigureWindowAux::new()
            .width(size.width.max(1))
            .height(size.height.max(1));
        connection.configure_window(self.id, &sized)?;
        Ok(())
    }

    /// Points the user to the window, or no longer, where that changed.
    pub(super) fn set_urgent(&self, urgent: bool) {
        if std::mem::replace(&mut self.status().urgent, urgent) == urgent {
            return;
        }
        let connection = &self.server.connection;
        let changed = || -> Result<(), SystemError> {
            // The other hints are kept: another connection wrote some.
            let hints = WmHints::get(connection, self.id)?.reply()?;
            let mut hints = hints.unwrap_or_default();
            hints.urgent = urgent;
            hints.set(connection, self.id)?;
            Ok(())
        };
        if let Err(error) = changed() {
            log::warn!("the user is not pointed to the window: {error}");
        }
    }

    /// Keeps the server's own screen saver off, or no longer. The server
    /// counts how often it was asked, so it is asked only for a change.
    fn keep_awake(&self, awake: bool) {
        if std::mem::replace(&mut self.status().awake, awake) != awake {
            self.server.ask(|connection| {
                connection.screensaver_suspend(awake.into())?;
                Ok(())
            });
        }
    }

    /// Gives the window the `states`, or takes them away: asked of the
    /// window manager while the window shows, else noted by `note` for when
    /// it does.
    fn set_state(&self, given: bool, states: [Atom; 2], note: impl FnOnce(&mut Status)) {
        {
            let mut status = self.status();
            if !status.shown {
                note(&mut status);
                return;
            }
        }
        let action = match given {
            true => ADD_STATE,
            false => REMOVE_STATE,
        };
        let [first, second] = states;
        let server = &self.server;
        server.ask(|_| {
            let data = [action, first, second, FROM_APP, 0];
            server.tell_manager(self.id, server.atoms._NET_WM_STATE, data)
        });
    }

    /// Shows the window, in the states it was given while hidden: a window
    /// manager forgets them as a window hides.
    fn show(&self, connection: &RustConnection) -> Result<(), ConnectionError> {
        let atoms = &self.server.atoms;
        let Status {
            above,
            fullscreen,
            maximized,
            ..
        } = *self.status();
        let states: Vec<Atom> = [
            (above, atoms._NET_WM_STATE_ABOVE),
            (fullscreen, atoms._NET_WM_STATE_FULLSCREEN),
            (maximized, atoms._NET_WM_STATE_MAXIMIZED_HORZ),
            (maximized, atoms._NET_WM_STATE_MAXIMIZED_VERT),
            (self.is_modal, atoms._NET_WM_STATE_MODAL),
            (!self.taskbar, atoms._NET_WM_STATE_SKIP_TASKBAR),
        ]
        .into_iter()
        .filter_map(|(given, state)| given.then_some(state))
        .collect();
        connection.change_property32(
            PropMode::REPLACE,
            self.id,
            atoms._NET_WM_STATE,
            AtomEnum::ATOM,
            &states,
        )?;
        connection.map_window(self.id)?;
        let raised = ConfigureWindowAux::new().stack_mode(StackMode::ABOVE);
        connection.configure_window(self.id, &raised)?;
        Ok(())
    }

    /// Hides the window, and tells the window manager so as ICCCM 4.1.4 has
    /// it, which finds a minimized one hidden already.
    fn hide(&self, connection: &RustConnection) -> Result<(), ConnectionError> {
        connection.unmap_window(self.id)?;
        let event = UnmapNotifyEvent {
            event: self.server.root,
            from_configure: false,
            response_type: x11rb::protocol::xproto::UNMAP_NOTIFY_EVENT,
            sequence: 0,
            window: self.id,
        };
        let to_manager = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        connection.send_event(false, self.server.root, to_manager, event)?;
        Ok(())
    }

    /// Has the window manager move the window with the pointer, or resize
    /// it, as `direction` says, until the button held is let go.
    fn move_or_resize(&self, direction: u32) {
        let server = &self.server;
        let pointer = server
            .connection
            .query_pointer(server.root)
            .map_err(SystemError::from)
            .and_then(|asked| Ok(asked.reply()?));
        let pointer = match pointer {
            Ok(pointer) => pointer,
            Err(error) => {
                log::warn!("the window stays where it is: {error}");
                return;
            }
        };
        let buttons = [
            (1, KeyButMask::BUTTON1),
            (2, KeyButMask::BUTTON2),
            (3, KeyButMask::BUTTON3),
        ];
        let held = buttons
            .into_iter()
            .find(|(_, button)| pointer.mask.contains(*button));
        let Some((button, _)) = held else {
            return;
        };
        server.ask(|connection| {
            // The press gave the pointer to the window, and the window
            // manager wants it.
            connection.ungrab_pointer(x11rb::CURRENT_TIME)?;
            let data = [
                i32::from(pointer.root_x).cast_unsigned(),
                i32::from(pointer.root_y).cast_unsigned(),
                direction,
                button,
                FROM_APP,
            ];
            server.tell_manager(self.id, server.atoms._NET_WM_MOVERESIZE, data)
        });
    }

    // --------------------------------------------------------------------
    // What the event loop does with it
    // --------------------------------------------------------------------

    /// Takes the `states` the window manager says the window is in. It
    /// takes them all away from a hidden one, which is to have them again.
    pub(super) fn follow_states(&self, states: &[Atom]) {
        let atoms = &self.server.atoms;
        let mut status = self.status();
        if status.shown {
            status.fullscreen = states.contains(&atoms._NET_WM_STATE_FULLSCREEN);
            status.maximized = states.contains(&atoms._NET_WM_STATE_MAXIMIZED_HORZ)
                && states.contains(&atoms._NET_WM_STATE_MAXIMIZED_VERT);
        }
    }

    /// Takes `scale_factor`, and asks for the size that keeps the window's
    /// content as large as it looked. Says whether that is a change.
    pub(super) fn rescale(&self, scale_factor: f64) -> bool {
        let asked = {
            let mut status = self.status();
            if status.scale_factor == scale_factor {
                return false;
            }
            let logical: LogicalSize<f64> = status.size.to_logical(status.scale_factor);
            status.scale_factor = scale_factor;
            status.redraw = true;
            let fills = status.maximized || status.fullscreen;
            (!fills).then(|| logical.to_physical::<u32>(scale_factor))
        };
        let size = asked.unwrap_or(self.status().size);
        self.server.ask(|connection| {
            self.write_size_hints(None, size)?;
            match asked {
                Some(size) => self.write_size(connection, size),
                None => Ok(()),
            }
        });
        true
    }

    /// Tells a window manager that waits for it that the window has drawn
    /// itself at its new size.
    pub(super) fn finish_resize(&self) {
        let value = {
            let mut status = self.status();
            let ResizeWait::Sized(value) = status.resize else {
                return;
            };
            status.resize = ResizeWait::None;
            value
        };
        if let Some(counter) = self.counter {
            self.server.ask(|connection| {
                connection.sync_set_counter(counter, value)?;
                Ok(())
            });
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        self.keep_awake(false);
        self.server.ask(|connection| {
            if let Some(counter) = self.counter {
                connection.sync_destroy_counter(counter)?;
            }
            connection.destroy_window(self.id)?;
            Ok(())
        });
    }
}

// ========================================================================
// Status Implementations
// ========================================================================

impl Status {
    /// Where the outer top left corner of the window is on the desktop.
    pub(super) fn outer_position(&self) -> PhysicalPosition<i32> {
        PhysicalPosition::new(
            self.position.x - self.frame.left.cast_signed(),
            self.position.y - self.frame.top.cast_signed(),
        )
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The handle of the window `id`, alive while its owner lends the number.
#[allow(unsafe_code)]
pub(super) fn handle_of(id: &u32) -> Result<WindowHandle<'_>, HandleError> {
    let id = NonZeroU32::new(*id).ok_or(HandleError::Unavailable)?;
    let handle = RawWindowHandle::Xcb(XcbWindowHandle::new(id));
    // SAFETY: the number names a window this program made, destroyed only
    // when the window or popup owning it is dropped, which the handle's
    // lifetime borrows.
    Ok(unsafe { WindowHandle::borrow_raw(handle) })
}

/// Has `server` send what the pointer and fingers do on the window `id`.
pub(super) fn select_pointer(server: &Server, id: u32) -> Result<(), ConnectionError> {
    let mut wanted = XIEventMask::BUTTON_PRESS
        | XIEventMask::BUTTON_RELEASE
        | XIEventMask::ENTER
        | XIEventMask::LEAVE
        | XIEventMask::MOTION
        | XIEventMask::TOUCH_BEGIN
        | XIEventMask::TOUCH_END
        | XIEventMask::TOUCH_UPDATE;
    // An older server refuses all of them for the ones it does not know.
    if server.pinches {
        for kind in PINCH_EVENTS {
            wanted |= XIEventMask::from(1_u32 << kind);
        }
    }
    let events = InputEvents {
        deviceid: Device::ALL_MASTER.into(),
        mask: vec![wanted],
    };
    server.connection.xinput_xi_select_events(id, &[events])?;
    Ok(())
}

/// `length` as the server takes it: the longest there is for a longer one.
pub(super) fn shortened(length: u32) -> u16 {
    u16::try_from(length).unwrap_or(u16::MAX)
}

/// The name of the program running, for a window whose app has none.
fn program_name() -> String {
    env::args_os()
        .next()
        .and_then(|path| Some(Path::new(&path).file_name()?.to_string_lossy().into_owned()))
        .unwrap_or_default()
}

/// `icon` as window managers read it: its width, its height, then each
/// pixel in one number.
fn icon_numbers(icon: &IconPixels) -> Vec<u32> {
    let (pixels, _) = icon.rgba.as_chunks::<4>();
    let pixels = pixels.iter().map(|pixel| {
        let [red, green, blue, alpha] = pixel.map(u32::from);
        alpha << ALPHA_SHIFT | red << RED_SHIFT | green << GREEN_SHIFT | blue
    });
    [icon.width, icon.height]
        .into_iter()
        .chain(pixels)
        .collect()
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_an_icon_is_told_by_its_size_and_its_colors_alpha_first() {
        let icon = IconPixels {
            height: 1,
            rgba: vec![0x11, 0x22, 0x33, 0x44, 0xff, 0, 0, 0xff],
            width: 2,
        };
        assert_eq!(icon_numbers(&icon), [2, 1, 0x4411_2233, 0xffff_0000]);
    }
}
