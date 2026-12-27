//! The label that follows the pointer while a drag is outside its window,
//! on a surface of the window system's for it.

use std::sync::Arc;

use super::super::app::frame::Frame;
use super::super::base::geometry::Rect;
use super::super::platform::error::Error;
use super::super::render::draw::{DrawList, DrawMarks};
use super::super::render::gpu::GpuContext;
use super::super::render::surface::WindowSurface;
use super::super::render::{Fonts, Renderer, ShapingFont};
use super::super::window::{DragIcon, DragLabel, PhysicalPosition, PhysicalSize};
use super::popups::present;

// ========================================================================
// Data Structures
// ========================================================================

/// A label on the screen.
pub(crate) struct ShownLabel {
    /// Whether it is on its surface already.
    is_drawn: bool,
    /// What it shows.
    list: DrawList,
    /// Declared before `window` so it is dropped first.
    surface: WindowSurface,
    window: Arc<DragIcon>,
}

// ========================================================================
// ShownLabel Implementations
// ========================================================================

impl ShownLabel {
    /// The label `frame` drew over itself, on `window`.
    pub(crate) fn new(gpu: &GpuContext, window: DragIcon, frame: Frame) -> Result<Self, Error> {
        let (position, size) = window.area();
        let window = Arc::new(window);
        let surface = gpu.create_surface(Arc::clone(&window))?;
        let surface = WindowSurface::new(gpu, surface, size.width, size.height, true)?;
        let mut list = frame.overlay;
        let (left, top) = (position.x as f32, position.y as f32);
        list.translate_since(DrawMarks::default(), -left, -top);
        Ok(Self {
            is_drawn: false,
            list,
            surface,
            window,
        })
    }

    /// Whether the drag has ended, and the label is to be let go of.
    pub(crate) fn is_over(&self) -> bool {
        self.window.is_over()
    }

    /// Draws it, unless it is still there as drawn before.
    pub(crate) fn draw(
        &mut self,
        gpu: &GpuContext,
        renderer: &mut Renderer,
        fonts: &mut Fonts,
        font: &ShapingFont<'_>,
    ) {
        if self.is_drawn && self.window.keeps_picture() {
            return;
        }
        self.is_drawn = present(gpu, renderer, fonts, font, &mut self.surface, &self.list);
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The size of a label with its box at `rect` from the pointer, its
/// corners rounded by `corner_radius`, whose shadow goes `shadow` past the box.
pub(crate) fn label_around(rect: Rect, corner_radius: f32, shadow: f32) -> DragLabel {
    let (right, bottom) = (rect.x + rect.width, rect.y + rect.height);
    DragLabel {
        box_position: PhysicalPosition::new(rect.x as i32, rect.y as i32),
        box_size: PhysicalSize::new(rect.width as u32, rect.height as u32),
        corner_radius: corner_radius.into(),
        size: PhysicalSize::new(
            (right + shadow).ceil() as u32,
            (bottom + shadow).ceil() as u32,
        ),
    }
}
