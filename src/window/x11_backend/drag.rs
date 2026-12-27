//! Files and text dragged over a window from other apps, and dropped on it,
//! by the XDND protocol: the app they come from tells each step in a message.

use x11rb::errors::ConnectionError;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask, SelectionNotifyEvent,
};

use super::super::linux::kind_wanted;
use super::super::{DragData, PhysicalPosition, WindowEvent};
use super::server::Server;
use super::state::State;

// ========================================================================
// Constants
// ========================================================================

/// In the message that a drag came, the bit saying their kinds are too many
/// for it and stand in a property instead.
const HAS_LIST_OF_KINDS: u32 = 1;

/// In the answer to a step, the bit that takes what is dragged.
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
pub(super) struct DragOver {
    /// What it holds, once that came: `Some(None)` when that is nothing.
    contents: Option<Option<DragData>>,
    /// Whether it was dropped; what it holds may come after.
    dropped: bool,
    /// Whether what it holds was asked for.
    is_asked: bool,
    /// The kind to ask for it as, if a window takes any it has.
    kind: Option<Kind>,
    /// The window it comes from.
    source: u32,
    /// The window it is over.
    window: u32,
}

/// A kind of data, by its name and its atom.
#[derive(Clone, Copy, Debug)]
struct Kind {
    atom: Atom,
    name: &'static str,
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
                // Nothing to wait for when it brings nothing taken here.
                if !drag.is_asked {
                    drag.contents.get_or_insert_default();
                }
            }
            self.finish_drop();
        } else {
            return false;
        }
        true
    }

    /// Takes what is dragged, which `event` says has come.
    pub(super) fn read_drag(&mut self, event: &SelectionNotifyEvent) {
        let atoms = self.server.atoms;
        let Some(drag) = &mut self.drag else {
            return;
        };
        if event.selection != atoms.XdndSelection || event.requestor != drag.window {
            return;
        }
        let text_kinds = [atoms.UTF8_STRING, AtomEnum::STRING.into()];
        let contents = drag.kind.and_then(|kind| {
            if event.property == x11rb::NONE {
                return None;
            }
            let given = self.server.property(drag.window, event.property).ok()?;
            let is_known = given.type_ == kind.atom || text_kinds.contains(&given.type_);
            is_known.then(|| DragData::read(kind.name, &given.value))?
        });
        let window = drag.window;
        drag.contents = Some(contents.clone());
        self.server.ask(|connection| {
            connection.delete_property(window, atoms.XdndSelection)?;
            Ok(())
        });
        match contents {
            Some(DragData::Files(files)) => {
                for file in files {
                    self.tell(window, WindowEvent::FileHovered(file));
                }
            }
            Some(DragData::Text(_)) => self.tell(window, WindowEvent::TextHovered),
            None => {}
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
        let atom_of = |name: &str| self.server.atoms_of(&[name]).first().copied();
        let is_offered = |name: &str| atom_of(name).is_some_and(|atom| kinds.contains(&atom));
        let kind =
            kind_wanted(is_offered).and_then(|name| atom_of(name).map(|atom| Kind { atom, name }));
        self.drag = Some(DragOver {
            contents: None,
            dropped: false,
            is_asked: false,
            kind,
            source,
            window,
        });
    }

    /// Follows the pointer to the place in `data`, and answers whether it
    /// may be dropped there.
    fn move_drag(&mut self, data: [u32; 5]) {
        let Some(drag) = &mut self.drag else {
            return;
        };
        let [_, _, place, time, _] = data;
        let (window, source, kind) = (drag.window, drag.source, drag.kind);
        let asked = kind.filter(|_| !drag.is_asked);
        drag.is_asked |= kind.is_some();
        let server = &self.server;
        let atoms = &server.atoms;
        server.ask(|connection| {
            if let Some(kind) = asked {
                connection.convert_selection(
                    window,
                    atoms.XdndSelection,
                    kind.atom,
                    atoms.XdndSelection,
                    time,
                )?;
            }
            let (flags, action) = match kind.is_some() {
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
        if kind.is_some()
            && let Some(surface) = self.window(window)
        {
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

    /// Hands what was dropped to its window, once both the drop and what it
    /// holds have come.
    fn finish_drop(&mut self) {
        let ready = |drag: &mut DragOver| drag.dropped && drag.contents.is_some();
        let Some(drag) = self.drag.take_if(ready) else {
            return;
        };
        let contents = drag.contents.flatten();
        let server = &self.server;
        let atoms = &server.atoms;
        server.ask(|_| {
            let (flags, action) = match contents.is_some() {
                true => (TAKEN, atoms.XdndActionCopy),
                false => (0, x11rb::NONE),
            };
            let data = [drag.window, flags, action, 0, 0];
            tell_app(server, drag.source, atoms.XdndFinished, data)
        });
        match contents {
            Some(DragData::Files(files)) => {
                for file in files {
                    self.tell(drag.window, WindowEvent::FileDropped(file));
                }
            }
            Some(DragData::Text(text)) => {
                self.tell(drag.window, WindowEvent::TextDropped(text));
            }
            None => {}
        }
        // The pointer itself says where it is next.
        if drag.kind.is_some() {
            self.tell(drag.window, WindowEvent::PointerLeft);
        }
    }

    /// Lets go of what went elsewhere.
    fn cancel_drag(&mut self) {
        if let Some(drag) = self.drag.take()
            && drag.kind.is_some()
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
