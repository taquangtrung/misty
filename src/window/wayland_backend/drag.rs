//! Files and text dragged over a window from other apps and dropped on it,
//! and dragged out of one into them.

use std::fs::File;
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::OwnedFd;
use std::sync::Arc;
use std::thread;

use rustix::event::{PollFd, PollFlags, poll};
use smithay_client_toolkit::data_device_manager::data_device::{DataDeviceData, DataDeviceHandler};
use smithay_client_toolkit::data_device_manager::data_offer::{DataOfferHandler, DragOffer};
use smithay_client_toolkit::data_device_manager::data_source::{DataSourceHandler, DragSource};
use smithay_client_toolkit::data_device_manager::{ReadPipe, WritePipe};
use smithay_client_toolkit::delegate_data_device;
use smithay_client_toolkit::reexports::client::protocol::wl_data_device::WlDataDevice;
use smithay_client_toolkit::reexports::client::protocol::wl_data_device_manager::DndAction;
use smithay_client_toolkit::reexports::client::protocol::wl_data_source::WlDataSource;
use smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface;
use smithay_client_toolkit::reexports::client::{Connection, Proxy as _, QueueHandle};
use smithay_client_toolkit::shell::WaylandSurface as _;

use super::super::linux::kind_wanted;
use super::super::{DragData, DragLabel, LogicalPosition, PointerButton, WindowEvent, WindowId};
use super::drag_icon::{DragIcon, IconSurface};
use super::state::{State, moved_by, physical};
use super::window::Surface;

// ========================================================================
// Constants
// ========================================================================

/// How much of a drag is read at once, in bytes.
const CHUNK: usize = 16 * 1024;

/// The most taken of a drag, in bytes: more than any real one holds, and an
/// end to one that has none.
const MOST_BYTES: usize = 16 * 1024 * 1024;

// ========================================================================
// Data Structures
// ========================================================================

/// Something dragged over a window.
pub(super) struct DragOver {
    /// What was read of it.
    bytes: Vec<u8>,
    /// What it holds, once read whole: `Some(None)` when that is nothing.
    contents: Option<Option<DragData>>,
    /// The offer that was dropped, once it was; the rest of what it holds
    /// may come after.
    dropped: Option<DragOffer>,
    /// The kind it is read as.
    kind: &'static str,
    /// Where it is read from, until read whole.
    pub(super) pipe: Option<ReadPipe>,
    /// Where the surface it is over is in the window.
    surface: LogicalPosition<i32>,
    window: WindowId,
}

/// What is dragged out of a window, until the app it went to has it.
pub(super) struct DragOut {
    /// What the app it is dropped on is given.
    contents: Arc<str>,
    /// The label beside the pointer.
    icon: Arc<IconSurface>,
    /// The kinds it can be asked for as.
    kinds: &'static [&'static str],
    /// What the compositor asks for it; the drag ends with it.
    source: DragSource,
}

// ========================================================================
// DragOver Implementations
// ========================================================================

impl DragOver {
    /// Reads what has come of it, and says whether that was all.
    fn read(&mut self) -> bool {
        let Some(pipe) = &mut self.pipe else {
            return false;
        };
        let mut chunk = [0; CHUNK];
        match pipe.read(&mut chunk) {
            Ok(length) if length > 0 && self.bytes.len() < MOST_BYTES => {
                self.bytes.extend_from_slice(&chunk[..length]);
                return false;
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => return false,
            Ok(_) => {}
            Err(error) => log::warn!("what is dragged is not all known: {error}"),
        }
        self.pipe = None;
        self.contents = Some(DragData::read(self.kind, &self.bytes));
        true
    }
}

// ========================================================================
// State Implementations
// ========================================================================

impl State {
    /// Reads what has come of what is dragged, once there is something to
    /// read, and tells the window of it when it is whole.
    pub(super) fn read_drag(&mut self) {
        let Some(drag) = &mut self.drag else {
            return;
        };
        if !drag.read() {
            return;
        }
        let window = drag.window;
        match drag.contents.as_ref().and_then(Option::as_ref) {
            Some(DragData::Files(files)) => {
                let hovered = files.iter().cloned().map(WindowEvent::FileHovered);
                self.events.extend(hovered.map(|event| (window, event)));
            }
            Some(DragData::Text(_)) => {
                self.events.push_back((window, WindowEvent::TextHovered));
            }
            None => {}
        }
        self.finish_drop();
    }

    /// Has the press held on `window` drag `data` to other apps, with
    /// `label` beside the pointer; nothing where there was no press or the
    /// compositor has no drags.
    pub(super) fn drag_out(
        &mut self,
        window: &Surface,
        data: &DragData,
        label: &DragLabel,
    ) -> Option<DragIcon> {
        let (devices, device) = (self.data_devices.as_ref()?, self.drag_target.as_ref()?);
        let press = window.last_press()?;
        let queue = &window.queue;
        let kinds = data.kinds().iter().copied();
        let source = devices.create_drag_and_drop_source(queue, kinds, DndAction::Copy);
        let scale_factor = window.status().scale_factor;
        let backend = window.backend.clone();
        let icon = Arc::new(IconSurface::new(
            self,
            queue,
            backend,
            label.size,
            scale_factor,
        ));
        let origin = window.toplevel.wl_surface();
        source.start_drag(device, origin, Some(&icon.surface), press.serial);
        let out = DragOut {
            contents: data.contents().into(),
            icon: Arc::clone(&icon),
            kinds: data.kinds(),
            source,
        };
        if let Some(before) = self.drag_out.replace(out) {
            before.icon.end();
        }
        // The compositor keeps the pointer and tells of no release.
        let release = WindowEvent::PointerButton(PointerButton::Left, false);
        self.events.push_back((window.id, release));
        self.events.push_back((window.id, WindowEvent::PointerLeft));
        Some(DragIcon(icon))
    }

    /// Lets go of what was dragged out as `source`: it was taken, or went
    /// nowhere.
    fn end_drag_out(&mut self, source: &WlDataSource) {
        let is_ended = |out: &mut DragOut| out.source.inner() == source;
        if let Some(out) = self.drag_out.take_if(is_ended) {
            out.icon.end();
        }
    }

    /// Hands what was dropped to the window, once both the drop and what it
    /// holds have come.
    fn finish_drop(&mut self) {
        let ready = |drag: &mut DragOver| drag.dropped.is_some() && drag.contents.is_some();
        let Some(drag) = self.drag.take_if(ready) else {
            return;
        };
        let contents = drag.contents.flatten();
        if let Some(offer) = drag.dropped {
            // Ending a drop no one took is an error.
            if contents.is_some() && !offer.selected_action.is_empty() {
                offer.finish();
            }
            offer.destroy();
        }
        match contents {
            Some(DragData::Files(files)) => {
                let dropped = files.into_iter().map(WindowEvent::FileDropped);
                self.events
                    .extend(dropped.map(|event| (drag.window, event)));
            }
            Some(DragData::Text(text)) => {
                let dropped = WindowEvent::TextDropped(text);
                self.events.push_back((drag.window, dropped));
            }
            None => {}
        }
        // The pointer itself says where it is next.
        self.events
            .push_back((drag.window, WindowEvent::PointerLeft));
    }

    /// Lets go of what went elsewhere.
    fn cancel_drag(&mut self) {
        if let Some(drag) = self.drag.take() {
            let events = [WindowEvent::FileHoverCancelled, WindowEvent::PointerLeft];
            self.events.extend(events.map(|event| (drag.window, event)));
        }
    }

    /// Tells the window something is dragged over that it is at `position`
    /// on its surface: the pointer says nothing itself while it drags.
    fn move_drag(&mut self, position: (f64, f64)) {
        let Some(drag) = &self.drag else {
            return;
        };
        let (id, surface) = (drag.window, drag.surface);
        if let Some(window) = self.window(id) {
            let position = physical(&window, moved_by(position, surface));
            self.events
                .push_back((id, WindowEvent::PointerMoved(position)));
        }
    }
}

// ========================================================================
// What the compositor says
// ========================================================================

impl DataDeviceHandler for State {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        device: &WlDataDevice,
        x: f64,
        y: f64,
        surface: &WlSurface,
    ) {
        // One dropped before that never came whole.
        self.cancel_drag();
        let Some(offer) = drag_offer(device) else {
            return;
        };
        let kind = offer.with_mime_types(|types| {
            kind_wanted(|kind| types.iter().any(|offered| offered == kind))
        });
        let (Some((window, surface)), Some(kind)) = (self.target_of(surface), kind) else {
            offer.accept_mime_type(offer.serial, None);
            return;
        };
        offer.accept_mime_type(offer.serial, Some(kind.to_owned()));
        offer.set_actions(DndAction::Copy, DndAction::Copy);
        match offer.receive(kind.to_owned()) {
            Ok(pipe) => {
                self.drag = Some(DragOver {
                    bytes: Vec::new(),
                    contents: None,
                    dropped: None,
                    kind,
                    pipe: Some(pipe),
                    surface,
                    window: window.id,
                });
                self.move_drag((x, y));
            }
            Err(error) => log::warn!("what is dragged is unknown: {error}"),
        }
    }

    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {
        if self
            .drag
            .as_ref()
            .is_some_and(|drag| drag.dropped.is_none())
        {
            self.cancel_drag();
        }
    }

    fn motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice, x: f64, y: f64) {
        self.move_drag((x, y));
    }

    /// The clipboard is not this layer's.
    fn selection(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataDevice) {}

    fn drop_performed(&mut self, _: &Connection, _: &QueueHandle<Self>, device: &WlDataDevice) {
        let Some(offer) = drag_offer(device) else {
            return;
        };
        match &mut self.drag {
            Some(drag) => drag.dropped = Some(offer),
            None => offer.destroy(),
        }
        self.finish_drop();
    }
}

impl DataOfferHandler for State {
    fn source_actions(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &mut DragOffer,
        _: DndAction,
    ) {
    }

    fn selected_action(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &mut DragOffer,
        _: DndAction,
    ) {
    }
}

impl DataSourceHandler for State {
    fn accept_mime(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlDataSource,
        _: Option<String>,
    ) {
    }

    fn send_request(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        source: &WlDataSource,
        kind: String,
        pipe: WritePipe,
    ) {
        if let Some(out) = self.drag_out.as_ref()
            && out.source.inner() == source
            && out.kinds.contains(&kind.as_str())
        {
            let contents = Arc::clone(&out.contents);
            // The app reading may be slow, or this one.
            thread::spawn(move || {
                if let Err(error) = write_contents(pipe.into(), &contents) {
                    log::warn!("what was dragged was not all told: {error}");
                }
            });
        }
    }

    fn cancelled(&mut self, _: &Connection, _: &QueueHandle<Self>, source: &WlDataSource) {
        self.end_drag_out(source);
    }

    fn dnd_dropped(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}

    fn dnd_finished(&mut self, _: &Connection, _: &QueueHandle<Self>, source: &WlDataSource) {
        self.end_drag_out(source);
    }

    fn action(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource, _: DndAction) {}
}

delegate_data_device!(State);

// ========================================================================
// Functions
// ========================================================================

/// What is dragged over a window of `device`.
fn drag_offer(device: &WlDataDevice) -> Option<DragOffer> {
    device.data::<DataDeviceData>()?.drag_offer()
}

/// Writes `contents` to `pipe`, waiting where the app at its other end is slow
/// to read.
fn write_contents(pipe: OwnedFd, contents: &str) -> io::Result<()> {
    let mut pipe = File::from(pipe);
    let mut left = contents.as_bytes();
    while !left.is_empty() {
        match pipe.write(left) {
            Ok(written) => left = &left[written..],
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                let mut waited = [PollFd::new(&pipe, PollFlags::OUT)];
                poll(&mut waited, None)?;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}
