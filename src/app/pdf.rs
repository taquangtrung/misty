//! [`Pdf`]: pages drawn as a window is and written as a PDF document, behind
//! the `pdf` feature.

use std::sync::{Arc, Mutex, PoisonError};

use krilla::Document;
use krilla::geom::Transform;
use krilla::metadata::Metadata;
use krilla::page::PageSettings;
use thiserror::Error;

use super::super::base::color::{Rgb, Rgba};
use super::super::base::geometry::Rect;
use super::super::render::font::{Font, UiFont};
use super::super::render::pdf::{PdfFonts, write_background, write_draws};
use super::super::render::{Fonts, ShapingFont};
use super::frame::Frame;

// ========================================================================
// Constants
// ========================================================================

/// How many points, the unit of a PDF page, an inch is.
const POINTS_PER_INCH: f32 = 72.0;

/// How many logical pixels an inch of paper is, as on the web.
const PIXELS_PER_INCH: f32 = 96.0;

/// How many millimeters an inch is.
const MILLIMETERS_PER_INCH: f32 = 25.4;

/// The scale factor pages are drawn at: what is rounded to whole pixels,
/// and what is written as a picture, is fine enough for paper (384 dots an
/// inch).
const SCALE_FACTOR: f64 = 4.0;

/// The color of paper: what a page is until it is cleared in another.
const PAPER_COLOR: Rgba = Rgb::new(u8::MAX, u8::MAX, u8::MAX).with_alpha(u8::MAX);

/// The margin around a page's content unless the app sets one, in logical
/// pixels: three quarters of an inch.
const MARGIN: f32 = 72.0;

// ========================================================================
// Data Structures
// ========================================================================

/// The size of a sheet of paper, upright unless
/// [turned](Paper::landscape).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paper {
    /// The height, in millimeters.
    pub height: f32,
    /// The width, in millimeters.
    pub width: f32,
}

/// A PDF document written page by page, each page drawn as a frame of a
/// window is: with any widget, or by hand. Its text stays text, in its own
/// fonts, to be searched and copied, and its shapes stay sharp at any size;
/// only SVG documents and shadows become pictures, and what an app renders
/// into a [`GpuTexture`](crate::GpuTexture) is left out.
///
/// A page is drawn at a scale factor of 4, 96 logical pixels to the inch:
/// draw sizes of your own as for a window, times [`Frame::scale_factor`].
/// Give widgets a light theme, as paper is.
///
/// A long text goes over as many pages as it needs in a
/// [`RichText`](crate::widgets::RichText) shown in pages:
///
/// ```
/// use misty::widgets::{Paged, RichText};
/// use misty::{Paper, Paragraph, Pdf, Theme, ThemeToken, Widget};
///
/// let theme = Theme::light();
/// let words = Paragraph::plain("Dear reader, ".repeat(2000), ThemeToken::Foreground.into());
/// let mut letter = RichText::new(vec![words]);
/// letter.set_paged(Some(Paged::new(1)));
///
/// let mut pdf = Pdf::new(Paper::A4).with_title("A long letter");
/// loop {
///     pdf.page(|frame, area| letter.draw(frame, area, &theme));
///     if !letter.turn_pages(1) {
///         break;
///     }
/// }
/// let bytes = pdf.finish()?;
/// assert!(bytes.starts_with(b"%PDF"));
/// # Ok::<(), misty::PdfError>(())
/// ```
pub struct Pdf {
    /// The pages written.
    document: Document,
    /// The font of the cell grid.
    font: Font,
    /// The installed fonts.
    fonts: Arc<Mutex<Fonts>>,
    /// The room around a page's content, in logical pixels.
    margin: f32,
    /// The paper of the pages to come.
    paper: Paper,
    /// The fonts the pages use.
    read: PdfFonts,
    /// The document's title, if any.
    title: Option<String>,
    /// The font of proportional text.
    ui_font: UiFont,
}

/// Why a [`Pdf`] document could not be written.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum PdfError {
    /// Something drawn cannot be written into a document, as a damaged
    /// font: draw the page without it, or in another font.
    #[error("could not write the PDF document, draw it in another font: {0}")]
    Write(String),
}

// ========================================================================
// Paper Implementations
// ========================================================================

impl Paper {
    /// A4, the paper of most of the world: 210 by 297 mm.
    pub const A4: Self = Self::new(210.0, 297.0);

    /// A5, half of A4: 148 by 210 mm.
    pub const A5: Self = Self::new(148.0, 210.0);

    /// Legal, longer than Letter: 8.5 by 14 inches.
    pub const LEGAL: Self = Self::new(215.9, 355.6);

    /// Letter, the paper of the United States and Canada: 8.5 by 11 inches.
    pub const LETTER: Self = Self::new(215.9, 279.4);

    /// Paper `width` by `height` millimeters.
    pub const fn new(width: f32, height: f32) -> Self {
        Self { height, width }
    }

    /// This paper turned on its side.
    pub const fn landscape(self) -> Self {
        Self::new(self.height, self.width)
    }

    /// Its width and height, `per_inch` units to the inch, at least one
    /// unit each.
    fn size(self, per_inch: f32) -> (f32, f32) {
        let side = |millimeters: f32| (millimeters / MILLIMETERS_PER_INCH * per_inch).max(1.0);
        (side(self.width), side(self.height))
    }
}

// ========================================================================
// Pdf Implementations
// ========================================================================

impl Pdf {
    /// A document of no pages yet, to be drawn on `paper`.
    pub fn new(paper: Paper) -> Self {
        Self {
            document: Document::new(),
            font: Font::default(),
            fonts: Arc::new(Mutex::new(Fonts::new())),
            margin: MARGIN,
            paper,
            read: PdfFonts::default(),
            title: None,
            ui_font: UiFont::default(),
        }
    }

    /// This document named `title`, which a reader shows in its title bar.
    pub fn with_title(self, title: impl Into<String>) -> Self {
        Self {
            title: Some(title.into()),
            ..self
        }
    }

    /// This document leaving `margin` logical pixels free around the content
    /// of each page, 96 to the inch, rather than three quarters of an inch.
    pub fn with_margin(self, margin: f32) -> Self {
        Self {
            margin: margin.max(0.0),
            ..self
        }
    }

    /// This document with its cell grid's text, as code, in `font`.
    pub fn with_font(self, font: Font) -> Self {
        Self { font, ..self }
    }

    /// This document with its proportional text in `font`'s size and
    /// weights. The family is the one set for the whole app.
    pub fn with_ui_font(self, font: UiFont) -> Self {
        Self {
            ui_font: font,
            ..self
        }
    }

    /// Draws the pages to come on `paper`.
    pub fn set_paper(&mut self, paper: Paper) {
        self.paper = paper;
    }

    /// Adds a page: `draw` draws it in a frame the size of the paper, and is
    /// given the area inside the margin, in the frame's physical pixels.
    /// The paper stays white unless the frame is
    /// [cleared](Frame::clear) in another color.
    pub fn page(&mut self, draw: impl FnOnce(&mut Frame, Rect)) {
        let (width, height) = self.paper.size(PIXELS_PER_INCH * SCALE_FACTOR as f32);
        let bounds = Rect::new(0.0, 0.0, width, height);
        let mut frame = self.frame((width.ceil() as u32, height.ceil() as u32));
        let margin = (self.margin * SCALE_FACTOR as f32).min(width.min(height) / 2.0);
        let area = Rect::new(margin, margin, width - 2.0 * margin, height - 2.0 * margin);
        draw(&mut frame, area);

        let (width, height) = self.paper.size(POINTS_PER_INCH);
        let Some(settings) = PageSettings::from_wh(width, height) else {
            return;
        };
        let mut page = self.document.start_page_with(settings);
        let mut surface = page.surface();
        let points = POINTS_PER_INCH / (PIXELS_PER_INCH * SCALE_FACTOR as f32);
        surface.push_transform(&Transform::from_scale(points, points));
        if frame.clear_color != PAPER_COLOR {
            write_background(&mut surface, bounds, frame.clear_color);
        }
        let mut fonts = self.fonts.lock().unwrap_or_else(PoisonError::into_inner);
        let metrics = fonts.cell_of(&self.font, SCALE_FACTOR);
        let font = ShapingFont {
            family: self.font.family(),
            ligatures: self.font.has_ligatures(),
            metrics,
            size: self.font.physical_size(SCALE_FACTOR),
            weights: self.font.weights(),
        };
        for layer in [&frame.draw, &frame.overlay] {
            write_draws(&mut surface, layer, &mut fonts, &font, &mut self.read);
        }
        surface.pop();
    }

    /// The document's bytes, to be written to a file or printed.
    pub fn finish(mut self) -> Result<Vec<u8>, PdfError> {
        if let Some(title) = self.title {
            self.document.set_metadata(Metadata::new().title(title));
        }
        self.document
            .finish()
            .map_err(|error| PdfError::Write(error.to_string()))
    }

    /// An empty white frame of `size` physical pixels.
    fn frame(&self, size: (u32, u32)) -> Frame {
        let metrics = {
            let mut fonts = self.fonts.lock().unwrap_or_else(PoisonError::into_inner);
            fonts.sync_app_fonts();
            fonts.cell_of(&self.font, SCALE_FACTOR)
        };
        let mut frame = Frame::new(
            size,
            SCALE_FACTOR,
            metrics,
            Arc::clone(&self.fonts),
            self.font.physical_size(SCALE_FACTOR),
            self.font.weights(),
        );
        frame.set_ui_font(
            self.ui_font.physical_size(SCALE_FACTOR),
            self.ui_font.weights(),
            self.ui_font.line_height(),
        );
        frame.clear(PAPER_COLOR);
        frame.is_read = false;
        frame.set_reduced_motion(true);
        frame
    }
}
