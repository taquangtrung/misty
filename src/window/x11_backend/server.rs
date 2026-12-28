//! The connections to the X server and what stays the same on it for the
//! life of the program.

use std::collections::HashMap;
use std::fmt::{self, Debug, Formatter};
use std::sync::{Arc, Mutex, PoisonError};

use raw_window_handle::{self as handles, HandleError, HasDisplayHandle};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::cursor;
use x11rb::errors::{ConnectionError, ReplyError};
use x11rb::protocol::randr::{self, ConnectionExt as _};
use x11rb::protocol::shape;
use x11rb::protocol::sync::{self, ConnectionExt as _};
use x11rb::protocol::xinput::ConnectionExt as _;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ClientMessageEvent, Colormap, ColormapAlloc, ConnectionExt as _, EventMask,
    GetPropertyReply, VisualClass, Visualid,
};
use x11rb::resource_manager;
use x11rb::rust_connection::RustConnection;
use x11rb::xcb_ffi::{XCBConnection, load_libxcb};
use xim::x11rb::HasConnection;

use super::super::{CursorIcon, Monitor, PhysicalPosition, PhysicalSize, SystemError};

// ========================================================================
// Constants
// ========================================================================

/// The first XInput version with touch, in its two parts.
const INPUT_VERSION: (u16, u16) = (2, 2);

/// The first XInput version with a touchpad's pinches, in its two parts.
const PINCH_VERSION: (u16, u16) = (2, 4);

/// The first RandR version that lists monitors, in its two parts.
const MONITORS_VERSION: (u32, u32) = (1, 5);

/// The version of the sync extension asked for, in its two parts.
const SYNC_VERSION: (u8, u8) = (3, 1);

/// The bits per pixel of a window with a transparent part.
const TRANSPARENT_DEPTH: u8 = 32;

/// The longest property read, in units of four bytes: longer than any here.
const LONGEST_PROPERTY: u32 = 4 * 1024 * 1024;

/// The dots per inch of a display at a scale of 1.
const PLAIN_DPI: f64 = 96.0;

/// The largest scale taken for that of a display, whose own word on its size
/// is often wrong.
const LARGEST_SCALE: f64 = 20.0;

/// What a display's scale is rounded to a multiple of: one in this many.
const SCALE_STEPS: f64 = 12.0;

const MILLIMETERS_PER_INCH: f64 = 25.4;

// ========================================================================
// Data Structures
// ========================================================================

x11rb::atom_manager! {
    /// The names the desktop's conventions give things.
    pub(super) Atoms: AtomsCookie {
        MANAGER,
        INCR,
        TARGETS,
        TEXT_URI_LIST: b"text/uri-list",
        UTF8_STRING,
        WM_CHANGE_STATE,
        WM_DELETE_WINDOW,
        WM_PROTOCOLS,
        XIM_SERVERS,
        XdndActionCopy,
        XdndAware,
        XdndDrop,
        XdndEnter,
        XdndFinished,
        XdndLeave,
        XdndPosition,
        XdndSelection,
        XdndStatus,
        XdndTypeList,
        _MOTIF_WM_HINTS,
        _NET_ACTIVE_WINDOW,
        _NET_CURRENT_DESKTOP,
        _NET_FRAME_EXTENTS,
        _NET_WM_ICON,
        _NET_WM_MOVERESIZE,
        _NET_WM_NAME,
        _NET_WM_PID,
        _NET_WM_PING,
        _NET_WM_STATE,
        _NET_WM_STATE_ABOVE,
        _NET_WM_STATE_FULLSCREEN,
        _NET_WM_STATE_MAXIMIZED_HORZ,
        _NET_WM_STATE_MAXIMIZED_VERT,
        _NET_WM_STATE_MODAL,
        _NET_WM_STATE_SKIP_TASKBAR,
        _NET_WM_SYNC_REQUEST,
        _NET_WM_SYNC_REQUEST_COUNTER,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_DIALOG,
        _NET_WM_WINDOW_TYPE_DND,
        _NET_WM_WINDOW_TYPE_NORMAL,
        _NET_WM_WINDOW_TYPE_POPUP_MENU,
        _NET_WM_WINDOW_TYPE_UTILITY,
        _NET_WORKAREA,
        _XSETTINGS_SETTINGS,
    }
}

/// The connections to the X server and what never changes on it.
pub(super) struct Server {
    pub(super) atoms: Atoms,
    /// The connection the events come over.
    pub(super) connection: RustConnection,
    /// The name a program that blends windows together goes by here.
    compositor: Atom,
    cursor_theme: cursor::Handle,
    /// The pointer shapes used so far, `None` one the theme lacks.
    cursors: Mutex<HashMap<CursorIcon, Option<u32>>>,
    /// The connection the GPU's driver draws through.
    gpu: XCBConnection,
    /// Whether the server can list its monitors.
    lists_monitors: bool,
    /// Whether it tells of a touchpad's pinches.
    pub(super) pinches: bool,
    pub(super) root: u32,
    pub(super) screen: usize,
    /// Whether a window can leave the pointer to what is under a part of it.
    pub(super) shapes: bool,
    /// Whether a window can say when it has drawn itself at a new size.
    pub(super) syncs: bool,
    /// How a window with a transparent part is shown, where one can be.
    transparent: Option<Visual>,
    /// How any other is shown.
    visual: Visual,
}

/// How the pixels of a window become colors.
#[derive(Clone, Copy, Debug)]
pub(super) struct Visual {
    pub(super) colormap: Colormap,
    pub(super) depth: u8,
    pub(super) id: Visualid,
}

/// The event loop's connection to the X server, to draw through.
#[derive(Clone, Debug)]
pub(crate) struct DisplayHandle(pub(super) Arc<Server>);

// ========================================================================
// Server Implementations
// ========================================================================

impl Server {
    /// Connects to the server of `DISPLAY`; an error when it lacks what
    /// every desktop's has.
    pub(super) fn connect() -> Result<Self, SystemError> {
        load_libxcb()?;
        let (gpu, _) = XCBConnection::connect(None)?;
        let (connection, screen) = RustConnection::connect(None)?;
        let atoms = Atoms::new(&connection)?.reply()?;
        // The server answers with the lower of its version and this one.
        let (major, minor) = PINCH_VERSION;
        let input = connection.xinput_xi_query_version(major, minor)?.reply()?;
        let version = (input.major_version, input.minor_version);
        if version < INPUT_VERSION {
            return Err("the X server is too old: it lacks XInput 2.2".into());
        }
        let lists_monitors = connection
            .extension_information(randr::X11_EXTENSION_NAME)?
            .is_some()
            && {
                let (major, minor) = MONITORS_VERSION;
                let version = connection.randr_query_version(major, minor)?.reply()?;
                (version.major_version, version.minor_version) >= MONITORS_VERSION
            };
        let syncs = connection
            .extension_information(sync::X11_EXTENSION_NAME)?
            .is_some()
            && {
                let (major, minor) = SYNC_VERSION;
                connection.sync_initialize(major, minor)?.reply().is_ok()
            };
        let compositor = format!("_NET_WM_CM_S{screen}");
        let compositor = connection.intern_atom(false, compositor.as_bytes())?;
        let compositor = compositor.reply()?.atom;
        let shapes = connection
            .extension_information(shape::X11_EXTENSION_NAME)?
            .is_some();
        let database = resource_manager::new_from_default(&connection)?;
        let cursor_theme = cursor::Handle::new(&connection, screen, &database)?.reply()?;
        let shown = &connection.setup().roots[screen];
        let root = shown.root;
        let visual = Visual {
            colormap: shown.default_colormap,
            depth: shown.root_depth,
            id: shown.root_visual,
        };
        let id = shown
            .allowed_depths
            .iter()
            .filter(|depth| depth.depth == TRANSPARENT_DEPTH)
            .flat_map(|depth| &depth.visuals)
            .find(|visual| visual.class == VisualClass::TRUE_COLOR)
            .map(|visual| visual.visual_id);
        let transparent = match id {
            Some(id) => {
                let colormap = connection.generate_id()?;
                connection.create_colormap(ColormapAlloc::NONE, colormap, root, id)?;
                Some(Visual {
                    colormap,
                    depth: TRANSPARENT_DEPTH,
                    id,
                })
            }
            None => None,
        };
        Ok(Self {
            atoms,
            compositor,
            connection,
            cursor_theme,
            cursors: Mutex::default(),
            gpu,
            lists_monitors,
            pinches: version >= PINCH_VERSION,
            root,
            screen,
            shapes,
            syncs,
            transparent,
            visual,
        })
    }

    /// The atoms of `names`, in order, those that cannot be had left out.
    pub(super) fn atoms_of(&self, names: &[&str]) -> Vec<Atom> {
        let atom_of = |name: &&str| {
            let asked = self.connection.intern_atom(false, name.as_bytes());
            Some(asked.ok()?.reply().ok()?.atom)
        };
        names.iter().filter_map(atom_of).collect()
    }

    /// Whether a window can have a shadow around it now: one that lets what
    /// is under it through, to the eye and to the pointer.
    pub(super) fn has_shadows(&self) -> bool {
        let compositor = || {
            let asked = self.connection.get_selection_owner(self.compositor);
            asked.ok()?.reply().ok()
        };
        self.shapes
            && self.transparent.is_some()
            && compositor().is_some_and(|answer| answer.owner != x11rb::NONE)
    }

    /// How a window is shown, `transparent` one with a transparent part.
    pub(super) fn visual(&self, transparent: bool) -> Visual {
        self.transparent
            .filter(|_| transparent)
            .unwrap_or(self.visual)
    }

    /// The pointer shape `icon`, or `None` when the theme lacks it.
    pub(super) fn cursor(&self, icon: CursorIcon) -> Option<u32> {
        let mut cursors = self.cursors.lock().unwrap_or_else(PoisonError::into_inner);
        *cursors.entry(icon).or_insert_with(|| {
            let names = [icon.name()]
                .into_iter()
                .chain(icon.alt_names().iter().copied());
            names
                .filter_map(|name| {
                    self.cursor_theme
                        .load_cursor(&self.connection, name)
                        .inspect_err(|error| log::warn!("the pointer keeps its shape: {error}"))
                        .ok()
                })
                .find(|cursor| *cursor != x11rb::NONE)
        })
    }

    /// Makes the requests of `ask` and sends them off. One that cannot be
    /// sent is logged: the loop ends on the broken connection itself.
    pub(super) fn ask(&self, ask: impl FnOnce(&RustConnection) -> Result<(), ConnectionError>) {
        if let Err(error) = ask(&self.connection).and_then(|()| self.connection.flush()) {
            log::warn!("the X server was not asked: {error}");
        }
    }

    /// Tells the window manager `kind` of `window`, with `data`.
    pub(super) fn tell_manager(
        &self,
        window: u32,
        kind: Atom,
        data: [u32; 5],
    ) -> Result<(), ConnectionError> {
        let message = ClientMessageEvent::new(32, window, kind, data);
        let to_manager = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        self.connection
            .send_event(false, self.root, to_manager, message)?;
        Ok(())
    }

    /// Waits until the server has done all it was asked.
    pub(super) fn settle(&self) -> Result<(), ReplyError> {
        self.connection.get_input_focus()?.reply()?;
        Ok(())
    }

    /// The property `name` of `window`; empty when it has none.
    pub(super) fn property(&self, window: u32, name: Atom) -> Result<GetPropertyReply, ReplyError> {
        self.connection
            .get_property(false, window, name, AtomEnum::ANY, 0, LONGEST_PROPERTY)?
            .reply()
    }

    /// The numbers in the property `name` of `window`; none when it has no
    /// such property, or when it cannot be read.
    pub(super) fn numbers(&self, window: u32, name: Atom) -> Vec<u32> {
        self.property(window, name)
            .ok()
            .and_then(|property| Some(property.value32()?.collect()))
            .unwrap_or_default()
    }

    /// Where the top left corner of `window` is on the desktop.
    pub(super) fn position_of(&self, window: u32) -> Result<PhysicalPosition<i32>, ReplyError> {
        let at = self
            .connection
            .translate_coordinates(window, self.root, 0, 0)?
            .reply()?;
        Ok(PhysicalPosition::new(at.dst_x.into(), at.dst_y.into()))
    }

    /// The displays there are now, each at the scale its size asks for: the
    /// whole desktop as one where the server cannot say.
    pub(super) fn monitors(&self) -> Result<Vec<Monitor>, ReplyError> {
        if self.lists_monitors {
            let listed = self.connection.randr_get_monitors(self.root, true)?;
            let monitors = listed.reply()?.monitors.into_iter().map(|monitor| {
                let size = PhysicalSize::new(monitor.width.into(), monitor.height.into());
                let millimeters = (monitor.width_in_millimeters, monitor.height_in_millimeters);
                Monitor {
                    position: PhysicalPosition::new(monitor.x.into(), monitor.y.into()),
                    scale_factor: scale_of_display(size, millimeters),
                    size,
                }
            });
            let monitors: Vec<Monitor> = monitors.collect();
            if !monitors.is_empty() {
                return Ok(monitors);
            }
        }
        let whole = self.connection.get_geometry(self.root)?.reply()?;
        Ok(vec![Monitor {
            position: PhysicalPosition::new(0, 0),
            scale_factor: 1.0,
            size: PhysicalSize::new(whole.width.into(), whole.height.into()),
        }])
    }
}

impl HasConnection for Server {
    type Connection = RustConnection;

    fn conn(&self) -> &RustConnection {
        &self.connection
    }
}

impl Debug for Server {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("Server").finish_non_exhaustive()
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

impl HasDisplayHandle for Server {
    fn display_handle(&self) -> Result<handles::DisplayHandle<'_>, HandleError> {
        self.gpu.display_handle()
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The scale at which text is as big on a display of `size` pixels, that
/// many `millimeters` wide and high, as on a plain one; never below 1.
fn scale_of_display(size: PhysicalSize<u32>, millimeters: (u32, u32)) -> f64 {
    let pixels = f64::from(size.width) * f64::from(size.height);
    let area = f64::from(millimeters.0) * f64::from(millimeters.1);
    if area == 0.0 {
        return 1.0;
    }
    let scale = (pixels / area).sqrt() * MILLIMETERS_PER_INCH / PLAIN_DPI;
    let scale = ((scale * SCALE_STEPS).round() / SCALE_STEPS).max(1.0);
    match scale <= LARGEST_SCALE {
        true => scale,
        false => 1.0,
    }
}

/// The scale at `dpi` dots per inch, or `None` for one no display has.
pub(super) fn scale_at_dpi(dpi: f64) -> Option<f64> {
    let scale = dpi / PLAIN_DPI;
    is_scale(scale).then_some(scale)
}

/// Whether a display can have `scale`.
pub(super) fn is_scale(scale: f64) -> bool {
    scale > 0.0 && scale <= LARGEST_SCALE
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_a_display_is_scaled_by_its_density_unless_that_is_nonsense() {
        let laptop = PhysicalSize::new(3840, 2160);
        assert_eq!(scale_of_display(laptop, (344, 194)), 35.0 / 12.0);
        assert_eq!(
            scale_of_display(PhysicalSize::new(1920, 1080), (531, 299)),
            1.0
        );
        assert_eq!(
            scale_of_display(PhysicalSize::new(1920, 1080), (1600, 900)),
            1.0,
            "a television is not drawn smaller"
        );
        assert_eq!(scale_of_display(laptop, (0, 0)), 1.0, "a projector");
        assert_eq!(scale_of_display(laptop, (16, 9)), 1.0, "an aspect ratio");
        assert_eq!(scale_at_dpi(144.0), Some(1.5));
        assert_eq!(scale_at_dpi(0.0), None);
        assert_eq!(scale_at_dpi(f64::NAN), None);
    }
}
