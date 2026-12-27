//! Files dragged over a window from other apps, and dropped on it.

use std::io::{ErrorKind, Read};
use std::path::PathBuf;

use smithay_client_toolkit::data_device_manager::data_device::{DataDeviceData, DataDeviceHandler};
use smithay_client_toolkit::data_device_manager::data_offer::{DataOfferHandler, DragOffer};
use smithay_client_toolkit::data_device_manager::data_source::DataSourceHandler;
use smithay_client_toolkit::data_device_manager::{ReadPipe, WritePipe};
use smithay_client_toolkit::delegate_data_device;
use smithay_client_toolkit::reexports::client::protocol::wl_data_device::WlDataDevice;
use smithay_client_toolkit::reexports::client::protocol::wl_data_device_manager::DndAction;
use smithay_client_toolkit::reexports::client::protocol::wl_data_source::WlDataSource;
use smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface;
use smithay_client_toolkit::reexports::client::{Connection, Proxy as _, QueueHandle};

use super::super::{LogicalPosition, WindowEvent, WindowId, parse_uri_list};
use super::state::{State, moved_by, physical};

// ========================================================================
// Constants
// ========================================================================

/// The kind of data a list of files is.
const FILE_LIST: &str = "text/uri-list";

/// How much of a list is read at once, in bytes.
const CHUNK: usize = 16 * 1024;

/// The longest list taken, in bytes: more than any real drag, and an end to
/// one that has none.
const LONGEST_LIST: usize = 16 * 1024 * 1024;

// ========================================================================
// Data Structures
// ========================================================================

/// Files dragged over a window.
pub(super) struct FileDrag {
    /// What was read of their list.
    bytes: Vec<u8>,
    /// What was dropped, once it was; the list may come after.
    dropped: Option<DragOffer>,
    /// The files, once their list was read whole.
    files: Option<Vec<PathBuf>>,
    /// Where the list comes from, until read whole.
    pub(super) list: Option<ReadPipe>,
    /// Where the surface they are over is in the window.
    surface: LogicalPosition<i32>,
    window: WindowId,
}

// ========================================================================
// FileDrag Implementations
// ========================================================================

impl FileDrag {
    /// Reads what has come of the list, and says whether that was all.
    fn read(&mut self) -> bool {
        let Some(list) = &mut self.list else {
            return false;
        };
        let mut chunk = [0; CHUNK];
        match list.read(&mut chunk) {
            Ok(length) if length > 0 && self.bytes.len() < LONGEST_LIST => {
                self.bytes.extend_from_slice(&chunk[..length]);
                return false;
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => return false,
            Ok(_) => {}
            Err(error) => log::warn!("the files dragged are not all known: {error}"),
        }
        self.list = None;
        self.files = Some(parse_uri_list(&String::from_utf8_lossy(&self.bytes)));
        true
    }
}

// ========================================================================
// State Implementations
// ========================================================================

impl State {
    /// Reads what has come of the list of the files dragged, once there is
    /// something to read, and tells the window of them when it is whole.
    pub(super) fn read_drag(&mut self) {
        let Some(drag) = &mut self.drag else {
            return;
        };
        if !drag.read() {
            return;
        }
        let hovered = drag.files.iter().flatten().cloned();
        let told = hovered.map(|file| (drag.window, WindowEvent::FileHovered(file)));
        self.events.extend(told);
        self.finish_drop();
    }

    /// Hands the files dropped to the window, once both the drop and their
    /// list have come.
    fn finish_drop(&mut self) {
        let ready = |drag: &mut FileDrag| drag.dropped.is_some() && drag.files.is_some();
        let Some(drag) = self.drag.take_if(ready) else {
            return;
        };
        let files = drag.files.unwrap_or_default();
        if let Some(offer) = drag.dropped {
            // Ending a drop no one took is an error.
            if !files.is_empty() && !offer.selected_action.is_empty() {
                offer.finish();
            }
            offer.destroy();
        }
        let dropped = files.into_iter().map(WindowEvent::FileDropped);
        self.events
            .extend(dropped.map(|event| (drag.window, event)));
        // The pointer itself says where it is next.
        self.events
            .push_back((drag.window, WindowEvent::PointerLeft));
    }

    /// Lets go of files that went elsewhere.
    fn cancel_drag(&mut self) {
        if let Some(drag) = self.drag.take() {
            let events = [WindowEvent::FileHoverCancelled, WindowEvent::PointerLeft];
            self.events.extend(events.map(|event| (drag.window, event)));
        }
    }

    /// Tells the window the files are over that they are at `position` on
    /// its surface: the pointer says nothing itself while it drags.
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
        // One dropped before whose list never came.
        self.cancel_drag();
        let Some(offer) = drag_offer(device) else {
            return;
        };
        let has_files =
            offer.with_mime_types(|types| types.iter().any(|offered| offered == FILE_LIST));
        let target = self.target_of(surface).filter(|_| has_files);
        let Some((window, surface)) = target else {
            offer.accept_mime_type(offer.serial, None);
            return;
        };
        offer.accept_mime_type(offer.serial, Some(FILE_LIST.to_owned()));
        offer.set_actions(DndAction::Copy, DndAction::Copy);
        match offer.receive(FILE_LIST.to_owned()) {
            Ok(list) => {
                self.drag = Some(FileDrag {
                    bytes: Vec::new(),
                    dropped: None,
                    files: None,
                    list: Some(list),
                    surface,
                    window: window.id,
                });
                self.move_drag((x, y));
            }
            Err(error) => log::warn!("the files dragged are unknown: {error}"),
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

/// Nothing is dragged out of a window yet.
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
        _: &WlDataSource,
        _: String,
        _: WritePipe,
    ) {
    }

    fn cancelled(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}

    fn dnd_dropped(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}

    fn dnd_finished(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlDataSource) {}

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
