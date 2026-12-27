//! The popups a window has outside itself: a window of the window system's
//! for each, showing the part of the parent's overlay that lies there.

use std::sync::Arc;

use wgpu::TextureViewDescriptor;

use super::super::app::popup_places::{PopupPlace, PopupRequest, PopupSide};
use super::super::base::color::Rgba;
use super::super::base::geometry::Rect;
use super::super::platform::error::Error;
use super::super::render::draw::{DrawList, DrawMarks};
use super::super::render::gpu::GpuContext;
use super::super::render::surface::WindowSurface;
use super::super::render::{Fonts, FrameTarget, Renderer, ShapingFont};
use super::super::window::{
    ActiveLoop, PhysicalPosition, PhysicalSize, PopupAttributes, PopupEdge, PopupWindow, Window,
};

// ========================================================================
// Constants
// ========================================================================

/// What is left clear around a popup's rounded corners.
const CLEAR: Rgba = Rgba::new(0, 0, 0, 0);

// ========================================================================
// Data Structures
// ========================================================================

/// A window's open popups, a submenu after its menu. The window system
/// wants them closed from the last to the first.
#[derive(Default)]
pub(crate) struct PopupWindows(Vec<OpenPopup>);

/// One popup asked for.
struct OpenPopup {
    request: PopupRequest,
    /// Its window, or `None` when the window system refused one.
    shown: Option<ShownPopup>,
}

/// A popup's window and what it is drawn to.
struct ShownPopup {
    /// Declared before `window` so it is dropped first.
    surface: WindowSurface,
    window: Arc<PopupWindow>,
}

// ========================================================================
// PopupWindows Implementations
// ========================================================================

impl PopupWindows {
    /// What came of each request, for the frame to draw by.
    pub(crate) fn places(&self) -> Vec<PopupPlace> {
        self.0.iter().map(OpenPopup::place).collect()
    }

    /// Opens the popups `asked` for over `parent` and closes the others,
    /// and says whether any opened, so the frame is to be drawn again where
    /// they are.
    pub(crate) fn follow(
        &mut self,
        event_loop: ActiveLoop<'_>,
        gpu: &GpuContext,
        parent: &Window,
        asked: &[PopupRequest],
    ) -> bool {
        let kept = self
            .0
            .iter()
            .zip(asked)
            .take_while(|(open, asked)| open.request == **asked)
            .count();
        let changed = kept < asked.len();
        // One whose size changed, as a list being filtered does, keeps its
        // window, so it does not flicker; what opened from it does not.
        self.close_from(kept + 1);
        let moved = match (self.0.get_mut(kept), asked.get(kept)) {
            (Some(open), Some(request)) => open.move_to(event_loop, gpu, parent, request),
            _ => false,
        };
        let kept = kept + usize::from(moved);
        self.close_from(kept);
        for request in asked.iter().skip(kept) {
            let shown = ShownPopup::open(event_loop, gpu, parent, request)
                .inspect_err(|error| log::warn!("a popup stays inside its window: {error}"))
                .ok();
            self.0.push(OpenPopup {
                request: *request,
                shown,
            });
        }
        changed
    }

    /// Draws on each popup its part of `overlay`, the parent's.
    pub(crate) fn draw(
        &mut self,
        gpu: &GpuContext,
        renderer: &mut Renderer,
        fonts: &mut Fonts,
        font: &ShapingFont<'_>,
        overlay: &DrawList,
    ) {
        for popup in &mut self.0 {
            let Some(rect) = popup.place().rect else {
                continue;
            };
            let Some(shown) = &mut popup.shown else {
                continue;
            };
            let Some(texture) = shown.surface.acquire_texture(gpu) else {
                continue;
            };
            let mut part = overlay.clone();
            part.clip_since(DrawMarks::default(), rect);
            part.translate_since(DrawMarks::default(), -rect.x, -rect.y);
            let view = texture
                .texture
                .create_view(&TextureViewDescriptor::default());
            let target = FrameTarget {
                clear: shown.surface.clear_color(CLEAR),
                corner_radius: 0.0,
                layers: [&part, &DrawList::default()],
                size: shown.surface.size(),
                view: &view,
            };
            renderer.render(gpu, fonts, font, target);
            gpu.queue.present(texture);
        }
    }

    /// Closes every popup.
    pub(crate) fn close(&mut self) {
        self.close_from(0);
    }

    /// Closes the popups from the `first`th on, the last first.
    fn close_from(&mut self, first: usize) {
        while self.0.len() > first {
            self.0.pop();
        }
    }
}

impl Drop for PopupWindows {
    fn drop(&mut self) {
        self.close();
    }
}

// ========================================================================
// OpenPopup Implementations
// ========================================================================

impl OpenPopup {
    /// Where the popup is, nowhere once the window system closed it.
    fn place(&self) -> PopupPlace {
        let rect = self
            .shown
            .as_ref()
            .filter(|shown| shown.window.is_open())
            .map(|shown| {
                let position = shown.window.position();
                let size = shown.window.inner_size();
                Rect::new(
                    position.x as f32,
                    position.y as f32,
                    size.width as f32,
                    size.height as f32,
                )
            });
        PopupPlace {
            rect,
            request: self.request,
        }
    }

    /// Moves the popup to where `request` now asks for it, and says whether
    /// it could.
    fn move_to(
        &mut self,
        event_loop: ActiveLoop<'_>,
        gpu: &GpuContext,
        parent: &Window,
        request: &PopupRequest,
    ) -> bool {
        let Some(shown) = self.shown.as_mut().filter(|shown| shown.window.is_open()) else {
            return false;
        };
        let moved = event_loop
            .move_popup(&shown.window, parent, &attributes_of(request))
            .inspect_err(|error| log::warn!("a popup is opened anew: {error}"))
            .unwrap_or(false);
        if moved {
            let size = shown.window.inner_size();
            shown.surface.resize(gpu, size.width, size.height);
            self.request = *request;
        }
        moved
    }
}

// ========================================================================
// ShownPopup Implementations
// ========================================================================

impl ShownPopup {
    /// The popup `request` asks for, opened over `parent`.
    fn open(
        event_loop: ActiveLoop<'_>,
        gpu: &GpuContext,
        parent: &Window,
        request: &PopupRequest,
    ) -> Result<Self, Error> {
        let window = event_loop
            .open_popup(parent, &attributes_of(request))
            .map_err(Error::create_window)?;
        let window = Arc::new(window);
        let size = window.inner_size();
        let surface = gpu.create_surface(Arc::clone(&window))?;
        let surface = WindowSurface::new(gpu, surface, size.width, size.height, true)?;
        Ok(Self { surface, window })
    }
}

// ========================================================================
// Functions
// ========================================================================

/// What the window system is asked for by `request`.
fn attributes_of(request: &PopupRequest) -> PopupAttributes {
    let PopupRequest {
        anchor,
        height,
        side,
        width,
    } = *request;
    PopupAttributes {
        anchor_position: PhysicalPosition::new(anchor.x.into(), anchor.y.into()),
        anchor_size: PhysicalSize::new(anchor.width.into(), anchor.height.into()),
        edge: match side {
            PopupSide::Above => PopupEdge::Above,
            PopupSide::Below => PopupEdge::Below,
            PopupSide::Right => PopupEdge::Right,
        },
        size: PhysicalSize::new(width.into(), height.into()),
    }
}
