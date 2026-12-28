//! The window runtime: runs the event loop, opens the window and its GPU
//! surface, turns window-system events and [`Waker`] messages into
//! [`Application`] calls (each guarded against panics), follows the user's
//! appearance settings and each window's place on the desktop, and sleeps
//! until the next event or deadline.

use std::mem;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use accesskit::TreeUpdate;
use wgpu::{Surface, TextureViewDescriptor};

use super::super::app::access::{AccessTree, access_action};
use super::super::app::application::{AppContext, Application, OpenView};
use super::super::app::context::{DragOut, Requests, WindowAction, WindowState};
use super::super::app::frame::Frame;
use super::super::app::hang::HangPhase;
#[cfg(target_os = "macos")]
use super::super::app::menu_bar::{self, BarEntry, BarMenu};
use super::super::app::popup_places::PopupPlaces;
use super::super::app::window::{
    Position, ShowPolicy, Size, WindowGeometry, WindowOptions, displays, icon_pixels,
};
use super::super::base::appearance::{Appearance, ColorScheme};
use super::super::base::cursor::CursorIcon;
use super::super::base::geometry::Point;
use super::super::base::key::KeyScheme;
use super::super::input::click::follow_desktop_double_click;
use super::super::input::event::{Input, InputReader};
#[cfg(target_os = "macos")]
use super::super::input::window_keys::bar_key;
use super::super::platform::appearance;
use super::super::platform::awake::Awake;
use super::super::platform::clipboard::SystemClipboard;
use super::super::platform::compositor;
use super::super::platform::error::Error;
use super::super::platform::focus;
use super::super::platform::schedule::{RedrawSchedule, earliest};
#[cfg(not(target_os = "macos"))]
use super::super::platform::session;
use super::super::platform::waker::{UserEvent, Waker};
use super::super::platform::window_group;
use super::super::platform::window_id::WindowId;
use super::super::render::app_fonts;
use super::super::render::font::{CellMetrics, Font, UiFont};
use super::super::render::gpu::GpuContext;
use super::super::render::surface::WindowSurface;
use super::super::render::{Fonts, FrameTarget, Renderer, ShapingFont};
use super::super::widgets::drag::draw_drag_label;
use super::super::window::{
    self, AccessAdapter, AccessRequest, ActiveLoop, DisplayHandle, EventLoop, LogicalPosition,
    LoopHandler, Parent, PhysicalPosition, PhysicalSize, Proxy, RawEvent, SizeLimits, TouchPhase,
    Window, WindowEvent,
};
use super::drag_label::{ShownLabel, label_around};
use super::guard::{PanicRate, survive};
use super::popups::PopupWindows;
use super::restart::{Place, Restart};
use super::watchdog::{self, Beat, Busy};

// ========================================================================
// Constants
// ========================================================================

/// The room a drag's label is laid out in, more than any takes.
const LABEL_ROOM: (u32, u32) = (4096, 4096);

/// How many times one frame is drawn to find where its popups go: more than
/// any nest of submenus is deep.
const MAX_POPUP_TRIES: usize = 8;

// ========================================================================
// Data Structures
// ========================================================================

/// The event loop's handler: the app, its windows, and the first error
/// that stopped it.
struct Runtime<A: Application> {
    /// The app being run.
    app: A,
    /// Keeps the screen awake while a window asks for it.
    awake: Awake,
    /// The user's appearance settings, as last read.
    appearance: Appearance,
    /// The clipboard lent to every callback.
    clipboard: SystemClipboard,
    /// The error that ended the event loop early, returned by [`run`].
    error: Option<Error>,
    /// How to open the first window, until it is open.
    first: Option<WindowOptions>,
    /// What the main thread marks its callbacks in, for the watchdog to
    /// find one that hangs; `None` when the app watches nothing.
    beat: Option<Arc<Beat>>,
    /// Which keyboard conventions widgets follow, as the app chose.
    key_scheme: KeyScheme,
    /// The menus the system's menu bar shows.
    #[cfg(target_os = "macos")]
    menus: Vec<BarMenu>,
    /// The app's recent panics.
    panics: PanicRate,
    /// The event loop's inbox, which the accessibility adapters post to.
    proxy: Proxy<UserEvent<A::Message>>,
    /// The app's reduced-motion override: `None` to follow the user's
    /// settings.
    reduced_motion: Option<bool>,
    /// What a restart by a development watcher finds, if one runs the app.
    restart: Option<Restart>,
    /// The redraws the app asked for at a later time.
    schedule: RedrawSchedule,
    /// The GPU and fonts every window shares, made with the first window.
    shared: Option<Shared>,
    /// The event loop's inbox, cloned out to the app.
    waker: Waker<A::Message>,
    /// The open windows, in the order opened.
    windows: Vec<OpenWindow>,
}

/// What every window draws with.
struct Shared {
    /// The installed fonts and rasterized glyphs, also lent to frames to
    /// measure paragraphs.
    fonts: Arc<Mutex<Fonts>>,
    /// The GPU.
    gpu: GpuContext,
}

/// A window the runtime has opened, with its surface.
struct OpenWindow {
    /// The window's accessibility adapter.
    access: AccessAdapter,
    /// Whether an assistive technology listens, so trees are sent.
    access_active: bool,
    /// The last tree sent, so an unchanged one is not sent again.
    access_sent: Option<TreeUpdate>,
    /// The accessibility tree of the last frame, for actions on it.
    access_tree: AccessTree,
    /// Whether the window takes the keyboard as it is first shown.
    active: bool,
    /// The radius misty rounds the window's corners by itself, in logical
    /// pixels, or `None` for square corners or a system that rounds them.
    corner_radius: Option<u16>,
    /// The label of a drag out of the window, until the drag ended.
    drag_label: Option<ShownLabel>,
    /// The font the window draws text in.
    font: Font,
    /// The font the window draws proportional text in.
    ui_font: UiFont,
    /// Whether the window has no system frame.
    frameless: bool,
    /// The window's identity, as the app knows it.
    id: WindowId,
    /// The pointer shape shown over the window, set again only when the
    /// app's answer changes.
    cursor: CursorIcon,
    /// Reads the window's events into inputs.
    input: InputReader,
    /// Whether the screen stays awake for the window.
    keeps_awake: bool,
    /// The sizes the user may give the window.
    limits: SizeLimits,
    /// Whether the window is maximized, read again after each resize.
    maximized: bool,
    /// Where the window was last while not maximized, where the window
    /// system says.
    normal_position: Option<PhysicalPosition<i32>>,
    /// The window's inner size when last not maximized.
    normal_size: PhysicalSize<u32>,
    /// The size of a cell in `font` at the window's scale factor.
    metrics: CellMetrics,
    /// The window it belongs to, which closes it too.
    parent: Option<Parent>,
    /// The popups outside the window, closed before it.
    popups: PopupWindows,
    /// The window's pipelines.
    renderer: Renderer,
    /// Whether the window has been made visible.
    shown: bool,
    /// The GPU surface the window is drawn to. Declared before `window`
    /// so it is dropped first.
    surface: WindowSurface,
    /// The bytes of pictures the window keeps on the GPU, asked for when it
    /// opened, given its renderer again when the GPU is.
    texture_budget: usize,
    /// The window's title, which names its accessibility tree (the
    /// window system cannot give it back on X11 and Wayland).
    title: String,
    /// The window itself.
    window: Arc<Window>,
}

/// What the runtime does after a callback, worked out from what the app
/// asked for and which windows are open.
#[derive(Debug, Default, PartialEq)]
struct Settlement {
    /// The open windows to close, each once.
    close: Vec<WindowId>,
    /// Whether to end the event loop.
    exit: bool,
    /// The windows to redraw, each once, none of them closing.
    redraw: Vec<WindowId>,
}

/// What an event says of a user at a window that a modal one blocks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Attempt {
    /// Nothing, or the end of what began before: the window hears it.
    Harmless,
    /// They only pass by: the window does not hear it.
    Passing,
    /// They turned to the window, which hears it and the modal one is to
    /// have the keyboard instead.
    Turning,
    /// They try to use it: the modal one is shown to them instead.
    Using,
}

// ========================================================================
// Runtime Implementations
// ========================================================================

impl<A: Application> Runtime<A> {
    /// Gives `window`, opened with `options`, its surface and pipelines,
    /// then lets the app initialize it.
    fn set_up_window(
        &mut self,
        event_loop: ActiveLoop<'_>,
        window: Arc<Window>,
        options: &WindowOptions,
    ) -> Result<(), Error> {
        // A GPU lost with no window open to open it again on is opened anew
        // here, the fonts kept.
        let (shared, surface) = match self.shared.take() {
            Some(shared) if shared.gpu.is_lost() => {
                let display = event_loop.display();
                let (gpu, surface) = self.open_gpu(display, Arc::clone(&window))?;
                (Shared { gpu, ..shared }, surface)
            }
            Some(shared) => match shared.gpu.create_surface(Arc::clone(&window)) {
                Ok(surface) => (shared, surface),
                Err(error) => {
                    self.shared = Some(shared);
                    return Err(error);
                }
            },
            None => {
                let display = event_loop.display();
                let (gpu, surface) = self.open_gpu(display, Arc::clone(&window))?;
                let fonts = Arc::new(Mutex::new(Fonts::new()));
                (Shared { fonts, gpu }, surface)
            }
        };
        let shared = self.shared.insert(shared);
        let size = window.inner_size();
        let maximized = window.is_maximized();
        let normal_size = match maximized {
            true => options
                .size()
                .to_logical()
                .to_physical(window.scale_factor()),
            false => size,
        };
        // Windows and macOS say light or dark through the window; the system's
        // settings, where they were read, say it first.
        if self.appearance.color_scheme.is_none() {
            self.appearance.color_scheme = window.color_scheme().map(scheme_of);
        }
        window.set_scheme(title_bar_scheme(self.appearance));
        let surface = WindowSurface::new(
            &shared.gpu,
            surface,
            size.width,
            size.height,
            options.transparent(),
        )?;
        let mut renderer = Renderer::new(&shared.gpu, surface.format());
        renderer.set_texture_budget(options.texture_budget());
        let font = options.font().clone();
        let ui_font = options.ui_font().clone();
        app_fonts::set_ui_family(ui_font.family());
        app_fonts::set_ui_tabular(ui_font.is_tabular());
        let metrics = lock(&shared.fonts).measure_cell(&font, window.scale_factor());
        let id = WindowId(window.id());
        // Made while the window is still hidden, as AccessKit requires.
        let access = AccessAdapter::new(event_loop, &window, &self.proxy);
        if !options.is_active() {
            focus::decline_first_focus(&window);
        }
        window_group::join(&window);
        let shown = match options.show() {
            ShowPolicy::AfterFirstFrame => false,
            ShowPolicy::Immediately => {
                show(&window, options.is_active());
                true
            }
        };
        window.request_redraw();
        self.windows.push(OpenWindow {
            access,
            access_active: false,
            access_sent: None,
            access_tree: AccessTree::default(),
            active: options.is_active(),
            // Corners cut out without a compositor would show black.
            corner_radius: options
                .drawn_corner_radius()
                .filter(|_| compositor::composites(&window)),
            font,
            ui_font,
            frameless: options.is_frameless(),
            id,
            cursor: CursorIcon::Default,
            input: InputReader::default(),
            keeps_awake: false,
            limits: options.limits(),
            maximized,
            metrics,
            normal_position: window.outer_position(),
            normal_size,
            parent: options.parent(),
            drag_label: None,
            popups: PopupWindows::default(),
            renderer,
            shown,
            surface,
            texture_budget: options.texture_budget(),
            title: options.title().to_owned(),
            window,
        });
        self.call_app(event_loop, |app, cx| app.init(cx, id));
        Ok(())
    }

    /// The GPU opened for `window`, with its surface, waking the loop when
    /// the device is lost so [`Runtime::recover_gpu`] opens it again.
    fn open_gpu(
        &self,
        display: DisplayHandle,
        window: Arc<Window>,
    ) -> Result<(GpuContext, Surface<'static>), Error> {
        let (gpu, surface) = GpuContext::new(display, window)?;
        let waker = self.waker.clone();
        gpu.on_lost(move || waker.wake());
        Ok((gpu, surface))
    }

    /// Opens the GPU again after it was lost, gives every window a new
    /// surface and pipelines on it, redraws them, and tells the app. When
    /// it cannot be opened yet, the next event tries again.
    fn recover_gpu(&mut self, event_loop: ActiveLoop<'_>) {
        let Some(first) = self.windows.first() else {
            return;
        };
        let display = event_loop.display();
        let (gpu, surface) = match self.open_gpu(display, Arc::clone(&first.window)) {
            Ok(opened) => opened,
            Err(error) => {
                log::error!("could not open the GPU again: {error}");
                return;
            }
        };
        let mut first_surface = Some(surface);
        for open in &mut self.windows {
            let surface = match first_surface.take() {
                Some(surface) => Ok(surface),
                None => gpu.create_surface(Arc::clone(&open.window)),
            };
            // Drawn with the lost GPU; the next frame opens them again.
            open.drag_label = None;
            open.popups.close();
            let size = open.window.inner_size();
            let transparent = open.surface.is_blending();
            let surface = surface.and_then(|surface| {
                WindowSurface::new(&gpu, surface, size.width, size.height, transparent)
            });
            match surface {
                Ok(surface) => {
                    open.renderer = Renderer::new(&gpu, surface.format());
                    open.renderer.set_texture_budget(open.texture_budget);
                    open.surface = surface;
                }
                Err(error) => log::error!("could not draw a window on the new GPU: {error}"),
            }
            open.window.request_redraw();
        }
        if let Some(shared) = &mut self.shared {
            shared.gpu = gpu;
        }
        self.call_app(event_loop, |app, cx| app.gpu_reset(cx));
    }

    /// Runs `call` on the app with a fresh context, then carries out what
    /// the app asked for. A panic in `call` is reported to the app and the
    /// result is `None`.
    fn call_app<R>(
        &mut self,
        event_loop: ActiveLoop<'_>,
        call: impl FnOnce(&mut A, &mut AppContext<'_, A::Message>) -> R,
    ) -> Option<R> {
        let windows = self
            .windows
            .iter()
            .map(|open| OpenView {
                access: &open.access_tree,
                size: open.surface.size(),
                geometry: open.geometry(),
                id: open.id,
                state: WindowState {
                    drag_limits: event_loop.drags_out().then(|| open.surface.size()),
                    key_scheme: self.key_scheme,
                    ..open.state()
                },
                #[cfg(any(feature = "dialogs", feature = "print"))]
                window: Some(Arc::clone(&open.window)),
            })
            .collect();
        let mut cx = AppContext::new(
            &self.waker,
            Some(event_loop),
            windows,
            &mut self.clipboard,
            self.appearance,
            self.reduced_motion,
            self.shared.as_ref().map(|shared| shared.gpu.lend()),
        );
        let app = &mut self.app;
        let result = survive(&mut self.panics, || call(app, &mut cx));
        let value = match result {
            Ok(value) => Some(value),
            Err(why) => {
                self.app.on_panic(&mut cx, &why);
                None
            }
        };
        let requests = cx.into_requests();
        self.apply_requests(event_loop, requests);
        value
    }

    /// Carries out what the app asked for: sets up the windows it opened,
    /// closes those it closed, and redraws and schedules the rest.
    fn apply_requests(&mut self, event_loop: ActiveLoop<'_>, requests: Requests) {
        let Requests {
            actions,
            closed,
            exit,
            // Always empty: only a headless test mints windows.
            minted: _,
            mints: _,
            opened,
            redraws,
            reduced_motion,
            scheduled,
        } = requests;
        if let Some(reduced_motion) = reduced_motion.filter(|asked| *asked != self.reduced_motion) {
            self.reduced_motion = reduced_motion;
            for open in &self.windows {
                open.window.request_redraw();
            }
        }
        for new in opened {
            if let Err(error) = self.set_up_window(event_loop, new.window, &new.options) {
                log::error!("could not draw to a new window, so it was closed: {error}");
            }
        }
        let open: Vec<WindowId> = self.windows.iter().map(|open| open.id).collect();
        let settlement = settle(
            &open,
            &with_children(&self.family(), &closed),
            &redraws,
            exit,
            self.app.exit_when_last_window_closes(),
        );
        for id in &settlement.close {
            self.windows.retain(|open| open.id != *id);
            self.schedule.forget(*id);
        }
        for (window, at) in scheduled {
            if self.find(window).is_some() {
                self.schedule.add(window, at);
            }
        }
        for id in settlement.redraw {
            if let Some(open) = self.find(id) {
                open.window.request_redraw();
            }
        }
        let resized: Vec<WindowId> = actions
            .iter()
            .filter(|(_, action)| matches!(action, WindowAction::SetSize(_)))
            .map(|(id, _)| *id)
            .collect();
        for (id, action) in actions {
            let Some(open) = self.windows.iter_mut().find(|open| open.id == id) else {
                continue;
            };
            match (action, &self.shared) {
                (WindowAction::SetFont(font), Some(shared)) => {
                    let scale_factor = open.window.scale_factor();
                    open.metrics = lock(&shared.fonts).measure_cell(&font, scale_factor);
                    open.font = font;
                }
                (WindowAction::SetUiFont(ui_font), _) => {
                    app_fonts::set_ui_family(ui_font.family());
                    app_fonts::set_ui_tabular(ui_font.is_tabular());
                    open.ui_font = ui_font;
                }
                (WindowAction::SetTransparent(transparent), Some(shared)) => {
                    // Corners misty rounds itself need the desktop behind them.
                    let transparent = transparent || open.corner_radius.is_some();
                    open.window.set_transparent(transparent);
                    open.surface.set_transparent(&shared.gpu, transparent);
                    open.window.request_redraw();
                }
                (WindowAction::SetTitle(title), _) => {
                    open.window.set_title(&title);
                    open.title = title;
                }
                (WindowAction::DragOut(drag), Some(shared)) => {
                    open.drag_out(event_loop, shared, &drag);
                }
                (action, _) => open.carry_out(action),
            }
        }
        for id in resized {
            // Winit gives some windows their size at once, with no event.
            let is_behind = self.find(id).is_some_and(|open| {
                let size = open.window.inner_size();
                open.surface.size() != (size.width, size.height)
            });
            if is_behind {
                self.follow_resize(event_loop, id, &WindowEvent::Resized);
            }
        }
        self.show_cursors();
        self.awake
            .keep(self.windows.iter().any(|open| open.keeps_awake));
        if settlement.exit {
            event_loop.exit();
        }
    }

    /// The open windows that belong to others, the last opened first, each
    /// with what it belongs to.
    fn family(&self) -> Vec<(WindowId, Parent)> {
        let windows = self.windows.iter().rev();
        windows
            .filter_map(|open| Some((open.id, open.parent?)))
            .collect()
    }

    /// Whether window `id` is blocked by a modal one, which keeps it from
    /// `event`. The user is turned to the modal one where they try to use
    /// the window.
    fn holds_back(&self, id: WindowId, event: &WindowEvent) -> bool {
        let attempt = attempt_of(event);
        if attempt == Attempt::Harmless {
            return false;
        }
        let Some(modal) = blocker(&self.family(), id).and_then(|id| self.find(id)) else {
            return false;
        };
        if attempt != Attempt::Passing {
            modal.window.focus();
        }
        attempt != Attempt::Turning
    }

    /// An empty frame of window `id` as it is now; `None` once it closed.
    fn new_frame(&self, event_loop: ActiveLoop<'_>, id: WindowId) -> Option<Frame> {
        let open = self.find(id)?;
        let shared = self.shared.as_ref()?;
        let scale_factor = open.window.scale_factor();
        let mut frame = open.frame_of(shared, open.surface.size());
        frame.set_frameless(open.frameless);
        frame.set_maximized(open.maximized);
        frame.set_resizable(open.limits.resizable);
        // Rounded only while its edges float on the desktop, and only where
        // the surface shows what is behind it.
        if let Some(radius) = open
            .corner_radius
            .filter(|_| !open.maximized && open.surface.is_blending())
        {
            frame.set_corner_radius((f32::from(radius) * scale_factor as f32).round());
        }
        frame.set_reduced_motion(self.reduced_motion());
        if event_loop.opens_popups() && open.window.takes_popups() {
            frame.popup_places = PopupPlaces::new(open.popups.places()).into();
        }
        Some(frame)
    }

    /// Has the app build a frame of window `id` and presents it, showing
    /// the window after its first frame if it is still hidden. A frame
    /// whose `render` panicked is not presented.
    fn draw_frame(&mut self, event_loop: ActiveLoop<'_>, id: WindowId) {
        let mut tries = 0;
        let mut frame = loop {
            let Some(mut frame) = self.new_frame(event_loop, id) else {
                return;
            };
            let app = &mut self.app;
            if let Err(why) = survive(&mut self.panics, || app.render(id, &mut frame)) {
                self.call_app(event_loop, |app, cx| app.on_panic(cx, &why));
                return;
            }
            let Some(shared) = &self.shared else {
                return;
            };
            let Some(open) = self.windows.iter_mut().find(|open| open.id == id) else {
                return;
            };
            let places = frame.popup_places.take();
            let opened = open
                .popups
                .follow(event_loop, &shared.gpu, &open.window, places);
            tries += 1;
            // Drawn again where the popups that opened are.
            if !opened || tries == MAX_POPUP_TRIES {
                break frame;
            }
        };
        let Some(shared) = &mut self.shared else {
            return;
        };
        let Some(open) = self.windows.iter_mut().find(|open| open.id == id) else {
            return;
        };
        open.send_access_tree(mem::take(&mut frame.access));
        let Some(texture) = open.surface.acquire_texture(&shared.gpu) else {
            // macOS lets nothing be drawn on a window it does not show.
            open.show_first();
            return;
        };
        let view = texture
            .texture
            .create_view(&TextureViewDescriptor::default());
        let font = ShapingFont {
            family: open.font.family(),
            ligatures: open.font.has_ligatures(),
            metrics: open.metrics,
            size: open.font.physical_size(open.window.scale_factor()),
            weights: open.font.weights(),
        };
        let target = FrameTarget {
            clear: open.surface.clear_color(frame.clear_color),
            corner_radius: frame.corner_radius(),
            layers: [&frame.draw, &frame.overlay],
            size: open.surface.size(),
            view: &view,
        };
        open.renderer
            .render(&shared.gpu, &mut lock(&shared.fonts), &font, target);
        open.window.pre_present_notify();
        shared.gpu.queue.present(texture);
        open.popups.draw(
            &shared.gpu,
            &mut open.renderer,
            &mut lock(&shared.fonts),
            &font,
            &frame.overlay,
            frame.bounds(),
        );
        open.drag_label.take_if(|label| label.is_over());
        if let Some(label) = &mut open.drag_label {
            label.draw(
                &shared.gpu,
                &mut open.renderer,
                &mut lock(&shared.fonts),
                &font,
            );
        }
        // Some window systems drop what was presented while the window was
        // unmapped, so it is drawn once more now that it is on screen.
        open.show_first();
        // What is under a still pointer may have moved.
        self.show_cursors();
    }

    /// Shows over each window the pointer is over the shape the app gives
    /// for where it is, setting it only when it changed. An app that
    /// panics answering keeps the shape shown.
    fn show_cursors(&mut self) {
        for open in &mut self.windows {
            let Some(point) = open.input.pointer() else {
                continue;
            };
            let app = &self.app;
            let Ok(icon) = survive(&mut self.panics, || app.cursor_at(open.id, point)) else {
                continue;
            };
            if icon != open.cursor {
                open.cursor = icon;
                open.window.set_cursor(cursor_shape(icon));
            }
        }
    }

    /// Follows the resize or scale change of window `id`, and tells the app.
    fn follow_resize(&mut self, event_loop: ActiveLoop<'_>, id: WindowId, event: &WindowEvent) {
        self.follow_window_size(id, event);
        if let Some(open) = self.find(id) {
            let scale_factor = open.window.scale_factor();
            let size = open.window.inner_size().to_logical::<u32>(scale_factor);
            let size = Size::new(size.width, size.height);
            self.call_app(event_loop, |app, cx| {
                app.resized(cx, id, size, scale_factor)
            });
        }
    }

    /// Keeps the surface and cell metrics of window `id` in step with its
    /// resize or scale change.
    fn follow_window_size(&mut self, id: WindowId, event: &WindowEvent) {
        let Some(shared) = &mut self.shared else {
            return;
        };
        let Some(open) = self.windows.iter_mut().find(|open| open.id == id) else {
            return;
        };
        if let WindowEvent::ScaleFactorChanged(scale_factor) = event {
            open.metrics = lock(&shared.fonts).measure_cell(&open.font, *scale_factor);
        }
        // A scale change may or may not be followed by a resize, so both
        // read the size the window has now.
        open.maximized = open.window.is_maximized();
        let size = open.window.inner_size();
        if !open.maximized {
            open.normal_size = size;
        }
        open.surface.resize(&shared.gpu, size.width, size.height);
        open.window.request_redraw();
    }

    /// Acts on what an assistive technology asked of a window: start
    /// sending it trees (the whole tree with the next frame), stop, or
    /// pass a click or focus request on to the app.
    fn follow_access(&mut self, event_loop: ActiveLoop<'_>, id: WindowId, request: AccessRequest) {
        let Some(open) = self.windows.iter_mut().find(|open| open.id == id) else {
            return;
        };
        let action = match request {
            AccessRequest::Deactivated => {
                open.access_active = false;
                None
            }
            AccessRequest::Action(request) => access_action(&request, &open.access_tree),
            AccessRequest::InitialTree => {
                open.access_active = true;
                open.access_sent = None;
                open.window.request_redraw();
                None
            }
        };
        if let Some(action) = action {
            self.call_app(event_loop, |app, cx| app.access_action(cx, id, action));
        }
    }

    /// Hands `input`, one of those a touch of window `id` made, to the app,
    /// what lasts between inputs brought up to it first, as each is a step
    /// of its own.
    fn touch_app(
        &mut self,
        event_loop: ActiveLoop<'_>,
        id: WindowId,
        input: &Input,
        scale_factor: f64,
    ) {
        // The window may have closed on the input before.
        let Some(open) = self.windows.iter_mut().find(|open| open.id == id) else {
            return;
        };
        open.input.follow_touch(input, scale_factor);
        self.call_app(event_loop, |app, cx| app.input(cx, id, input));
    }

    /// Takes `appearance` as the user's settings and, when it differs from
    /// what they were, tells the app through every open window.
    fn follow_appearance(&mut self, event_loop: ActiveLoop<'_>, appearance: Appearance) {
        if appearance == self.appearance {
            return;
        }
        self.appearance = appearance;
        for open in &self.windows {
            open.window.set_scheme(title_bar_scheme(appearance));
        }
        let input = Input::AppearanceChanged(appearance);
        let ids: Vec<WindowId> = self.windows.iter().map(|open| open.id).collect();
        for id in ids {
            self.call_app(event_loop, |app, cx| app.input(cx, id, &input));
        }
    }

    /// Has the system's menu bar show the app's menus as they are now.
    #[cfg(target_os = "macos")]
    fn follow_menu_bar(&mut self, event_loop: ActiveLoop<'_>) {
        if !event_loop.has_menu_bar() {
            return;
        }
        let app = &self.app;
        let Ok(menus) = survive(&mut self.panics, || app.menu_bar()) else {
            return;
        };
        if menus != self.menus {
            let shown: Vec<window::BarMenu> = menus.iter().map(shown_menu).collect();
            event_loop.set_menu_bar(&shown);
            self.menus = menus;
        }
    }

    /// Whether widgets cut their animations short: the app's override, or
    /// else the user's settings.
    fn reduced_motion(&self) -> bool {
        self.reduced_motion
            .unwrap_or(self.appearance.reduced_motion)
    }

    /// The open window `id`.
    fn find(&self, id: WindowId) -> Option<&OpenWindow> {
        self.windows.iter().find(|open| open.id == id)
    }
}

// ========================================================================
// OpenWindow Implementations
// ========================================================================

impl OpenWindow {
    /// Shows the window, if it was not yet, and has it drawn there.
    fn show_first(&mut self) {
        if !self.shown {
            self.shown = true;
            show(&self.window, self.active);
            self.window.request_redraw();
        }
    }

    /// Where the window is and how big, in logical pixels: where it goes
    /// back to when it is maximized.
    fn geometry(&self) -> WindowGeometry {
        let scale_factor = self.window.scale_factor();
        let size = self.normal_size.to_logical::<u32>(scale_factor);
        WindowGeometry {
            maximized: self.maximized,
            position: self.normal_position.map(|position| {
                let position = position.to_logical::<i32>(scale_factor);
                Position::new(position.x, position.y)
            }),
            size: Size::new(size.width, size.height),
        }
    }

    /// The window's pointer, modifiers, and maximized state.
    fn state(&self) -> WindowState {
        WindowState {
            clicks: self.input.click_count(),
            // The runtime fills it in where the window system has drags.
            drag_limits: None,
            key_repeat: self.input.key_repeat(),
            // The runtime fills it in from the app's choice.
            key_scheme: KeyScheme::STANDARD,
            maximized: self.maximized,
            mods: self.input.mods(),
            physical_key: self.input.physical_key(),
            pointer: self.input.pointer(),
            // The context fills it in from the app's override and settings.
            reduced_motion: false,
            image_over: self.input.is_image_over(),
            text_over: self.input.is_text_over(),
        }
    }

    /// Asks `action` of the window system. A move or resize is refused
    /// when no button is down or the platform cannot; either way there is
    /// nothing to do.
    fn carry_out(&mut self, action: WindowAction) {
        let window = &self.window;
        match action {
            WindowAction::Drag => window.drag(),
            WindowAction::Focus => window.focus(),
            WindowAction::KeepAwake(awake) => {
                self.keeps_awake = awake;
                window.keep_awake(awake);
            }
            WindowAction::Minimize => window.minimize(),
            WindowAction::Move(position) => {
                window.set_position(LogicalPosition::new(position.x, position.y));
            }
            WindowAction::RequestAttention if window.has_focus() => {}
            WindowAction::RequestAttention => window.request_attention(),
            WindowAction::Resize(_) if !self.limits.resizable => {}
            WindowAction::Resize(edge) => window.drag_resize(edge.direction()),
            WindowAction::SetLevel(level) => window.set_always_on_top(level.is_on_top()),
            WindowAction::SetMaxSize(max) => {
                self.limits.max = max.map(Size::to_logical);
                window.set_limits(self.limits);
            }
            WindowAction::SetMinSize(min) => {
                self.limits.min = min.map(Size::to_logical);
                window.set_limits(self.limits);
            }
            WindowAction::SetResizable(resizable) => {
                self.limits.resizable = resizable;
                window.set_limits(self.limits);
                window.request_redraw();
            }
            // Filling the desktop or the screen, it has no size of its own.
            WindowAction::SetSize(_) if window.is_maximized() || window.is_fullscreen() => {}
            WindowAction::SetSize(size) => window.resize(self.limits.hold(size.to_logical())),
            WindowAction::SetImeAllowed(allowed) => window.set_ime_allowed(allowed),
            WindowAction::SetOptionAsAlt(option_as_alt) => {
                window.set_option_as_alt(option_as_alt.keys())
            }
            WindowAction::SetImeArea(area) => window.set_ime_area(
                PhysicalPosition::new(area.x, area.y),
                PhysicalSize::new(area.width, area.height),
            ),
            WindowAction::SetIcon(icon) => {
                window.set_icon(icon.as_ref().map(icon_pixels).as_ref());
            }
            WindowAction::SetVisible(visible) => window.set_visible(visible),
            WindowAction::ToggleFullscreen => window.set_fullscreen(!window.is_fullscreen()),
            WindowAction::ToggleMaximize if !(self.limits.resizable || window.is_maximized()) => {}
            WindowAction::ToggleMaximize => window.set_maximized(!window.is_maximized()),
            // Carried out with the shared GPU and fonts, or on the window's
            // own state, before any reach here.
            WindowAction::DragOut(_)
            | WindowAction::SetFont(_)
            | WindowAction::SetUiFont(_)
            | WindowAction::SetTitle(_)
            | WindowAction::SetTransparent(_) => {}
        }
    }

    /// An empty frame of `size` in the window's fonts.
    fn frame_of(&self, shared: &Shared, size: (u32, u32)) -> Frame {
        let scale_factor = self.window.scale_factor();
        let mut frame = Frame::new(
            size,
            scale_factor,
            self.metrics,
            Arc::clone(&shared.fonts),
            self.font.physical_size(scale_factor),
            self.font.weights(),
        );
        frame.set_ui_font(
            self.ui_font.physical_size(scale_factor),
            self.ui_font.weights(),
            self.ui_font.line_height(),
        );
        frame.is_read = self.access_active;
        frame
    }

    /// Has the drag under way go on to other apps as `drag`, its label
    /// drawn with the next frame. Without a label it goes on all the same.
    fn drag_out(&mut self, event_loop: ActiveLoop<'_>, shared: &Shared, drag: &DragOut) {
        let Some(data) = drag.data.to_data() else {
            return;
        };
        let mut frame = self.frame_of(shared, LABEL_ROOM);
        let rect = draw_drag_label(&mut frame, Point::new(0.0, 0.0), &drag.label, &drag.theme);
        let places = frame.popup_places.take();
        let label = label_around(rect, places.corner_radius(), places.shadow());
        let Some(icon) = event_loop.drag_out(&self.window, &data, &label) else {
            return;
        };
        self.drag_label = ShownLabel::new(&shared.gpu, icon, frame)
            .inspect_err(|error| log::warn!("a drag has no label: {error}"))
            .ok();
        self.window.request_redraw();
    }

    /// Keeps `tree`, the accessibility tree of the frame just drawn, and
    /// sends it to the adapter while an assistive technology listens and
    /// it changed since the last one sent.
    fn send_access_tree(&mut self, tree: AccessTree) {
        self.access_tree = tree;
        if !self.access_active {
            return;
        }
        let update = self.access_tree.tree_update(&self.title);
        if self.access_sent.as_ref() == Some(&update) {
            return;
        }
        let sent = update.clone();
        self.access.update_if_active(|| update);
        self.access_sent = Some(sent);
    }
}

impl<A: Application> LoopHandler<UserEvent<A::Message>> for Runtime<A> {
    fn resumed(&mut self, event_loop: ActiveLoop<'_>) {
        let Some(options) = self.first.take() else {
            return;
        };
        let options = match &self.restart {
            Some(restart) => restart.reopen(options),
            None => options,
        };
        let opened = event_loop
            .create_window(&options.window_attributes(&displays(event_loop)))
            .map_err(Error::create_window)
            .and_then(|window| self.set_up_window(event_loop, Arc::new(window), &options));
        if let Err(error) = opened {
            self.error = Some(error);
            event_loop.exit();
        }
    }

    fn posted(&mut self, event_loop: ActiveLoop<'_>, posted: UserEvent<A::Message>) {
        let _busy = Busy::begin(self.beat.as_ref(), HangPhase::Message);
        match posted {
            UserEvent::Appearance(appearance) => self.follow_appearance(event_loop, appearance),
            UserEvent::Message(message) => {
                self.call_app(event_loop, |app, cx| app.message(cx, message));
            }
            UserEvent::SessionEnding(end) => {
                self.call_app(event_loop, |app, cx| app.session_ending(cx));
                // The session goes on ending from here.
                drop(end);
            }
            // Waking was the point; `about_to_wait` follows.
            UserEvent::Wake => {}
        }
    }

    fn access_requested(
        &mut self,
        event_loop: ActiveLoop<'_>,
        window: window::WindowId,
        request: AccessRequest,
    ) {
        let _busy = Busy::begin(self.beat.as_ref(), HangPhase::Message);
        self.follow_access(event_loop, WindowId(window), request);
    }

    #[cfg(target_os = "macos")]
    fn session_ending(&mut self, event_loop: ActiveLoop<'_>) {
        let _busy = Busy::begin(self.beat.as_ref(), HangPhase::Message);
        self.call_app(event_loop, |app, cx| app.session_ending(cx));
    }

    #[cfg(target_os = "macos")]
    fn menu_chosen(&mut self, event_loop: ActiveLoop<'_>, index: usize) {
        let _busy = Busy::begin(self.beat.as_ref(), HangPhase::Input);
        let Some(item) = menu_bar::items(&self.menus).nth(index) else {
            return;
        };
        let (id, key) = (item.id, item.pressed_key());
        let focused = self.windows.iter().find(|open| open.window.has_focus());
        match (key, focused.map(|open| open.id)) {
            (Some(key), Some(window)) => {
                self.call_app(event_loop, |app, cx| {
                    app.input(cx, window, &Input::Key(key))
                });
            }
            _ => {
                self.call_app(event_loop, |app, cx| app.menu_command(cx, id));
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: ActiveLoop<'_>,
        window: window::WindowId,
        event: &WindowEvent,
        raw: RawEvent<'_>,
    ) {
        let id = WindowId(window);
        let phase = match event {
            WindowEvent::RedrawRequested => HangPhase::Drawing,
            _ => HangPhase::Input,
        };
        let _busy = Busy::begin(self.beat.as_ref(), phase);
        let Some(open) = self.windows.iter_mut().find(|open| open.id == id) else {
            return;
        };
        open.access.follow(&open.window, raw);
        if let WindowEvent::RedrawRequested = event {
            self.draw_frame(event_loop, id);
            return;
        }
        if let WindowEvent::Resized | WindowEvent::ScaleFactorChanged(_) = event {
            self.follow_resize(event_loop, id, event);
            return;
        }
        if let WindowEvent::Moved(position) = event {
            // Maximizing moves a window too; only a window left as it is
            // keeps the place it goes back to.
            if !open.window.is_maximized() {
                open.normal_position = Some(*position);
            }
            return;
        }
        if let WindowEvent::SchemeChanged(scheme) = event {
            let appearance = Appearance {
                color_scheme: Some(scheme_of(*scheme)),
                ..self.appearance
            };
            self.follow_appearance(event_loop, appearance);
            return;
        }
        if let WindowEvent::Focused(true) = event {
            let appearance = appearance::refresh(self.appearance);
            self.follow_appearance(event_loop, appearance);
        }
        if self.holds_back(id, event) {
            return;
        }
        let Some(open) = self.windows.iter_mut().find(|open| open.id == id) else {
            return;
        };
        let scale_factor = open.window.scale_factor();
        if let WindowEvent::Touched(touch) = event {
            let app = &self.app;
            let drags =
                |point| survive(&mut self.panics, || app.drags_at(id, point)).unwrap_or(false);
            for input in open.input.read_touch(touch, scale_factor, drags) {
                self.touch_app(event_loop, id, &input, scale_factor);
            }
            return;
        }
        if let Some(input) = open.input.read(event, scale_factor) {
            self.call_app(event_loop, |app, cx| app.input(cx, id, &input));
        }
    }

    fn about_to_wait(&mut self, event_loop: ActiveLoop<'_>) -> Option<Instant> {
        let _busy = Busy::begin(self.beat.as_ref(), HangPhase::Waiting);
        if self
            .shared
            .as_ref()
            .is_some_and(|shared| shared.gpu.is_lost())
        {
            self.recover_gpu(event_loop);
        }
        if let (Some(restart), Some(open)) = (&mut self.restart, self.windows.first())
            && open.shown
        {
            restart.keep(Place {
                focused: open.window.has_focus(),
                geometry: open.geometry(),
            });
        }
        let app_deadline = self
            .call_app(event_loop, |app, cx| app.about_to_wait(cx))
            .flatten();
        for id in self.schedule.take_due(Instant::now()) {
            if let Some(open) = self.find(id) {
                open.window.request_redraw();
            }
        }
        #[cfg(target_os = "macos")]
        self.follow_menu_bar(event_loop);
        earliest(app_deadline, self.schedule.next_deadline())
    }
}

// ========================================================================
// Functions
// ========================================================================

/// `menu` as the window system is to show it.
#[cfg(target_os = "macos")]
fn shown_menu(menu: &BarMenu) -> window::BarMenu {
    let lines = menu.entries.iter().map(|entry| match entry {
        BarEntry::Item(item) => Some(window::BarLine {
            is_enabled: item.enabled,
            key: item.key.map(bar_key),
            title: item.title.clone(),
        }),
        BarEntry::Separator => None,
    });
    window::BarMenu {
        lines: lines.collect(),
        title: menu.title.clone(),
    }
}

/// Shows `window` for the first time, behind the window the user is in
/// unless it is to be `active`.
fn show(window: &Window, active: bool) {
    window.set_visible(true);
    if !active {
        focus::stay_behind(window);
    }
}

/// Runs `app`, opening its first window with `options`, until the app
/// calls [`AppContext::exit`] or closes its last window. The app may open
/// more windows with [`AppContext::open_window`]. Must be called on the
/// main thread, and returns only when the app has quit or the first window
/// could not be brought up.
pub fn run<A: Application>(app: A, options: WindowOptions) -> Result<(), Error> {
    let event_loop = EventLoop::<UserEvent<A::Message>>::new().map_err(Error::event_loop)?;
    let appearance = appearance::read();
    let proxy = event_loop.proxy();
    appearance::watch(appearance, move |appearance| {
        // A loop that has closed has no app left to tell.
        let _ = proxy.send(UserEvent::Appearance(appearance));
    });
    #[cfg(not(target_os = "macos"))]
    {
        let proxy = event_loop.proxy();
        session::watch(move |end| {
            // A loop that has closed has nothing left to save.
            let _ = proxy.send(UserEvent::SessionEnding(end));
        });
    }
    let beat = watchdog::start(app.hang_watch());
    follow_desktop_double_click();
    let key_scheme = app.key_scheme();
    let mut runtime = Runtime {
        app,
        appearance,
        awake: Awake::default(),
        beat,
        key_scheme,
        clipboard: SystemClipboard::new(),
        error: None,
        first: Some(options),
        #[cfg(target_os = "macos")]
        menus: Vec::new(),
        panics: PanicRate::default(),
        proxy: event_loop.proxy(),
        reduced_motion: None,
        restart: Restart::from_env(),
        schedule: RedrawSchedule::default(),
        shared: None,
        waker: Waker::new(event_loop.proxy()),
        windows: Vec::new(),
    };
    event_loop.run(&mut runtime).map_err(Error::event_loop)?;
    // The last first: Windows closes those that belong to another with it.
    while runtime.windows.pop().is_some() {}
    runtime.error.map_or(Ok(()), Err)
}

/// The misty color scheme `scheme` is.
fn scheme_of(scheme: window::ColorScheme) -> ColorScheme {
    match scheme {
        window::ColorScheme::Dark => ColorScheme::Dark,
        window::ColorScheme::Light => ColorScheme::Light,
    }
}

/// The scheme title bars are drawn in for `appearance`: light, as desktops
/// draw theirs, unless the user asked for dark.
fn title_bar_scheme(appearance: Appearance) -> window::ColorScheme {
    match appearance.color_scheme {
        Some(ColorScheme::Dark) => window::ColorScheme::Dark,
        Some(ColorScheme::Light) | None => window::ColorScheme::Light,
    }
}

/// The fonts, for one use; a panic while they were held left them usable.
fn lock(fonts: &Mutex<Fonts>) -> MutexGuard<'_, Fonts> {
    fonts.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The window system's shape for `icon`.
fn cursor_shape(icon: CursorIcon) -> window::CursorIcon {
    match icon {
        CursorIcon::Alias => window::CursorIcon::Alias,
        CursorIcon::ColResize => window::CursorIcon::ColResize,
        CursorIcon::ContextMenu => window::CursorIcon::ContextMenu,
        CursorIcon::Copy => window::CursorIcon::Copy,
        CursorIcon::Crosshair => window::CursorIcon::Crosshair,
        CursorIcon::Default => window::CursorIcon::Default,
        CursorIcon::EResize => window::CursorIcon::EResize,
        CursorIcon::EwResize => window::CursorIcon::EwResize,
        CursorIcon::Grab => window::CursorIcon::Grab,
        CursorIcon::Grabbing => window::CursorIcon::Grabbing,
        CursorIcon::Help => window::CursorIcon::Help,
        CursorIcon::Move => window::CursorIcon::Move,
        CursorIcon::NeResize => window::CursorIcon::NeResize,
        CursorIcon::NeswResize => window::CursorIcon::NeswResize,
        CursorIcon::NResize => window::CursorIcon::NResize,
        CursorIcon::NotAllowed => window::CursorIcon::NotAllowed,
        CursorIcon::NsResize => window::CursorIcon::NsResize,
        CursorIcon::NwResize => window::CursorIcon::NwResize,
        CursorIcon::NwseResize => window::CursorIcon::NwseResize,
        CursorIcon::Pointer => window::CursorIcon::Pointer,
        CursorIcon::Progress => window::CursorIcon::Progress,
        CursorIcon::RowResize => window::CursorIcon::RowResize,
        CursorIcon::SeResize => window::CursorIcon::SeResize,
        CursorIcon::SResize => window::CursorIcon::SResize,
        CursorIcon::SwResize => window::CursorIcon::SwResize,
        CursorIcon::Text => window::CursorIcon::Text,
        CursorIcon::Wait => window::CursorIcon::Wait,
        CursorIcon::WResize => window::CursorIcon::WResize,
        CursorIcon::ZoomIn => window::CursorIcon::ZoomIn,
        CursorIcon::ZoomOut => window::CursorIcon::ZoomOut,
    }
}

/// `closed` and every window that belongs to one of them by `family`, each
/// before the window it belongs to, as Windows needs them closed.
fn with_children(family: &[(WindowId, Parent)], closed: &[WindowId]) -> Vec<WindowId> {
    let mut all = Vec::new();
    for id in closed {
        let children: Vec<WindowId> = family
            .iter()
            .filter(|(_, parent)| parent.window == id.0)
            .map(|(child, _)| *child)
            .collect();
        all.extend(with_children(family, &children));
        all.push(*id);
    }
    all
}

/// The window to answer before `id` can be used, by `family`: the last modal
/// one opened over it or over a window that belongs to it.
fn blocker(family: &[(WindowId, Parent)], id: WindowId) -> Option<WindowId> {
    family
        .iter()
        .filter(|(_, parent)| parent.window == id.0)
        .find_map(|(child, parent)| {
            let deeper = blocker(family, *child);
            deeper.or_else(|| parent.is_blocked.then_some(*child))
        })
}

/// What `event` says of the user at a blocked window.
fn attempt_of(event: &WindowEvent) -> Attempt {
    match event {
        WindowEvent::Focused(true) => Attempt::Turning,
        WindowEvent::CloseRequested | WindowEvent::PointerButton(_, true) => Attempt::Using,
        WindowEvent::Key(key) if key.pressed => Attempt::Using,
        WindowEvent::Touched(touch) => match touch.phase {
            TouchPhase::Started => Attempt::Using,
            TouchPhase::Moved => Attempt::Passing,
            TouchPhase::Cancelled | TouchPhase::Ended => Attempt::Harmless,
        },
        WindowEvent::FileDropped(_)
        | WindowEvent::FileHovered(_)
        | WindowEvent::Ime(_)
        | WindowEvent::Pinched(_)
        | WindowEvent::PointerMoved(_)
        | WindowEvent::Wheel(_) => Attempt::Passing,
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
        WindowEvent::ImageDropped(_)
        | WindowEvent::ImageHovered
        | WindowEvent::TextDropped(_)
        | WindowEvent::TextHovered => Attempt::Passing,
        WindowEvent::FileHoverCancelled
        | WindowEvent::Focused(false)
        | WindowEvent::Key(_)
        | WindowEvent::ModifiersChanged(_)
        | WindowEvent::Moved(_)
        | WindowEvent::Other
        | WindowEvent::PointerButton(_, false)
        | WindowEvent::PointerLeft
        | WindowEvent::RedrawRequested
        | WindowEvent::Resized
        | WindowEvent::ScaleFactorChanged(_)
        | WindowEvent::SchemeChanged(_) => Attempt::Harmless,
    }
}

/// What to do after a callback in which the app asked to close `closed`,
/// redraw `redraws`, and quit when `exit`, while `open` windows are open:
/// close each open window asked for once, redraw each open window asked
/// for once unless it is closing, and quit when asked or when the last
/// window closed and `exit_on_last` holds.
fn settle(
    open: &[WindowId],
    closed: &[WindowId],
    redraws: &[WindowId],
    exit: bool,
    exit_on_last: bool,
) -> Settlement {
    let mut close: Vec<WindowId> = Vec::new();
    for id in closed {
        if open.contains(id) && !close.contains(id) {
            close.push(*id);
        }
    }
    let mut redraw: Vec<WindowId> = Vec::new();
    for id in redraws {
        if open.contains(id) && !close.contains(id) && !redraw.contains(id) {
            redraw.push(*id);
        }
    }
    let closed_last = !close.is_empty() && close.len() == open.len();
    Settlement {
        close,
        exit: exit || (closed_last && exit_on_last),
        redraw,
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn id(raw: u64) -> WindowId {
        WindowId(window::WindowId::from(raw))
    }

    /// The window `raw`, belonging to `parent` and blocking it or not.
    fn child(raw: u64, parent: u64, is_blocked: bool) -> (WindowId, Parent) {
        let window = window::WindowId::from(parent);
        (id(raw), Parent { is_blocked, window })
    }

    #[test]
    fn test_a_window_closes_with_those_that_belong_to_it_before_it() {
        let family = [child(4, 3, true), child(3, 1, false), child(5, 2, false)];
        assert_eq!(with_children(&family, &[id(1)]), [id(4), id(3), id(1)]);
        assert_eq!(with_children(&family, &[id(4)]), [id(4)]);
    }

    #[test]
    fn test_a_modal_window_blocks_all_it_belongs_to_and_not_itself() {
        let family = [child(4, 3, true), child(3, 1, false), child(5, 2, false)];
        assert_eq!(blocker(&family, id(3)), Some(id(4)));
        assert_eq!(blocker(&family, id(1)), Some(id(4)), "through the tool");
        assert_eq!(blocker(&family, id(4)), None);
        assert_eq!(blocker(&family, id(2)), None, "a tool window blocks none");
    }

    #[test]
    fn test_a_blocked_window_hears_a_button_let_go_but_not_pressed() {
        let button = |pressed| WindowEvent::PointerButton(window::PointerButton::Left, pressed);
        assert_eq!(attempt_of(&button(true)), Attempt::Using);
        assert_eq!(attempt_of(&button(false)), Attempt::Harmless);
        assert_eq!(attempt_of(&WindowEvent::CloseRequested), Attempt::Using);
    }

    #[test]
    fn test_requests_reach_only_open_windows_and_each_once() {
        let open = [id(1), id(2)];
        let settled = settle(
            &open,
            &[id(2), id(2), id(9)],
            &[id(1), id(2), id(1), id(9)],
            false,
            true,
        );
        assert_eq!(settled.close, [id(2)], "the unknown window is not closed");
        assert_eq!(
            settled.redraw,
            [id(1)],
            "no redraw of a closing or unknown window"
        );
        assert!(!settled.exit, "a window is still open");
    }

    #[test]
    fn test_closing_the_last_window_quits_only_when_the_app_wants_it() {
        let open = [id(1), id(2)];
        assert!(settle(&open, &[id(1), id(2)], &[], false, true).exit);
        assert!(!settle(&open, &[id(1), id(2)], &[], false, false).exit);
        assert!(
            settle(&open, &[], &[], true, false).exit,
            "an explicit exit"
        );
        assert!(
            !settle(&[], &[id(1)], &[], false, true).exit,
            "closing nothing when none is open quits nothing"
        );
    }
}
