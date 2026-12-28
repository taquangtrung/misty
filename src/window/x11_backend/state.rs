//! What the X server says, gathered into window events for the event loop to
//! hand on.

use std::collections::VecDeque;
use std::sync::{Arc, Weak};
use std::time::Instant;

use kbvm::xkb::x11::KbvmX11Ext;
use x11rb::connection::Connection;
use x11rb::errors::ConnectionError;
use x11rb::protocol::Event;
use x11rb::protocol::randr::{ConnectionExt as _, NotifyMask};
use x11rb::protocol::sync::Int64;
use x11rb::protocol::xinput::{
    ButtonPressEvent, ConnectionExt as _, Device, EventMask as InputEvents,
    GesturePinchUpdateEvent, PointerEventFlags, TouchBeginEvent, XIEventMask,
};
use x11rb::protocol::xkb::{
    self, ConnectionExt as _, MapPart, PerClientFlag, SelectEventsAux, StateNotifyEvent,
};
use x11rb::protocol::xproto::{
    ChangeWindowAttributesAux, ClientMessageEvent, ConfigureNotifyEvent, ConnectionExt as _,
    EventMask, FocusInEvent, KEY_PRESS_EVENT, KeyPressEvent, NotifyDetail, NotifyMode, Property,
    PropertyNotifyEvent,
};

use super::super::linux::{Keyboard, Pinch};
use super::super::{
    Modifiers, Monitor, PhysicalPosition, PhysicalSize, PointerButton, SystemError, Touch,
    TouchPhase, WheelDelta, WindowEvent,
};
use super::drag::DragOver;
use super::drag_out::DragOut;
use super::popup::PopupSurface;
use super::scroll::ScrollAxes;
use super::server::Server;
use super::settings::Settings;
use super::text_input::{Said, TextInput};
use super::window::{FrameWidths, ResizeWait, Surface};

// ========================================================================
// Constants
// ========================================================================

/// The bit of an event sent by an app rather than the server.
const SENT: u8 = 0x80;

/// How far the server's key codes are from the kernel's.
const FIRST_KEY: u8 = 8;

/// The part of a key event's state that holds the modifiers, and where in
/// it the layout is.
const MODIFIER_BITS: u16 = 0xff;
const LAYOUT_SHIFT: u16 = 13;
const LAYOUT_BITS: u16 = 0b11;

/// The parts of a pixel the pointer's place is counted in.
const POINTER_UNIT: f64 = 65536.0;

/// The buttons a wheel presses, one for each notch.
const WHEEL_UP: u32 = 4;
const WHEEL_DOWN: u32 = 5;
const WHEEL_LEFT: u32 = 6;
const WHEEL_RIGHT: u32 = 7;

// ========================================================================
// Data Structures
// ========================================================================

/// What the server has said.
pub(super) struct State {
    /// What is dragged over a window from another app.
    pub(super) drag: Option<DragOver>,
    /// What happened and is still to be handed on, oldest first, each with
    /// the number of its window.
    pub(super) events: VecDeque<(u32, WindowEvent)>,
    /// What is dragged out of a window.
    pub(super) drag_out: Option<DragOut>,
    /// The window with the keyboard.
    focus: Option<u32>,
    /// The keys down, by the server's codes.
    held: Vec<u8>,
    /// When the left button went down, while it is.
    pub(super) held_since: Option<u32>,
    /// Whether the user changed the layout since it was read.
    is_keymap_old: bool,
    keys: Keyboard,
    /// The modifiers held now.
    modifiers: Modifiers,
    /// The modifiers the window with the keyboard was last told.
    told_modifiers: Modifiers,
    pub(super) monitors: Vec<Monitor>,
    /// Two fingers pinching a touchpad over a window.
    pinch: Option<Pinch<u32>>,
    /// The open popups, each gone once the app dropped it.
    popups: Vec<Weak<PopupSurface>>,
    /// The keys down that the server repeats.
    repeating: Vec<u8>,
    scroll: ScrollAxes,
    pub(super) server: Arc<Server>,
    settings: Settings,
    text_input: TextInput,
    /// The open windows, each gone once the app dropped it.
    pub(super) windows: Vec<Weak<Surface>>,
}

// ========================================================================
// State Implementations
// ========================================================================

impl State {
    /// What there is on `server` now, all of whose changes it is asked to
    /// tell.
    pub(super) fn new(server: Arc<Server>) -> Result<Self, SystemError> {
        let connection = &server.connection;
        let changes = EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY;
        let watched = ChangeWindowAttributesAux::new().event_mask(changes);
        connection.change_window_attributes(server.root, &watched)?;
        let displays = NotifyMask::SCREEN_CHANGE | NotifyMask::CRTC_CHANGE;
        connection.randr_select_input(server.root, displays)?;
        let devices = InputEvents {
            deviceid: Device::ALL.into(),
            mask: vec![XIEventMask::DEVICE_CHANGED | XIEventMask::HIERARCHY],
        };
        connection.xinput_xi_select_events(server.root, &[devices])?;
        select_keyboard(&server)?;
        let mut keys = Keyboard::default();
        // The server repeats keys itself.
        keys.set_repeat(0, 0);
        let keyboard = xkb::ID::USE_CORE_KBD.into();
        let held = connection.xkb_get_state(keyboard)?.reply()?;
        let modifiers = keys.set_modifiers(
            held.base_mods.into(),
            held.latched_mods.into(),
            held.locked_mods.into(),
            u8::from(held.group).into(),
        );
        let mut scroll = ScrollAxes::default();
        scroll.read(&server)?;
        Ok(Self {
            drag: None,
            events: VecDeque::new(),
            drag_out: None,
            focus: None,
            held: Vec::new(),
            held_since: None,
            is_keymap_old: true,
            keys,
            modifiers,
            told_modifiers: Modifiers::default(),
            monitors: server.monitors()?,
            pinch: None,
            popups: Vec::new(),
            repeating: Vec::new(),
            scroll,
            settings: Settings::new(&server)?,
            text_input: TextInput::new(&server),
            windows: Vec::new(),
            server,
        })
    }

    // --------------------------------------------------------------------
    // Windows
    // --------------------------------------------------------------------

    /// The open window `id`.
    pub(super) fn window(&self, id: u32) -> Option<Arc<Surface>> {
        self.surfaces().find(|window| window.id == id)
    }

    /// The open windows.
    pub(super) fn surfaces(&self) -> impl Iterator<Item = Arc<Surface>> {
        self.windows.iter().filter_map(Weak::upgrade)
    }

    /// The open popups, in the order opened.
    fn open_popups(&self) -> impl Iterator<Item = Arc<PopupSurface>> {
        self.popups.iter().filter_map(Weak::upgrade)
    }

    /// Adds `event`, which happened to `window`.
    pub(super) fn tell(&mut self, window: u32, event: WindowEvent) {
        self.events.push_back((window, event));
    }

    /// The scale of a display with `position` on it: the user's for all of
    /// them, else its own.
    pub(super) fn scale_at(&self, position: PhysicalPosition<i32>) -> f64 {
        let holds = |monitor: &&Monitor| {
            let PhysicalPosition { x, y } = monitor.position;
            let PhysicalSize { width, height } = monitor.size.cast::<i32>();
            (x..x + width).contains(&position.x) && (y..y + height).contains(&position.y)
        };
        self.settings.scale.unwrap_or_else(|| {
            let monitor = self.monitors.iter().find(holds).or(self.monitors.first());
            monitor.map_or(1.0, |monitor| monitor.scale_factor)
        })
    }

    /// The scale of every display, where the user chose one.
    pub(super) fn chosen_scale(&self) -> Option<f64> {
        self.settings.scale
    }

    /// Follows `popup`, open from now on.
    pub(super) fn add_popup(&mut self, popup: &Arc<PopupSurface>) {
        if self.popups.is_empty() {
            self.watch_presses(true);
        }
        self.popups.push(Arc::downgrade(popup));
    }

    /// Lets go of the windows and popups the app dropped.
    pub(super) fn drop_closed(&mut self) {
        self.windows.retain(|window| window.strong_count() > 0);
        self.drop_orphaned_drag();
        let had_popups = !self.popups.is_empty();
        self.popups.retain(|popup| popup.strong_count() > 0);
        if had_popups && self.popups.is_empty() {
            self.watch_presses(false);
        }
    }

    /// Has the server tell of every press on the desktop, or no longer.
    fn watch_presses(&self, watched: bool) {
        let events = InputEvents {
            deviceid: Device::ALL_MASTER.into(),
            mask: vec![match watched {
                true => XIEventMask::RAW_BUTTON_PRESS,
                false => XIEventMask::default(),
            }],
        };
        self.server.ask(|connection| {
            connection.xinput_xi_select_events(self.server.root, &[events])?;
            Ok(())
        });
    }

    /// Tells the input method what the window with the keyboard wants, where
    /// it changed.
    pub(super) fn apply_text_wish(&mut self) {
        let window = self.focus.and_then(|focus| self.window(focus));
        let wish = window.map(|window| (window.id, window.status().text));
        self.text_input_did(|input| input.follow(wish));
    }

    /// Hands on what the input method says while `act` runs, to the window
    /// text was composed in before it, or is after when that was none.
    fn text_input_did<R>(&mut self, act: impl FnOnce(&mut TextInput) -> R) -> R {
        let (before, _) = self.text_input.take_said();
        let result = act(&mut self.text_input);
        let (after, said) = self.text_input.take_said();
        for said in said {
            match said {
                Said::Event(event) => {
                    if let Some(window) = before.or(after) {
                        self.tell(window, WindowEvent::Ime(event));
                    }
                }
                Said::Key(key) => self.follow_key(&key),
            }
        }
        result
    }

    // --------------------------------------------------------------------
    // What the server says
    // --------------------------------------------------------------------

    /// Takes in what has come from the server, and says whether anything
    /// had.
    pub(super) fn take_in(&mut self) -> Result<bool, ConnectionError> {
        let mut has_come = false;
        while let Some(event) = self.server.connection.poll_for_event()? {
            has_come = true;
            self.follow(&event);
        }
        Ok(has_come)
    }

    /// Takes in `event`.
    fn follow(&mut self, event: &Event) {
        self.note_held(event);
        if self.follow_drag_out(event) {
            return;
        }
        if self.text_input_did(|input| input.filter(event)) {
            return;
        }
        match event {
            Event::ClientMessage(message) => self.follow_message(message),
            Event::ConfigureNotify(event) => self.follow_configure(event),
            Event::DestroyNotify(event) => {
                self.text_input_did(|input| input.forget(event.window));
                if self.settings.holder == Some(event.window) {
                    self.settings.holder = None;
                }
            }
            // The app may ask for what is gone, a window just closed say.
            Event::Error(error) => log::debug!("the X server refused a request: {error:?}"),
            Event::Expose(event) => {
                let window = match self.dragged_from(event.window) {
                    Some(source) => self.window(source),
                    None => self.target_of(event.window).map(|(window, _)| window),
                };
                if let Some(window) = window {
                    window.status().redraw = true;
                }
            }
            Event::FocusIn(event) if is_focus_change(event) => self.gain_focus(event.event),
            Event::FocusOut(event) if is_focus_change(event) => self.lose_focus(event.event),
            Event::KeyPress(key) | Event::KeyRelease(key) => self.follow_key(key),
            Event::MapNotify(event) => {
                if let Some(window) = self.window(event.window) {
                    let mut status = window.status();
                    status.mapped = true;
                    // Now the popups it waited to open can.
                    status.redraw = true;
                }
            }
            Event::PropertyNotify(event) => self.follow_property(event),
            Event::UnmapNotify(event) => {
                if let Some(window) = self.window(event.window) {
                    window.status().mapped = false;
                }
            }
            Event::RandrNotify(_) | Event::RandrScreenChangeNotify(_) => {
                match self.server.monitors() {
                    Ok(monitors) => self.monitors = monitors,
                    Err(error) => log::warn!("the displays are not known anew: {error}"),
                }
                self.rescale();
            }
            Event::SelectionNotify(event) => self.read_drag(event),
            Event::XinputButtonPress(event) => self.follow_button(event, true),
            Event::XinputButtonRelease(event) => self.follow_button(event, false),
            Event::XinputDeviceChanged(_) | Event::XinputHierarchy(_) => self.read_scroll(),
            Event::XinputEnter(event) => {
                self.read_scroll();
                self.move_pointer(event.event, event.event_x, event.event_y);
            }
            Event::XinputGesturePinchBegin(event) => {
                let target = self.target_of(event.event);
                self.pinch = target.map(|(window, _)| Pinch::over(window.id));
            }
            Event::XinputGesturePinchEnd(_) => self.pinch = None,
            Event::XinputGesturePinchUpdate(event) => self.follow_pinch(event),
            Event::XinputLeave(event) => {
                if let Some((window, _)) = self.target_of(event.event) {
                    self.tell(window.id, WindowEvent::PointerLeft);
                }
            }
            Event::XinputMotion(event) => {
                let scrolled = self.scroll.follow(event);
                self.move_pointer(event.event, event.event_x, event.event_y);
                if let Some(delta) = scrolled
                    && let Some((window, _)) = self.target_of(event.event)
                {
                    self.tell(window.id, WindowEvent::Wheel(delta));
                }
            }
            Event::XinputRawButtonPress(_) => self.follow_press_elsewhere(),
            Event::XinputTouchBegin(event) => self.follow_finger(event, TouchPhase::Started),
            Event::XinputTouchEnd(event) => self.follow_finger(event, TouchPhase::Ended),
            Event::XinputTouchUpdate(event) => self.follow_finger(event, TouchPhase::Moved),
            Event::XkbMapNotify(_) => self.is_keymap_old = true,
            Event::XkbNewKeyboardNotify(_) => self.is_keymap_old = true,
            Event::XkbStateNotify(event) => self.follow_modifiers(event),
            _ => {}
        }
    }

    /// Follows a message from the window manager or another app.
    fn follow_message(&mut self, message: &ClientMessageEvent) {
        if self.follow_drag(message) {
            return;
        }
        let atoms = self.server.atoms;
        let data = message.data.as_data32();
        let [first, _, low, high, _] = data;
        if message.type_ == atoms.MANAGER {
            if data[1] == self.settings.selection {
                let found = self.settings.find_holder(&self.server);
                self.rescale_after(found);
            }
        } else if message.type_ != atoms.WM_PROTOCOLS {
        } else if first == atoms.WM_DELETE_WINDOW {
            self.tell(message.window, WindowEvent::CloseRequested);
        } else if first == atoms._NET_WM_PING {
            let server = &self.server;
            // Sent back as it came, to say the app answers.
            server.ask(|_| server.tell_manager(server.root, message.type_, data));
        } else if first == atoms._NET_WM_SYNC_REQUEST
            && let Some(window) = self.window(message.window)
        {
            window.status().resize = ResizeWait::Announced(Int64 {
                hi: high.cast_signed(),
                lo: low,
            });
        }
    }

    /// Follows a window to its new place and size.
    fn follow_configure(&mut self, event: &ConfigureNotifyEvent) {
        let Some(window) = self.window(event.window) else {
            return;
        };
        // The window manager counts from the desktop's corner, the server
        // from that of the frame.
        let position = match event.response_type & SENT {
            0 => match self.server.position_of(event.window) {
                Ok(position) => position,
                Err(_) => return,
            },
            _ => PhysicalPosition::new(event.x.into(), event.y.into()),
        };
        let size = PhysicalSize::new(event.width.into(), event.height.into());
        let (is_moved, is_resized, outer) = {
            let mut status = window.status();
            let changes = (status.position != position, status.size != size);
            status.position = position;
            status.size = size;
            if let ResizeWait::Announced(value) = status.resize {
                status.resize = ResizeWait::Sized(value);
                status.redraw = true;
            }
            status.redraw |= changes.1;
            (changes.0, changes.1, status.outer_position())
        };
        let is_told = |event: &WindowEvent, events: &VecDeque<(u32, WindowEvent)>| {
            events
                .iter()
                .any(|told| told.0 == window.id && told.1 == *event)
        };
        if is_resized && !is_told(&WindowEvent::Resized, &self.events) {
            self.tell(window.id, WindowEvent::Resized);
        }
        if is_moved {
            self.tell(window.id, WindowEvent::Moved(outer));
            for popup in self.open_popups() {
                if popup.owner == window.id {
                    popup.follow(position);
                }
            }
        }
        if self.settings.scale.is_none() && self.monitors.len() > 1 {
            self.rescale();
        }
    }

    /// Follows a change of what a window, or the desktop, says of itself.
    fn follow_property(&mut self, event: &PropertyNotifyEvent) {
        let atoms = self.server.atoms;
        let name = event.atom;
        if event.window == self.server.root {
            if name == u32::from(x11rb::protocol::xproto::AtomEnum::RESOURCE_MANAGER) {
                let read = self.settings.read(&self.server);
                self.rescale_after(read);
            } else if name == atoms.XIM_SERVERS {
                self.text_input_did(TextInput::connect);
            }
        } else if self.settings.holder == Some(event.window) {
            if name == atoms._XSETTINGS_SETTINGS {
                let read = self.settings.read(&self.server);
                self.rescale_after(read);
            }
        } else if name == atoms.XdndSelection {
            if event.state == Property::NEW_VALUE {
                self.read_drag_piece(event.window);
            }
        } else if let Some(window) = self.window(event.window) {
            if name == atoms._NET_WM_STATE {
                let states = self.server.numbers(event.window, name);
                window.follow_states(&states);
            } else if name == atoms._NET_FRAME_EXTENTS {
                let widths = self.server.numbers(event.window, name);
                if let [left, right, top, bottom] = widths[..] {
                    window.status().frame = FrameWidths {
                        bottom,
                        left,
                        right,
                        top,
                    };
                }
            }
        }
    }

    /// Gives every window the scale the settings ask for, once `read`.
    fn rescale_after(&mut self, read: Result<(), SystemError>) {
        match read {
            Ok(()) => self.rescale(),
            Err(error) => log::warn!("the desktop's settings are not known: {error}"),
        }
    }

    /// Gives every window the scale of the display it is on.
    fn rescale(&mut self) {
        let windows: Vec<_> = self.surfaces().collect();
        for window in windows {
            let middle = {
                let status = window.status();
                let size = status.size.cast::<i32>();
                PhysicalPosition::new(
                    status.position.x + size.width / 2,
                    status.position.y + size.height / 2,
                )
            };
            let scale_factor = self.scale_at(middle);
            if window.rescale(scale_factor) {
                self.tell(window.id, WindowEvent::ScaleFactorChanged(scale_factor));
            }
        }
    }

    // --------------------------------------------------------------------
    // The pointer and fingers
    // --------------------------------------------------------------------

    /// The window that gets the input of the window `id`, its own or that
    /// of a popup of its, and where `id` is in it.
    fn target_of(&self, id: u32) -> Option<(Arc<Surface>, PhysicalPosition<i32>)> {
        if let Some(window) = self.window(id) {
            return Some((window, PhysicalPosition::new(0, 0)));
        }
        let popup = self.open_popups().find(|popup| popup.id == id)?;
        Some((self.window(popup.owner)?, popup.corner()))
    }

    /// The place `x`, `y` on the window `id`, on the window that gets its
    /// input.
    fn place_on(&self, id: u32, x: i32, y: i32) -> Option<(u32, PhysicalPosition<f64>)> {
        let (window, corner) = self.target_of(id)?;
        let position = PhysicalPosition::new(
            f64::from(x) / POINTER_UNIT + f64::from(corner.x),
            f64::from(y) / POINTER_UNIT + f64::from(corner.y),
        );
        Some((window.id, position))
    }

    /// Follows the pointer to `x`, `y` on the window `id`.
    fn move_pointer(&mut self, id: u32, x: i32, y: i32) {
        if let Some((window, position)) = self.place_on(id, x, y) {
            self.tell(window, WindowEvent::PointerMoved(position));
        }
    }

    /// Follows a button going down, or up when not `pressed`.
    fn follow_button(&mut self, event: &ButtonPressEvent, pressed: bool) {
        let Some((window, _)) = self.target_of(event.event) else {
            return;
        };
        let notch = match event.detail {
            WHEEL_UP => Some((0.0, 1.0)),
            WHEEL_DOWN => Some((0.0, -1.0)),
            WHEEL_LEFT => Some((1.0, 0.0)),
            WHEEL_RIGHT => Some((-1.0, 0.0)),
            _ => None,
        };
        match notch {
            Some((across, down)) => {
                // One the server made up from scrolling was told already.
                let is_told = event.flags.contains(PointerEventFlags::POINTER_EMULATED);
                if pressed && !is_told {
                    let delta = WheelDelta::Lines(across, down);
                    self.tell(window.id, WindowEvent::Wheel(delta));
                }
            }
            None => {
                let button = button_of(event.detail);
                if button == PointerButton::Left {
                    self.held_since = pressed.then_some(event.time);
                }
                self.tell(window.id, WindowEvent::PointerButton(button, pressed));
            }
        }
    }

    /// Follows the fingers of a pinch.
    fn follow_pinch(&mut self, event: &GesturePinchUpdateEvent) {
        if let Some(pinch) = &mut self.pinch
            && let Some(grown) = pinch.step_to(f64::from(event.scale) / POINTER_UNIT)
        {
            let window = pinch.window;
            self.tell(window, WindowEvent::Pinched(grown));
        }
    }

    /// Has a press outside the app, on the title bar or the desktop say,
    /// reach the window with a popup open, so a menu closes as it does on a
    /// press beside it: it may take the keyboard from no window.
    fn follow_press_elsewhere(&mut self) {
        let Some(owner) = self.open_popups().last().map(|popup| popup.owner) else {
            return;
        };
        let pointer = self.server.connection.query_pointer(owner);
        let pointer = pointer.ok().and_then(|asked| asked.reply().ok());
        let (Some(pointer), Some(window)) = (pointer, self.window(owner)) else {
            return;
        };
        let (x, y) = (i32::from(pointer.win_x), i32::from(pointer.win_y));
        let is_in = |corner: PhysicalPosition<i32>, size: PhysicalSize<u32>| {
            let size = size.cast::<i32>();
            (corner.x..corner.x + size.width).contains(&x)
                && (corner.y..corner.y + size.height).contains(&y)
        };
        if is_in(PhysicalPosition::new(0, 0), window.status().size)
            || self
                .open_popups()
                .map(|popup| popup.place())
                .any(|place| is_in(place.position, place.size))
        {
            return;
        }
        let position = PhysicalPosition::new(f64::from(x), f64::from(y));
        self.tell(owner, WindowEvent::PointerMoved(position));
        for pressed in [true, false] {
            let press = WindowEvent::PointerButton(PointerButton::Left, pressed);
            self.tell(owner, press);
        }
        self.tell(owner, WindowEvent::PointerLeft);
    }

    /// Follows a finger that did `phase`.
    fn follow_finger(&mut self, event: &TouchBeginEvent, phase: TouchPhase) {
        if let Some((window, position)) = self.place_on(event.event, event.event_x, event.event_y) {
            let touch = Touch {
                id: event.detail.into(),
                phase,
                position,
            };
            self.tell(window, WindowEvent::Touched(touch));
        }
    }

    /// Learns anew what there is to scroll with and where each is.
    fn read_scroll(&mut self) {
        if let Err(error) = self.scroll.read(&self.server) {
            log::warn!("the wheel may jump: {error}");
        }
    }

    // --------------------------------------------------------------------
    // The keyboard
    // --------------------------------------------------------------------

    /// Notes the key `event` presses or lets go of, before an input method
    /// may keep it: one pressed again without being let go repeats.
    fn note_held(&mut self, event: &Event) {
        match event {
            Event::KeyPress(key) => {
                let code = key.detail;
                if !self.held.contains(&code) {
                    self.held.push(code);
                } else if !self.repeating.contains(&code) {
                    self.repeating.push(code);
                }
            }
            Event::KeyRelease(key) => {
                self.held.retain(|code| *code != key.detail);
                self.repeating.retain(|code| *code != key.detail);
            }
            _ => {}
        }
    }

    /// Follows a key going down or up.
    fn follow_key(&mut self, event: &KeyPressEvent) {
        let Some(code) = event.detail.checked_sub(FIRST_KEY) else {
            return;
        };
        if self.window(event.event).is_none() {
            return;
        }
        if self.is_keymap_old {
            self.read_keymap();
        }
        // The modifiers as the key went down: an input method may have kept
        // it until they changed.
        let state = u16::from(event.state);
        let layout = state >> LAYOUT_SHIFT & LAYOUT_BITS;
        let modifiers =
            self.keys
                .set_modifiers((state & MODIFIER_BITS).into(), 0, 0, layout.into());
        self.tell_modifiers(event.event, modifiers);
        let code = u32::from(code);
        let key = match event.response_type & !SENT {
            KEY_PRESS_EVENT => {
                let mut key = self.keys.press(code, Instant::now());
                key.repeat = self.repeating.contains(&event.detail);
                key
            }
            _ => self.keys.release(code),
        };
        self.tell(event.event, WindowEvent::Key(key));
        self.tell_modifiers(event.event, self.modifiers);
    }

    /// Follows the modifiers, whichever window has the keyboard.
    fn follow_modifiers(&mut self, event: &StateNotifyEvent) {
        self.modifiers = self.keys.set_modifiers(
            event.base_mods.into(),
            event.latched_mods.into(),
            event.locked_mods.into(),
            u8::from(event.group).into(),
        );
        if let Some(focus) = self.focus {
            self.tell_modifiers(focus, self.modifiers);
        }
    }

    /// Tells `window` that `modifiers` are held, unless it knows.
    fn tell_modifiers(&mut self, window: u32, modifiers: Modifiers) {
        if self.told_modifiers != modifiers {
            self.told_modifiers = modifiers;
            self.tell(window, WindowEvent::ModifiersChanged(modifiers));
        }
    }

    /// Reads what each key types.
    fn read_keymap(&mut self) {
        self.is_keymap_old = false;
        let connection = &self.server.connection;
        match connection.get_xkb_keymap(xkb::ID::USE_CORE_KBD.into()) {
            Ok(keymap) => self.keys.set_keymap(&keymap),
            Err(error) => {
                log::error!("the keyboard types as before, its layout is unreadable: {error}");
            }
        }
    }

    /// Notes that the window `id` has the keyboard.
    fn gain_focus(&mut self, id: u32) {
        let Some(window) = self.window(id) else {
            return;
        };
        if self.focus == Some(id) {
            return;
        }
        if let Some(before) = self.focus {
            self.lose_focus(before);
        }
        window.status().focused = true;
        window.set_urgent(false);
        self.focus = Some(id);
        // The window manager may have raised the window over them.
        for popup in self.open_popups().filter(|popup| popup.owner == id) {
            popup.raise();
        }
        // A key held since before repeats here and was not pressed here.
        let keys = self.server.connection.query_keymap();
        if let Some(keys) = keys.ok().and_then(|asked| asked.reply().ok()) {
            self.held = keys_in(&keys.keys);
        }
        self.tell(id, WindowEvent::Focused(true));
        self.tell_modifiers(id, self.modifiers);
    }

    /// Notes that the window `id` no longer has the keyboard.
    fn lose_focus(&mut self, id: u32) {
        if self.focus != Some(id) {
            return;
        }
        self.focus = None;
        self.held.clear();
        self.repeating.clear();
        self.keys.leave();
        self.apply_text_wish();
        if let Some(window) = self.window(id) {
            window.status().focused = false;
        }
        self.tell_modifiers(id, Modifiers::default());
        self.tell(id, WindowEvent::Focused(false));
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Has the server tell of the keyboard's layout and modifiers, and repeat a
/// key held down without pretending that it was let go in between.
fn select_keyboard(server: &Server) -> Result<(), SystemError> {
    let connection = &server.connection;
    connection.setup_xkb_extension()?;
    let keyboard = xkb::ID::USE_CORE_KBD.into();
    let repeats = PerClientFlag::DETECTABLE_AUTO_REPEAT;
    connection
        .xkb_per_client_flags(
            keyboard,
            repeats,
            repeats,
            xkb::BoolCtrl::default(),
            xkb::BoolCtrl::default(),
            xkb::BoolCtrl::default(),
        )?
        .reply()?;
    let events = xkb::EventType::MAP_NOTIFY
        | xkb::EventType::NEW_KEYBOARD_NOTIFY
        | xkb::EventType::STATE_NOTIFY;
    let parts = MapPart::KEY_TYPES
        | MapPart::KEY_SYMS
        | MapPart::MODIFIER_MAP
        | MapPart::EXPLICIT_COMPONENTS
        | MapPart::KEY_ACTIONS
        | MapPart::VIRTUAL_MODS
        | MapPart::VIRTUAL_MOD_MAP;
    connection.xkb_select_events(
        keyboard,
        xkb::EventType::default(),
        events,
        parts,
        parts,
        &SelectEventsAux::new(),
    )?;
    Ok(())
}

/// Whether `event` says that a window gained or lost the keyboard for good:
/// not while a shortcut of the desktop borrows it, nor for the pointer's
/// sake.
fn is_focus_change(event: &FocusInEvent) -> bool {
    let is_borrowed = matches!(event.mode, NotifyMode::GRAB | NotifyMode::UNGRAB);
    let is_for_pointer = matches!(
        event.detail,
        NotifyDetail::INFERIOR | NotifyDetail::POINTER | NotifyDetail::POINTER_ROOT
    );
    !is_borrowed && !is_for_pointer
}

/// The codes of the keys whose bits are set in `bits`.
fn keys_in(bits: &[u8]) -> Vec<u8> {
    let codes = 0..=u8::MAX;
    codes
        .filter(|code| {
            bits.get(usize::from(code / 8))
                .is_some_and(|byte| byte >> (code % 8) & 1 == 1)
        })
        .collect()
}

/// The button the server numbers `number`.
pub(super) fn button_of(number: u32) -> PointerButton {
    match number {
        1 => PointerButton::Left,
        2 => PointerButton::Middle,
        3 => PointerButton::Right,
        8 => PointerButton::Back,
        9 => PointerButton::Forward,
        other => PointerButton::Other(u16::try_from(other).unwrap_or(0)),
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_the_keyboard_is_lost_only_to_another_window() {
        let event = |mode, detail| FocusInEvent {
            detail,
            event: 1,
            mode,
            response_type: 0,
            sequence: 0,
        };
        let is_change = |mode, detail| is_focus_change(&event(mode, detail));
        assert!(is_change(NotifyMode::NORMAL, NotifyDetail::NONLINEAR));
        assert!(is_change(NotifyMode::WHILE_GRABBED, NotifyDetail::ANCESTOR));
        assert!(!is_change(NotifyMode::GRAB, NotifyDetail::NONLINEAR));
        assert!(!is_change(NotifyMode::NORMAL, NotifyDetail::POINTER));
    }

    #[test]
    fn test_the_keys_down_are_read_from_their_bits() {
        let mut bits = [0; 32];
        bits[4] = 0b0000_0100;
        bits[31] = 0b1000_0000;
        assert_eq!(keys_in(&bits), [34, 255]);
    }
}
