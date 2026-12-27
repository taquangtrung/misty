//! Files dragged over a window from other apps, and dropped on it, by the
//! XDND protocol: the app they come from tells each step in a message.

use std::path::PathBuf;

use x11rb::errors::ConnectionError;
use x11rb::protocol::xproto::{
    ClientMessageEvent, ConnectionExt as _, EventMask, SelectionNotifyEvent,
};

use super::super::{PhysicalPosition, WindowEvent, parse_uri_list};
use super::server::Server;
use super::state::State;

// ========================================================================
// Constants
// ========================================================================

/// In the message that files came, the bit saying their kinds are too many
/// for it and stand in a property instead.
const HAS_LIST_OF_KINDS: u32 = 1;

/// In the answer to a step, the bit that takes the files.
pub(super) const TAKES: u32 = 1;

/// In the answer to a step, the bit asking to be told every one.
const WANTS_EVERY_STEP: u32 = 2;

/// In the answer to a drop, the bit saying it was taken.
const TAKEN: u32 = 1;

// ========================================================================
// Data Structures
// ========================================================================

/// Something dragged over a window.
#[derive(Debug)]
pub(super) struct FileDrag {
    /// Whether it was dropped; the list of files may come after.
    dropped: bool,
    /// The files, once their list came.
    files: Option<Vec<PathBuf>>,
    /// Whether it is files at all.
    has_files: bool,
    /// Whether their list was asked for.
    is_asked: bool,
    /// The window it comes from.
    source: u32,
    /// The window it is over.
    window: u32,
}

// ========================================================================
// State Implementations
// ========================================================================

impl State {
    /// Follows the step of a drag `message` tells, and says whether it was
    /// one.
    pub(super) fn follow_drag(&mut self, message: &ClientMessageEvent) -> bool {
        let atoms = self.server.atoms;
        let data = message.data.as_data32();
        let kind = message.type_;
        if kind == atoms.XdndEnter {
            self.start_drag(message.window, data);
        } else if kind == atoms.XdndPosition {
            self.move_drag(data);
        } else if kind == atoms.XdndLeave {
            self.cancel_drag();
        } else if kind == atoms.XdndDrop {
            if let Some(drag) = &mut self.drag {
                drag.dropped = true;
                // Nothing to wait for when it brings no files.
                if !drag.has_files || !drag.is_asked {
                    drag.files.get_or_insert_default();
                }
            }
            self.finish_drop();
        } else {
            return false;
        }
        true
    }

    /// Takes the list of files that `event` says has come.
    pub(super) fn read_drag(&mut self, event: &SelectionNotifyEvent) {
        let atoms = self.server.atoms;
        let Some(drag) = &mut self.drag else {
            return;
        };
        if event.selection != atoms.XdndSelection || event.requestor != drag.window {
            return;
        }
        let list = match event.property {
            x11rb::NONE => None,
            property => self
                .server
                .property(drag.window, property)
                .ok()
                .filter(|list| list.type_ == atoms.TEXT_URI_LIST),
        };
        let files = list.map_or_else(Vec::new, |list| {
            parse_uri_list(&String::from_utf8_lossy(&list.value))
        });
        let window = drag.window;
        drag.files = Some(files.clone());
        self.server.ask(|connection| {
            connection.delete_property(window, atoms.XdndSelection)?;
            Ok(())
        });
        for file in files {
            self.tell(window, WindowEvent::FileHovered(file));
        }
        self.finish_drop();
    }

    /// Notes what came over `window`, by the `data` of the message.
    fn start_drag(&mut self, window: u32, data: [u32; 5]) {
        self.cancel_drag();
        let [source, flags, first, second, third] = data;
        let atoms = &self.server.atoms;
        let kinds = match flags & HAS_LIST_OF_KINDS {
            0 => vec![first, second, third],
            _ => self.server.numbers(source, atoms.XdndTypeList),
        };
        self.drag = Some(FileDrag {
            dropped: false,
            files: None,
            has_files: kinds.contains(&atoms.TEXT_URI_LIST),
            is_asked: false,
            source,
            window,
        });
    }

    /// Follows the pointer to the place in `data`, and answers whether the
    /// files may be dropped there.
    fn move_drag(&mut self, data: [u32; 5]) {
        let Some(drag) = &mut self.drag else {
            return;
        };
        let [_, _, place, time, _] = data;
        let (window, source, has_files) = (drag.window, drag.source, drag.has_files);
        let asks = has_files && !drag.is_asked;
        drag.is_asked |= has_files;
        let server = &self.server;
        let atoms = &server.atoms;
        server.ask(|connection| {
            if asks {
                connection.convert_selection(
                    window,
                    atoms.XdndSelection,
                    atoms.TEXT_URI_LIST,
                    atoms.XdndSelection,
                    time,
                )?;
            }
            let (flags, action) = match has_files {
                true => (TAKES | WANTS_EVERY_STEP, atoms.XdndActionCopy),
                false => (WANTS_EVERY_STEP, x11rb::NONE),
            };
            tell_app(
                server,
                source,
                atoms.XdndStatus,
                [window, flags, 0, 0, action],
            )
        });
        if has_files && let Some(surface) = self.window(window) {
            // Both halves of the place count from the desktop's corner.
            let corner = surface.status().position;
            let (x, y) = ((place >> 16) as u16, place as u16);
            let position = PhysicalPosition::new(
                f64::from(i32::from(x) - corner.x),
                f64::from(i32::from(y) - corner.y),
            );
            self.tell(window, WindowEvent::PointerMoved(position));
        }
    }

    /// Hands the files dropped to their window, once both the drop and their
    /// list have come.
    fn finish_drop(&mut self) {
        let ready = |drag: &mut FileDrag| drag.dropped && drag.files.is_some();
        let Some(drag) = self.drag.take_if(ready) else {
            return;
        };
        let files = drag.files.unwrap_or_default();
        let server = &self.server;
        let atoms = &server.atoms;
        server.ask(|_| {
            let (flags, action) = match files.is_empty() {
                true => (0, x11rb::NONE),
                false => (TAKEN, atoms.XdndActionCopy),
            };
            let data = [drag.window, flags, action, 0, 0];
            tell_app(server, drag.source, atoms.XdndFinished, data)
        });
        for file in files {
            self.tell(drag.window, WindowEvent::FileDropped(file));
        }
        // The pointer itself says where it is next.
        if drag.has_files {
            self.tell(drag.window, WindowEvent::PointerLeft);
        }
    }

    /// Lets go of what went elsewhere.
    fn cancel_drag(&mut self) {
        if let Some(drag) = self.drag.take()
            && drag.has_files
        {
            self.tell(drag.window, WindowEvent::FileHoverCancelled);
            self.tell(drag.window, WindowEvent::PointerLeft);
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Tells `app`, the window at the other end of a drag, a step of `kind`.
pub(super) fn tell_app(
    server: &Server,
    app: u32,
    kind: u32,
    data: [u32; 5],
) -> Result<(), ConnectionError> {
    let message = ClientMessageEvent::new(32, app, kind, data);
    server
        .connection
        .send_event(false, app, EventMask::NO_EVENT, message)?;
    Ok(())
}
