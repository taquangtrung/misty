//! The popups a window has outside itself: a window of the window system's
//! for each, showing the part of the parent's overlay that lies there.

use std::sync::Arc;

use wgpu::TextureViewDescriptor;

use super::super::app::popup_places::{PopupPlace, PopupPlaces, PopupRequest, PopupSide};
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

/// What of a popup's look its window goes by, in pixels.
#[derive(Clone, Copy, Debug)]
struct PopupLook {
    corner_radius: f32,
    /// How far its shadow goes past it.
    margin: f32,
}

// ========================================================================
// PopupWindows Implementations
// ========================================================================

impl PopupWindows {
    /// What came of each request, for the frame to draw by.
    pub(crate) fn places(&self) -> Vec<PopupPlace> {
        self.0.iter().map(OpenPopup::place).collect()
    }

    /// Opens the popups `places` asks for over `parent` and closes the others,
    /// and says whether any opened, so the frame is to be drawn again where
    /// they are.
    pub(crate) fn follow(
        &mut self,
        event_loop: ActiveLoop<'_>,
        gpu: &GpuContext,
        parent: &Window,
        places: PopupPlaces,
    ) -> bool {
        let look = PopupLook {
            corner_radius: places.corner_radius(),
            margin: places.shadow(),
        };
        let asked = places.into_asked();
        let kept = self
            .0
            .iter()
            .zip(&asked)
            .take_while(|(open, asked)| open.request == **asked)
            .count();
        let changed = kept < asked.len();
        // One whose size changed, as a list being filtered does, keeps its
        // window, so it does not flicker; what opened from it does not.
        self.close_from(kept + 1);
        let moved = match (self.0.get_mut(kept), asked.get(kept)) {
            (Some(open), Some(request)) => open.move_to(event_loop, gpu, parent, request, look),
            _ => false,
        };
        let kept = kept + usize::from(moved);
        self.close_from(kept);
        for request in asked.iter().skip(kept) {
            let shown = ShownPopup::open(event_loop, gpu, parent, &attributes_of(request, look))
                .inspect_err(|error| log::warn!("a popup stays inside its window: {error}"))
                .ok();
            self.0.push(OpenPopup {
                request: *request,
                shown,
            });
        }
        changed
    }

    /// Draws on each popup its part of `overlay`, the parent's, which shows
    /// the area `parent` of it itself.
    pub(crate) fn draw(
        &mut self,
        gpu: &GpuContext,
        renderer: &mut Renderer,
        fonts: &mut Fonts,
        font: &ShapingFont<'_>,
        overlay: &DrawList,
        parent: Rect,
    ) {
        // Each spot of the overlay shows on one window only, or shadows would
        // lie there twice.
        let mut shown_elsewhere = vec![parent];
        for popup in &mut self.0 {
            let Some(rect) = popup.place().rect else {
                continue;
            };
            let Some(shown) = &mut popup.shown else {
                continue;
            };
            let margin = shown.window.margin() as f32;
            let whole = Rect::new(
                rect.x - margin,
                rect.y - margin,
                rect.width + 2.0 * margin,
                rect.height + 2.0 * margin,
            );
            let areas = areas_shown(rect, whole, &shown_elsewhere);
            shown_elsewhere.push(whole);
            let mut part = DrawList::default();
            for area in areas {
                let mut cut = overlay.clone();
                cut.clip_since(DrawMarks::default(), area);
                part.append(cut);
            }
            part.translate_since(DrawMarks::default(), -whole.x, -whole.y);
            if present(gpu, renderer, fonts, font, &mut shown.surface, &part) {
                shown.window.show();
            }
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
        look: PopupLook,
    ) -> bool {
        let Some(shown) = self.shown.as_mut().filter(|shown| shown.window.is_open()) else {
            return false;
        };
        let moved = event_loop
            .move_popup(&shown.window, parent, &attributes_of(request, look))
            .inspect_err(|error| log::warn!("a popup is opened anew: {error}"))
            .unwrap_or(false);
        if moved {
            let size = shown.window.surface_size();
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
    /// A popup with `attributes`, opened over `parent`.
    fn open(
        event_loop: ActiveLoop<'_>,
        gpu: &GpuContext,
        parent: &Window,
        attributes: &PopupAttributes,
    ) -> Result<Self, Error> {
        let window = event_loop
            .open_popup(parent, attributes)
            .map_err(Error::create_window)?;
        let window = Arc::new(window);
        let size = window.surface_size();
        let surface = gpu.create_surface(Arc::clone(&window))?;
        let surface = WindowSurface::new(gpu, surface, size.width, size.height, true)?;
        Ok(Self { surface, window })
    }
}

// ========================================================================
// Functions
// ========================================================================

/// What the window system is asked for by `request`, a popup of `look`.
fn attributes_of(request: &PopupRequest, look: PopupLook) -> PopupAttributes {
    let PopupRequest {
        anchor,
        from_right,
        height,
        side,
        width,
    } = *request;
    PopupAttributes {
        anchor_position: PhysicalPosition::new(anchor.x.into(), anchor.y.into()),
        anchor_size: PhysicalSize::new(anchor.width.into(), anchor.height.into()),
        corner_radius: look.corner_radius.into(),
        edge: match side {
            PopupSide::Above => PopupEdge::Above,
            PopupSide::Below => PopupEdge::Below,
            PopupSide::Right => PopupEdge::Right,
        },
        from_right,
        margin: look.margin.into(),
        size: PhysicalSize::new(width.into(), height.into()),
    }
}

/// Shows `list` on `surface`, clear where nothing is drawn, and says
/// whether the surface could be drawn on.
pub(crate) fn present(
    gpu: &GpuContext,
    renderer: &mut Renderer,
    fonts: &mut Fonts,
    font: &ShapingFont<'_>,
    surface: &mut WindowSurface,
    list: &DrawList,
) -> bool {
    let Some(texture) = surface.acquire_texture(gpu) else {
        return false;
    };
    let view = texture
        .texture
        .create_view(&TextureViewDescriptor::default());
    let target = FrameTarget {
        clear: surface.clear_color(CLEAR),
        corner_radius: 0.0,
        layers: [list, &DrawList::default()],
        size: surface.size(),
        view: &view,
    };
    renderer.render(gpu, fonts, font, target);
    gpu.queue.present(texture);
    true
}

/// What a popup at `rect` shows of the overlay, its shadow drawn as far as
/// `whole`: all of itself, and of its shadow what is not `elsewhere`.
fn areas_shown(rect: Rect, whole: Rect, elsewhere: &[Rect]) -> Vec<Rect> {
    let around = elsewhere.iter().fold(whole.without(&rect), |around, hole| {
        around.iter().flat_map(|area| area.without(hole)).collect()
    });
    std::iter::once(rect).chain(around).collect()
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::geometry::Point;

    #[test]
    fn test_a_popup_shows_its_shadow_only_where_no_other_window_does() {
        let window = Rect::new(0.0, 0.0, 100.0, 100.0);
        let menu = Rect::new(10.0, 80.0, 40.0, 60.0);
        let around_menu = Rect::new(5.0, 75.0, 50.0, 70.0);
        let areas = areas_shown(menu, around_menu, &[window]);
        let showing = |areas: &[Rect], x: f32, y: f32| {
            let point = Point::new(x, y);
            areas.iter().filter(|area| area.contains(point)).count()
        };
        assert_eq!(showing(&areas, 20.0, 90.0), 1, "the menu over its window");
        assert_eq!(showing(&areas, 7.0, 90.0), 0, "the window's own shadow");
        assert_eq!(showing(&areas, 7.0, 120.0), 1, "beside the menu, outside");
        assert_eq!(showing(&areas, 20.0, 142.0), 1, "under it");
        let submenu = Rect::new(50.0, 110.0, 30.0, 40.0);
        let around_submenu = Rect::new(45.0, 105.0, 40.0, 50.0);
        let areas = areas_shown(submenu, around_submenu, &[window, around_menu]);
        assert_eq!(showing(&areas, 47.0, 120.0), 0, "the menu shows it there");
        assert_eq!(showing(&areas, 52.0, 120.0), 1, "the submenu itself");
        assert_eq!(showing(&areas, 82.0, 120.0), 1);
    }
}
