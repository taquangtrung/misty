//! What the compositor says, gathered into window events for the event loop
//! to hand on.

use std::collections::VecDeque;
use std::fs::File;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use smithay_client_toolkit::activation::ActivationState;
use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState, SurfaceData};
use smithay_client_toolkit::data_device_manager::DataDeviceManagerState;
use smithay_client_toolkit::data_device_manager::data_device::DataDevice;
use smithay_client_toolkit::globals::GlobalData;
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::reexports::client::globals::GlobalList;
use smithay_client_toolkit::reexports::client::protocol::wl_keyboard::{
    self, KeyState, KeymapFormat, WlKeyboard,
};
use smithay_client_toolkit::reexports::client::protocol::wl_output::{Transform, WlOutput};
use smithay_client_toolkit::reexports::client::protocol::wl_pointer::WlPointer;
use smithay_client_toolkit::reexports::client::protocol::wl_seat::WlSeat;
use smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface;
use smithay_client_toolkit::reexports::client::protocol::wl_touch::WlTouch;
use smithay_client_toolkit::reexports::client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};
use smithay_client_toolkit::reexports::protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gesture_pinch_v1::ZwpPointerGesturePinchV1;
use smithay_client_toolkit::reexports::protocols::wp::pointer_gestures::zv1::client::zwp_pointer_gestures_v1::ZwpPointerGesturesV1;
use smithay_client_toolkit::reexports::protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::{self, WpFractionalScaleManagerV1};
use smithay_client_toolkit::reexports::protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::{self, WpFractionalScaleV1};
use smithay_client_toolkit::reexports::protocols::wp::idle_inhibit::zv1::client::zwp_idle_inhibit_manager_v1::{self, ZwpIdleInhibitManagerV1};
use smithay_client_toolkit::reexports::protocols::wp::idle_inhibit::zv1::client::zwp_idle_inhibitor_v1::{self, ZwpIdleInhibitorV1};
use smithay_client_toolkit::reexports::protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::ZwpTextInputManagerV3;
use smithay_client_toolkit::reexports::protocols::wp::viewporter::client::wp_viewport::{self, WpViewport};
use smithay_client_toolkit::reexports::protocols::wp::viewporter::client::wp_viewporter::{self, WpViewporter};
use smithay_client_toolkit::reexports::csd_frame::{self, FrameAction, FrameClick};
use smithay_client_toolkit::reexports::protocols::xdg::dialog::v1::client::xdg_dialog_v1::{self, XdgDialogV1};
use smithay_client_toolkit::reexports::protocols::xdg::dialog::v1::client::xdg_wm_dialog_v1::{self, XdgWmDialogV1};
use smithay_client_toolkit::reexports::protocols::xdg::shell::client::xdg_toplevel::ResizeEdge;
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::seat::pointer::{
    BTN_BACK, BTN_EXTRA, BTN_FORWARD, BTN_LEFT, BTN_MIDDLE, BTN_RIGHT, BTN_SIDE, PointerData, PointerEvent,
    PointerEventKind, PointerHandler, ThemeSpec, ThemedPointer,
};
use smithay_client_toolkit::seat::touch::{TouchData, TouchHandler};
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shell::xdg::XdgShell;
use smithay_client_toolkit::shell::xdg::popup::{Popup, PopupConfigure, PopupHandler};
use smithay_client_toolkit::shell::xdg::window::{self as xdg, WindowConfigure, WindowHandler};
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::subcompositor::SubcompositorState;
use smithay_client_toolkit::{
    delegate_compositor, delegate_output, delegate_pointer, delegate_registry, delegate_seat,
    delegate_shm, delegate_subcompositor, delegate_touch, delegate_xdg_popup, delegate_xdg_shell, delegate_xdg_window, registry_handlers,
};

use super::super::linux::{Keyboard, Pinch};
use super::super::{
    CursorIcon, LogicalPosition, LogicalSize, PhysicalPosition, PointerButton, SystemError, Touch,
    TouchPhase, WheelDelta, WindowEvent, WindowId,
};
use super::drag::{DragOut, DragOver};
use super::popup::{PopupStatus, PopupSurface};
use super::text_input::TextInput;
use super::title_bar::Drawing;
use super::window::{Press, Surface};

// ========================================================================
// Constants
// ========================================================================

/// The compositor counts fractional scales in 120ths.
const SCALE_UNIT: f64 = 120.0;

/// The first pointer button's code, for the number of one with no name.
const FIRST_BUTTON: u32 = BTN_LEFT;

// ========================================================================
// Data Structures
// ========================================================================

/// What the compositor offers and has said.
pub(super) struct State {
    pub(super) activation: Option<ActivationState>,
    pub(super) compositor: Arc<CompositorState>,
    /// Has files dragged from other apps, once there is a pointer.
    pub(super) drag_target: Option<DataDevice>,
    pub(super) data_devices: Option<DataDeviceManagerState>,
    /// Marks windows to be answered before the ones they belong to.
    pub(super) dialogs: Option<XdgWmDialogV1>,
    /// The files dragged over a window.
    pub(super) drag: Option<DragOver>,
    /// What happened and is still to be handed on, oldest first.
    pub(super) events: VecDeque<(WindowId, WindowEvent)>,
    /// What is dragged out of a window.
    pub(super) drag_out: Option<DragOut>,
    /// The fingers down, each with where it last was.
    fingers: Vec<Finger>,
    pub(super) fractional_scales: Option<WpFractionalScaleManagerV1>,
    /// Keeps the screen awake for a window.
    inhibitors: Option<ZwpIdleInhibitManagerV1>,
    /// The keyboard's object, let go of when the seat loses it.
    keyboard: Option<WlKeyboard>,
    pub(super) keys: Keyboard,
    /// The last press of a key, button, or finger, which shows the
    /// compositor that the user is using the app.
    pub(super) last_used: Option<Press>,
    pub(super) outputs: OutputState,
    /// Two fingers pinching a touchpad over a window.
    pub(super) pinch: Option<Pinch<WindowId>>,
    /// Tells of pinches, where the compositor does.
    pinches: Option<ZwpPointerGesturePinchV1>,
    pointer: Option<PointerOver>,
    pointer_gestures: Option<ZwpPointerGesturesV1>,
    /// The open popups, each gone once the app dropped it.
    pub(super) popups: Vec<Weak<PopupSurface>>,
    /// The last press on any window.
    pub(super) press: Arc<Mutex<Option<Press>>>,
    registry: RegistryState,
    seats: SeatState,
    pub(super) shell: XdgShell,
    shm: Shm,
    /// Puts a title bar beside a window, where the compositor can.
    subcompositor: Option<Arc<SubcompositorState>>,
    /// The line to the user's input method, where the compositor has one.
    pub(super) text_input: Option<TextInput>,
    text_inputs: Option<ZwpTextInputManagerV3>,
    touch: Option<WlTouch>,
    pub(super) viewporter: Option<WpViewporter>,
    /// The open windows, each gone once the app dropped it.
    pub(super) windows: Vec<Weak<Surface>>,
}

/// The pointer and the window it is over.
struct PointerOver {
    /// The shape the title bar gives it, while it is over one.
    bar_cursor: Option<CursorIcon>,
    /// The shape it has, or `None` when it must be set again.
    cursor: Option<CursorIcon>,
    pointer: ThemedPointer,
    window: Option<WindowId>,
}

/// A finger down on a window.
struct Finger {
    id: i32,
    position: PhysicalPosition<f64>,
    /// Where the surface it went down on is in the window.
    surface: LogicalPosition<i32>,
    window: WindowId,
}

// ========================================================================
// State Implementations
// ========================================================================

impl State {
    /// What the compositor of `globals` offers; an error when it lacks what
    /// every desktop's has.
    pub(super) fn new(
        globals: &GlobalList,
        queue: &QueueHandle<Self>,
    ) -> Result<Self, SystemError> {
        let compositor = CompositorState::bind(globals, queue)?;
        let subcompositor =
            SubcompositorState::bind(compositor.wl_compositor().clone(), globals, queue);
        Ok(Self {
            activation: ActivationState::bind(globals, queue).ok(),
            compositor: Arc::new(compositor),
            data_devices: DataDeviceManagerState::bind(globals, queue).ok(),
            dialogs: globals.bind(queue, 1..=1, GlobalData).ok(),
            drag: None,
            drag_target: None,
            events: VecDeque::new(),
            drag_out: None,
            fingers: Vec::new(),
            fractional_scales: globals.bind(queue, 1..=1, GlobalData).ok(),
            inhibitors: globals.bind(queue, 1..=1, GlobalData).ok(),
            keyboard: None,
            keys: Keyboard::default(),
            last_used: None,
            outputs: OutputState::new(globals, queue),
            pinch: None,
            pinches: None,
            pointer: None,
            pointer_gestures: globals.bind(queue, 1..=1, GlobalData).ok(),
            popups: Vec::new(),
            press: Arc::default(),
            registry: RegistryState::new(globals),
            seats: SeatState::new(globals, queue),
            shell: XdgShell::bind(globals, queue)?,
            shm: Shm::bind(globals, queue)?,
            subcompositor: subcompositor.ok().map(Arc::new),
            text_input: None,
            text_inputs: globals.bind(queue, 1..=1, GlobalData).ok(),
            touch: None,
            viewporter: globals.bind(queue, 1..=1, GlobalData).ok(),
            windows: Vec::new(),
        })
    }

    /// The open window `id`.
    pub(super) fn window(&self, id: WindowId) -> Option<Arc<Surface>> {
        self.surfaces().find(|window| window.id == id)
    }

    /// The open windows.
    pub(super) fn surfaces(&self) -> impl Iterator<Item = Arc<Surface>> {
        self.windows.iter().filter_map(Weak::upgrade)
    }

    /// The open popups, in the order opened.
    pub(super) fn open_popups(&self) -> impl Iterator<Item = Arc<PopupSurface>> {
        self.popups.iter().filter_map(Weak::upgrade)
    }

    /// The logical width and height no display is larger than, once the
    /// compositor has said.
    pub(super) fn largest_display(&self) -> Option<(i32, i32)> {
        self.outputs
            .outputs()
            .filter_map(|output| self.outputs.info(&output)?.logical_size)
            .reduce(|largest, size| (largest.0.max(size.0), largest.1.max(size.1)))
    }

    /// Adds the repeat of the key held down, when it is due at `now`.
    pub(super) fn repeat_key(&mut self, now: Instant) {
        if let Some(id) = self.keys.focus
            && let Some(repeat) = self.keys.take_repeat(now)
        {
            self.events.push_back((id, WindowEvent::Key(repeat)));
        }
    }

    /// Has the screen kept awake for the windows that want it, and no longer
    /// for those that do not.
    pub(super) fn apply_awake(&self, queue: &QueueHandle<Self>) {
        let Some(inhibitors) = &self.inhibitors else {
            return;
        };
        for window in self.surfaces() {
            let is_wanted = window.status().awake;
            let mut inhibitor = window
                .inhibitor
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            match (is_wanted, inhibitor.is_some()) {
                (true, false) => {
                    let surface = window.wl_surface();
                    *inhibitor = Some(inhibitors.create_inhibitor(surface, queue, GlobalData));
                }
                (false, true) => {
                    if let Some(inhibitor) = inhibitor.take() {
                        inhibitor.destroy();
                    }
                }
                (true, true) | (false, false) => {}
            }
        }
    }

    /// Gives the windows the sizes the app asked for.
    pub(super) fn apply_sizes(&mut self) {
        let surfaces: Vec<Arc<Surface>> = self.surfaces().collect();
        for window in surfaces {
            let is_new = window.status().take_wanted();
            if is_new {
                window.apply_size();
                self.events.push_back((window.id, WindowEvent::Resized));
            }
        }
    }

    /// Gives the pointer the shape its window asks for, where it changed.
    pub(super) fn apply_cursor(&mut self, connection: &Connection) {
        let Some(over) = &self.pointer else {
            return;
        };
        let wanted = over.bar_cursor.or_else(|| {
            let window = self.window(over.window?)?;
            Some(window.status().cursor)
        });
        let Some(wanted) = wanted else {
            return;
        };
        if let Some(over) = &mut self.pointer
            && over.cursor != Some(wanted)
        {
            // Kept even when the theme lacks it, so it is asked for once.
            over.cursor = Some(wanted);
            if let Err(error) = over.pointer.set_cursor(connection, wanted) {
                log::warn!("the pointer keeps its shape: {error}");
            }
        }
    }

    /// Tells the input method what the window with the text focus wants,
    /// where it changed.
    pub(super) fn apply_text_wish(&mut self) {
        let Some(id) = self.text_input.as_ref().and_then(TextInput::focus) else {
            return;
        };
        let Some(wish) = self.window(id).map(|window| window.status().text) else {
            return;
        };
        let event = self
            .text_input
            .as_mut()
            .and_then(|input| input.follow(wish));
        if let Some(event) = event {
            self.events.push_back((id, WindowEvent::Ime(event)));
        }
    }

    /// The open window drawing to `surface`.
    pub(super) fn window_of(&self, surface: &WlSurface) -> Option<Arc<Surface>> {
        self.surfaces()
            .find(|window| window.wl_surface() == surface)
    }

    /// The window that gets the input of `surface`, its own or that of a
    /// popup of its, and where the surface is in it.
    pub(super) fn target_of(
        &self,
        surface: &WlSurface,
    ) -> Option<(Arc<Surface>, LogicalPosition<i32>)> {
        if let Some(window) = self.window_of(surface) {
            return Some((window, LogicalPosition::new(0, 0)));
        }
        let popup = self
            .open_popups()
            .find(|popup| popup.wl_surface() == surface)?;
        Some((self.window(popup.owner)?, popup.corner()))
    }

    /// Has the title bar `event` of `pointer` happened on, if it is on one,
    /// do what it asks. The app hears only of what comes of it.
    fn point_at_title_bar(&mut self, pointer: &WlPointer, event: &PointerEvent) {
        let window = event
            .surface
            .data::<SurfaceData>()
            .and_then(SurfaceData::parent_surface)
            .and_then(|parent| self.window_of(parent));
        let Some(window) = window else {
            return;
        };
        match event.kind {
            PointerEventKind::Enter { .. } => {
                let cursor =
                    window
                        .title_bar()
                        .point(&event.surface, event.position, Duration::ZERO);
                if let Some(over) = &mut self.pointer {
                    over.bar_cursor = cursor;
                    over.cursor = None;
                }
            }
            PointerEventKind::Leave { .. } => {
                window.title_bar().leave();
                if let Some(over) = &mut self.pointer {
                    over.bar_cursor = None;
                }
            }
            PointerEventKind::Motion { time } => {
                let (cursor, moves) = {
                    let mut title_bar = window.title_bar();
                    let time = Duration::from_millis(time.into());
                    let cursor = title_bar.point(&event.surface, event.position, time);
                    (cursor, title_bar.take_move())
                };
                if let Some(over) = &mut self.pointer {
                    over.bar_cursor = cursor;
                }
                if moves && let Some(press) = window.last_press() {
                    window.toplevel.move_(&press.seat, press.serial);
                }
            }
            PointerEventKind::Press {
                button,
                serial,
                time,
            } => {
                if let Some(data) = pointer.data::<PointerData>() {
                    self.note_press(data.seat(), serial);
                }
                self.click_title_bar(&window, button, true, time);
            }
            PointerEventKind::Release { button, time, .. } => {
                self.click_title_bar(&window, button, false, time);
            }
            PointerEventKind::Axis { .. } => {}
        }
    }

    /// Does what the title bar of `window` asks for when `button` is
    /// `pressed` or let go on it.
    fn click_title_bar(&mut self, window: &Surface, button: u32, pressed: bool, time: u32) {
        let click = match button {
            BTN_LEFT => FrameClick::Normal,
            BTN_RIGHT => FrameClick::Alternate,
            _ => return,
        };
        let time = Duration::from_millis(time.into());
        let action = window.title_bar().click(click, pressed, time);
        let toplevel = &window.toplevel;
        match action {
            Some(FrameAction::Close) => {
                self.events
                    .push_back((window.id, WindowEvent::CloseRequested));
            }
            Some(FrameAction::Maximize) => toplevel.set_maximized(),
            Some(FrameAction::Minimize) => toplevel.set_minimized(),
            Some(FrameAction::Resize(edge)) => {
                if let (Some(press), Some(edge)) = (window.last_press(), edge_of(edge)) {
                    toplevel.resize(&press.seat, press.serial, edge);
                }
            }
            Some(FrameAction::ShowMenu(x, y)) => {
                if let Some(press) = window.last_press() {
                    toplevel.show_window_menu(&press.seat, press.serial, (x, y));
                }
            }
            Some(FrameAction::UnMaximize) => toplevel.unset_maximized(),
            // A move waits for the pointer to.
            _ => {}
        }
    }

    /// The open popup `popup` is.
    fn popup_of(&self, popup: &Popup) -> Option<Arc<PopupSurface>> {
        self.open_popups().find(|open| open.popup == *popup)
    }

    /// Takes `scale_factor` for the window drawing to `surface`.
    fn set_scale(&mut self, surface: &WlSurface, scale_factor: f64) {
        let Some(window) = self.window_of(surface) else {
            return;
        };
        {
            let mut status = window.status();
            if status.scale_factor == scale_factor {
                return;
            }
            status.scale_factor = scale_factor;
            status.redraw = true;
            status.waiting = false;
        }
        window.title_bar().set_scale(scale_factor);
        window.apply_size();
        self.events
            .push_back((window.id, WindowEvent::ScaleFactorChanged(scale_factor)));
    }

    /// Notes a press on `seat`, which a window's move or resize must name.
    fn note_press(&mut self, seat: &WlSeat, serial: u32) {
        let press = Press {
            seat: seat.clone(),
            serial,
        };
        self.last_used = Some(press.clone());
        *self.press.lock().unwrap_or_else(PoisonError::into_inner) = Some(press);
    }

    /// Adds the step `phase` of the finger `id`, at `position` on its
    /// window's surface or, without one, where it was.
    fn touched(&mut self, id: i32, phase: TouchPhase, position: Option<(f64, f64)>) {
        let Some(index) = self.fingers.iter().position(|finger| finger.id == id) else {
            return;
        };
        if let Some(position) = position
            && let Some(window) = self.window(self.fingers[index].window)
        {
            let position = moved_by(position, self.fingers[index].surface);
            self.fingers[index].position = physical(&window, position);
        }
        let finger = &self.fingers[index];
        self.events.push_back((
            finger.window,
            WindowEvent::Touched(Touch {
                id: u64::from(id.unsigned_abs()),
                phase,
                position: finger.position,
            }),
        ));
        if phase == TouchPhase::Ended {
            self.fingers.remove(index);
        }
    }
}

// ========================================================================
// Windows
// ========================================================================

impl WindowHandler for State {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, window: &xdg::Window) {
        if let Some(window) = self.window_of(window.wl_surface()) {
            self.events
                .push_back((window.id, WindowEvent::CloseRequested));
        }
    }

    fn configure(
        &mut self,
        _: &Connection,
        queue: &QueueHandle<Self>,
        window: &xdg::Window,
        configure: WindowConfigure,
        _: u32,
    ) {
        let Some(window) = self.window_of(window.wl_surface()) else {
            return;
        };
        let scale_factor = window.status().scale_factor;
        let drawing = Drawing {
            compositor: &self.compositor,
            queue,
            shm: &self.shm,
            subcompositor: self.subcompositor.as_ref(),
        };
        let (width, height) = configure.new_size;
        let (reshaped, height, bounds) = {
            let mut title_bar = window.title_bar();
            let reshaped = title_bar.follow(&window.toplevel, &configure, scale_factor, &drawing);
            let height = height.map(|height| title_bar.below(height.get()));
            let bounds = configure
                .suggested_bounds
                .map(|(width, height)| LogicalSize::new(width, title_bar.below(height)));
            (reshaped, height, bounds)
        };
        let resized = {
            let mut status = window.status();
            // Answered with a frame, whatever changed, and at once.
            status.redraw = true;
            status.waiting = false;
            status.tiled = configure.is_tiled();
            status.configure(
                (width.map(u32::from), height),
                bounds,
                configure.is_maximized(),
                configure.is_fullscreen(),
            )
        };
        if resized || reshaped {
            window.apply_size();
        }
        if resized {
            self.events.push_back((window.id, WindowEvent::Resized));
        }
    }
}

impl PopupHandler for State {
    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        popup: &Popup,
        config: PopupConfigure,
    ) {
        if let Some(popup) = self.popup_of(popup) {
            popup.configure(config.position, (config.width, config.height));
        }
    }

    fn done(&mut self, _: &Connection, _: &QueueHandle<Self>, popup: &Popup) {
        if let Some(popup) = self.popup_of(popup) {
            *popup.status() = PopupStatus::Closed;
            if let Some(window) = self.window(popup.owner) {
                window.status().redraw = true;
            }
        }
    }
}

impl CompositorHandler for State {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: &WlSurface,
        scale_factor: i32,
    ) {
        // Whole scales only matter where there are no fractional ones.
        if self
            .window_of(surface)
            .is_some_and(|window| window.fractional_scale.is_none())
        {
            self.set_scale(surface, f64::from(scale_factor));
        }
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: Transform,
    ) {
    }

    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &WlSurface, _: u32) {
        if let Some(window) = self.window_of(surface) {
            window.status().waiting = false;
        }
    }

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: &WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: &WlOutput,
    ) {
    }
}

// ========================================================================
// Seats
// ========================================================================

impl SeatHandler for State {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }

    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlSeat) {}

    fn new_capability(
        &mut self,
        _: &Connection,
        queue: &QueueHandle<Self>,
        seat: WlSeat,
        capability: Capability,
    ) {
        match capability {
            Capability::Keyboard if self.keyboard.is_none() => {
                self.keyboard = Some(seat.get_keyboard(queue, seat.clone()));
                self.text_input = self
                    .text_inputs
                    .as_ref()
                    .map(|manager| TextInput::new(manager, &seat, queue));
            }
            Capability::Pointer if self.pointer.is_none() => {
                self.drag_target = self
                    .data_devices
                    .as_ref()
                    .map(|devices| devices.get_data_device(queue, &seat));
                let surface = self.compositor.create_surface(queue);
                let pointer = self.seats.get_pointer_with_theme(
                    queue,
                    &seat,
                    self.shm.wl_shm(),
                    surface,
                    ThemeSpec::System,
                );
                match pointer {
                    Ok(pointer) => {
                        self.pinches = self.pointer_gestures.as_ref().map(|gestures| {
                            gestures.get_pinch_gesture(pointer.pointer(), queue, GlobalData)
                        });
                        self.pointer = Some(PointerOver {
                            bar_cursor: None,
                            cursor: None,
                            pointer,
                            window: None,
                        });
                    }
                    Err(error) => log::warn!("the pointer was not taken: {error}"),
                }
            }
            Capability::Touch if self.touch.is_none() => {
                self.touch = self
                    .seats
                    .get_touch(queue, &seat)
                    .inspect_err(|error| log::warn!("touch was not taken: {error}"))
                    .ok();
            }
            _ => {}
        }
    }

    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: WlSeat,
        capability: Capability,
    ) {
        match capability {
            Capability::Keyboard => {
                if let Some(keyboard) = self.keyboard.take() {
                    keyboard.release();
                    self.keys.leave();
                }
                if let Some(text_input) = self.text_input.take() {
                    text_input.destroy();
                }
            }
            Capability::Pointer => {
                self.pinch = None;
                if let Some(pinches) = self.pinches.take() {
                    pinches.destroy();
                }
                if let Some(over) = self.pointer.take() {
                    over.pointer.pointer().release();
                }
                self.drag_target = None;
                self.drag = None;
            }
            Capability::Touch => {
                if let Some(touch) = self.touch.take() {
                    touch.release();
                    self.fingers.clear();
                }
            }
            _ => {}
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlSeat) {}
}

impl PointerHandler for State {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        pointer: &WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            let Some((window, surface)) = self.target_of(&event.surface) else {
                self.point_at_title_bar(pointer, event);
                continue;
            };
            let position = moved_by(event.position, surface);
            let moved = WindowEvent::PointerMoved(physical(&window, position));
            let told = match event.kind {
                PointerEventKind::Enter { .. } => {
                    if let Some(over) = &mut self.pointer {
                        // The compositor forgets the shape between windows.
                        over.bar_cursor = None;
                        over.cursor = None;
                        over.window = Some(window.id);
                    }
                    moved
                }
                PointerEventKind::Leave { .. } => {
                    if let Some(over) = &mut self.pointer {
                        over.window = None;
                    }
                    WindowEvent::PointerLeft
                }
                PointerEventKind::Motion { .. } => moved,
                PointerEventKind::Press { button, serial, .. } => {
                    if let Some(data) = pointer.data::<PointerData>() {
                        self.note_press(data.seat(), serial);
                    }
                    WindowEvent::PointerButton(button_of(button), true)
                }
                PointerEventKind::Release { button, .. } => {
                    WindowEvent::PointerButton(button_of(button), false)
                }
                PointerEventKind::Axis {
                    horizontal,
                    vertical,
                    ..
                } => {
                    // A wheel tells both its notches and pixels.
                    let notches = (horizontal.discrete, vertical.discrete);
                    let delta = match notches {
                        (0, 0) => {
                            let by = physical(&window, (-horizontal.absolute, -vertical.absolute));
                            if by.x == 0.0 && by.y == 0.0 {
                                continue;
                            }
                            WheelDelta::Pixels(by.x, by.y)
                        }
                        (across, down) => WheelDelta::Lines(-across as f32, -down as f32),
                    };
                    WindowEvent::Wheel(delta)
                }
            };
            self.events.push_back((window.id, told));
        }
    }
}

impl TouchHandler for State {
    fn down(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        touch: &WlTouch,
        serial: u32,
        _: u32,
        surface: WlSurface,
        id: i32,
        position: (f64, f64),
    ) {
        let Some((window, surface)) = self.target_of(&surface) else {
            return;
        };
        if let Some(data) = touch.data::<TouchData>() {
            self.note_press(data.seat(), serial);
        }
        self.fingers.push(Finger {
            id,
            position: physical(&window, moved_by(position, surface)),
            surface,
            window: window.id,
        });
        self.touched(id, TouchPhase::Started, None);
    }

    fn up(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlTouch, _: u32, _: u32, id: i32) {
        self.touched(id, TouchPhase::Ended, None);
    }

    fn motion(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlTouch,
        _: u32,
        id: i32,
        position: (f64, f64),
    ) {
        self.touched(id, TouchPhase::Moved, Some(position));
    }

    fn shape(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlTouch,
        _: i32,
        _: f64,
        _: f64,
    ) {
    }

    fn orientation(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlTouch, _: i32, _: f64) {}

    fn cancel(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlTouch) {
        let ids: Vec<i32> = self.fingers.iter().map(|finger| finger.id).collect();
        for id in ids {
            self.touched(id, TouchPhase::Cancelled, None);
        }
        self.fingers.clear();
    }
}

impl Dispatch<WlKeyboard, WlSeat> for State {
    fn event(
        state: &mut Self,
        _: &WlKeyboard,
        event: wl_keyboard::Event,
        seat: &WlSeat,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_keyboard::Event::Enter { surface, .. } => {
                if let Some(window) = state.window_of(&surface) {
                    window.status().focused = true;
                    state.keys.focus = Some(window.id);
                    state
                        .events
                        .push_back((window.id, WindowEvent::Focused(true)));
                }
            }
            wl_keyboard::Event::Key {
                key,
                serial,
                state: WEnum::Value(moved),
                ..
            } => {
                let told = match moved {
                    KeyState::Pressed => {
                        state.last_used = Some(Press {
                            seat: seat.clone(),
                            serial,
                        });
                        state.keys.press(key, Instant::now())
                    }
                    _ => state.keys.release(key),
                };
                if let Some(id) = state.keys.focus {
                    state.events.push_back((id, WindowEvent::Key(told)));
                }
            }
            wl_keyboard::Event::Keymap {
                fd,
                format: WEnum::Value(KeymapFormat::XkbV1),
                size,
            } => {
                let taken =
                    read_keymap(fd, size).and_then(|keymap| state.keys.read_keymap(&keymap));
                if let Err(error) = taken {
                    log::error!("the keyboard types nothing, its layout is unreadable: {error}");
                }
            }
            wl_keyboard::Event::Leave { .. } => {
                if let Some(id) = state.keys.focus {
                    if let Some(window) = state.window(id) {
                        window.status().focused = false;
                    }
                    state.events.push_back((id, WindowEvent::Focused(false)));
                }
                state.keys.leave();
            }
            wl_keyboard::Event::Modifiers {
                group,
                mods_depressed,
                mods_latched,
                mods_locked,
                ..
            } => {
                let held =
                    state
                        .keys
                        .set_modifiers(mods_depressed, mods_latched, mods_locked, group);
                if let Some(id) = state.keys.focus {
                    state
                        .events
                        .push_back((id, WindowEvent::ModifiersChanged(held)));
                }
            }
            wl_keyboard::Event::RepeatInfo { delay, rate } => state.keys.set_repeat(rate, delay),
            _ => {}
        }
    }
}

// ========================================================================
// Scales
// ========================================================================

impl Dispatch<WpFractionalScaleV1, WlSurface> for State {
    fn event(
        state: &mut Self,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        surface: &WlSurface,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event {
            state.set_scale(surface, f64::from(scale) / SCALE_UNIT);
        }
    }
}

impl Dispatch<WpFractionalScaleManagerV1, GlobalData> for State {
    fn event(
        _: &mut Self,
        _: &WpFractionalScaleManagerV1,
        _: wp_fractional_scale_manager_v1::Event,
        _: &GlobalData,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WpViewporter, GlobalData> for State {
    fn event(
        _: &mut Self,
        _: &WpViewporter,
        _: wp_viewporter::Event,
        _: &GlobalData,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WpViewport, GlobalData> for State {
    fn event(
        _: &mut Self,
        _: &WpViewport,
        _: wp_viewport::Event,
        _: &GlobalData,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

// ========================================================================
// Dialogs and the screen kept awake
// ========================================================================

impl Dispatch<XdgWmDialogV1, GlobalData> for State {
    fn event(
        _: &mut Self,
        _: &XdgWmDialogV1,
        _: xdg_wm_dialog_v1::Event,
        _: &GlobalData,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<XdgDialogV1, GlobalData> for State {
    fn event(
        _: &mut Self,
        _: &XdgDialogV1,
        _: xdg_dialog_v1::Event,
        _: &GlobalData,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpIdleInhibitManagerV1, GlobalData> for State {
    fn event(
        _: &mut Self,
        _: &ZwpIdleInhibitManagerV1,
        _: zwp_idle_inhibit_manager_v1::Event,
        _: &GlobalData,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpIdleInhibitorV1, GlobalData> for State {
    fn event(
        _: &mut Self,
        _: &ZwpIdleInhibitorV1,
        _: zwp_idle_inhibitor_v1::Event,
        _: &GlobalData,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

// ========================================================================
// Globals
// ========================================================================

impl OutputHandler for State {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }

    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}

    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}

    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: WlOutput) {}
}

impl ProvidesRegistryState for State {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }

    registry_handlers![OutputState, SeatState];
}

impl ShmHandler for State {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

delegate_compositor!(State);
delegate_output!(State);
delegate_pointer!(State);
delegate_registry!(State);
delegate_seat!(State);
delegate_shm!(State);
delegate_subcompositor!(State);
delegate_touch!(State);
delegate_xdg_shell!(State);
delegate_xdg_popup!(State);
delegate_xdg_window!(State);

// ========================================================================
// Functions
// ========================================================================

/// `position` on the surface of `window`, or a distance there, in the pixels
/// the window is drawn with.
pub(super) fn physical(window: &Surface, position: (f64, f64)) -> PhysicalPosition<f64> {
    LogicalPosition::<f64>::from(position).to_physical(window.status().scale_factor)
}

/// `position` on a surface that is at `surface` in its window, there.
pub(super) fn moved_by(position: (f64, f64), surface: LogicalPosition<i32>) -> (f64, f64) {
    (
        position.0 + f64::from(surface.x),
        position.1 + f64::from(surface.y),
    )
}

/// `edge` as a resize names it.
fn edge_of(edge: csd_frame::ResizeEdge) -> Option<ResizeEdge> {
    match edge {
        csd_frame::ResizeEdge::Bottom => Some(ResizeEdge::Bottom),
        csd_frame::ResizeEdge::BottomLeft => Some(ResizeEdge::BottomLeft),
        csd_frame::ResizeEdge::BottomRight => Some(ResizeEdge::BottomRight),
        csd_frame::ResizeEdge::Left => Some(ResizeEdge::Left),
        csd_frame::ResizeEdge::Right => Some(ResizeEdge::Right),
        csd_frame::ResizeEdge::Top => Some(ResizeEdge::Top),
        csd_frame::ResizeEdge::TopLeft => Some(ResizeEdge::TopLeft),
        csd_frame::ResizeEdge::TopRight => Some(ResizeEdge::TopRight),
        _ => None,
    }
}

/// The button of the kernel's `code`.
fn button_of(code: u32) -> PointerButton {
    match code {
        BTN_BACK | BTN_SIDE => PointerButton::Back,
        BTN_EXTRA | BTN_FORWARD => PointerButton::Forward,
        BTN_LEFT => PointerButton::Left,
        BTN_MIDDLE => PointerButton::Middle,
        BTN_RIGHT => PointerButton::Right,
        other => PointerButton::Other(u16::try_from(other.wrapping_sub(FIRST_BUTTON)).unwrap_or(0)),
    }
}

/// The keymap of `size` bytes in `file`, without the zero that ends it. Read
/// from its start by offset, as the compositor may share one file, and its
/// place in it, among all its clients.
fn read_keymap(file: OwnedFd, size: u32) -> Result<Vec<u8>, SystemError> {
    let mut keymap = vec![0; size as usize];
    File::from(file).read_exact_at(&mut keymap, 0)?;
    if keymap.last() == Some(&0) {
        keymap.pop();
    }
    Ok(keymap)
}
