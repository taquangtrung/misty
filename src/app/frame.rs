//! [`Frame`]: one frame of one window, what [`Application::render`] and
//! every widget's `draw` draw into, and what they describe to screen
//! readers on the way.
//!
//! [`Application::render`]: crate::Application::render

use std::cell::RefCell;
#[cfg(any(test, feature = "testing"))]
use std::collections::BTreeSet;
use std::mem;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use accesskit::Node;

use super::super::base::bidi;
use super::super::base::box_style::{Border, BoxStyle};
use super::super::base::cell::CellSource;
use super::super::base::color::{Rgb, Rgba};
use super::super::base::direction::LayoutDirection;
use super::super::base::geometry::{Point, Rect};
use super::super::base::look::Look;
use super::super::base::paint::{LineCap, Paint, Stroke};
use super::super::base::path::VectorPath;
use super::super::base::spinner;
use super::super::base::styled::{FontFamily, StyledText};
use super::super::base::text::width;
use super::super::base::theme::{LabelFont, Theme};
use super::super::base::transform::Transform;
use super::super::render::Fonts;
use super::super::render::any_icon::{AnyIcon, IconPaint, IconSet, IconSource};
use super::super::render::draw::{
    DrawList, DrawMarks, DrawPhases, Face, Mirror, PathDraw, PictureDraw, PictureSource, Quad,
    RunStyle,
};
use super::super::render::font::{CellMetrics, FaceWeights, Font};
use super::super::render::grid::lay_out_cells;
use super::super::render::icon::{self, ICON_SIZE, Icon};
use super::super::render::image::{Blend, Image, ImageDraw, Svg};
use super::super::render::measurer::ParagraphMeasurer;
use super::super::render::paragraph::{self, Paragraph, ParagraphFont, ParagraphLayout};
use super::super::render::tessellate;
use super::super::render::text_layout::{LineRun, lay_out_line};
use super::super::render::texture::GpuTexture;
use super::access::AccessTree;
use super::focus::FocusId;
use super::mirror::Lands;
use super::popup_places::{PopupPlaces, PopupRequest};

// ========================================================================
// Constants
// ========================================================================

/// How far back from an arrow's tip its line stops, as a fraction of the
/// head's length: inside the head, overlapping it enough to leave no seam.
const ARROW_SHAFT_INSIDE_HEAD: f32 = 0.8;

/// One unit of the space around labels in the proportional font, as a
/// share of its size: about a monospace cell's width at that size, so a
/// count of units reads as it did on the cell grid.
const SPACE_EM: f32 = 0.6;

// ========================================================================
// Data Structures
// ========================================================================

/// A box [`Frame::open_box`] opened and [`Frame::close_box`] closes: until
/// then, what its layer gets is kept inside its border, which is drawn over
/// it when it closes. A debug build stops on one dropped without closing,
/// as by an early return, which would leave the box without its border.
#[derive(Debug)]
#[must_use = "close it with `Frame::close_box`, or its border is never drawn"]
pub struct OpenBox {
    /// Whether [`Frame::close_box`] closed it.
    closed: bool,
    /// Whether it was opened in the overlay.
    in_overlay: bool,
    /// Where its layer was when it opened.
    marks: DrawMarks,
    /// Where it is.
    rect: Rect,
    /// How it looks.
    style: BoxStyle,
}

/// One frame of one window, built by [`Application::render`](crate::Application::render). Positions
/// are in physical pixels from the window's top left corner. Everything is
/// painted in the order it is drawn: a box, a path, a picture, or text
/// drawn later paints over whatever was drawn before it, so a highlight
/// filled after an image covers the image, and a label drawn after its
/// background shows on it. Draw a background before what sits on it.
/// Consecutive draws of one kind are painted together, so drawing every
/// background, then every label, costs fewer GPU draw calls than
/// alternating them; within one call (a grid of cells, a line of text, a
/// paragraph) backgrounds are under its glyphs and its underlines over
/// them. What is drawn inside [`Frame::overlay`] is painted over all of
/// the base layer, in its own order, for popups, menus, and tooltips.
#[derive(Debug)]
pub struct Frame {
    /// The accessibility tree described while drawing.
    pub(crate) access: AccessTree,
    /// Whether a screen reader listens, so that long texts are described
    /// line by line.
    pub(crate) is_read: bool,
    /// The window's size in physical pixels.
    bounds: Rect,
    /// The color the whole window is cleared to.
    pub(crate) clear_color: Rgba,
    /// The radius the window's corners are cut out by, in physical pixels;
    /// 0 for square corners.
    corner_radius: f32,
    /// What is drawn over the cleared window.
    pub(crate) draw: DrawList,
    /// The size of the window's font in physical pixels, which
    /// proportional text is drawn at a share of ([`Frame::set_ui_font`]).
    font_size: f32,
    /// The fonts every window shares, for measuring paragraphs.
    fonts: Arc<Mutex<Fonts>>,
    /// The app's icons by name ([`Frame::set_icons`]).
    pub(crate) icons: IconSet,
    /// Where what is drawn now ends up across the window.
    lands: Lands,
    /// The height of proportional text's lines as a multiple of its size,
    /// or `None` for the cell's height scaled by `ui_ratio`.
    ui_line_ratio: Option<f32>,
    /// The size of proportional text as a share of the window font's.
    ui_ratio: f32,
    /// The weights of proportional text's regular and bold runs.
    ui_weights: FaceWeights,
    /// Whether the window has no system frame.
    frameless: bool,
    /// Whether drawing goes to the overlay rather than the base layer.
    in_overlay: bool,
    /// The font words are set in while [`Frame::with_label_font`] runs,
    /// over the theme's; `None` for the theme's.
    label_font: Option<LabelFont>,
    /// Whether the window is maximized, as the window system last said.
    maximized: bool,
    /// Whether the user may resize the window.
    resizable: bool,
    /// The size of a cell in the window's font.
    metrics: CellMetrics,
    /// What is drawn over the base layer.
    pub(crate) overlay: DrawList,
    /// The popups outside the window. Asked for while widgets measure,
    /// which only borrows the frame.
    pub(crate) popup_places: RefCell<PopupPlaces>,
    /// Every region drawn that takes a press, by its bounds and name, and
    /// whether it lights under the pointer, for a test to point at each
    /// ([`crate::testing::unlit_controls`]): some take only the pointer's
    /// press, and so are no button to a screen reader.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) pressables: Vec<(Rect, String, bool)>,
    /// Every element that scrolls itself drawn inside a scrolling
    /// container, which leaves it no height to fill, by its kind and
    /// place, for a test to assert there are none
    /// ([`crate::testing::nested_scrolls`]).
    #[cfg(any(test, feature = "testing"))]
    pub(crate) nested_scrolls: Vec<String>,
    /// Every name an icon was asked for by that the app's set lacks, for a
    /// test to assert there are none ([`crate::testing::missing_icons`]).
    #[cfg(any(test, feature = "testing"))]
    pub(crate) missing_icons: BTreeSet<String>,
    /// How many elements the views drawn on this frame were built of, for
    /// a test to see that a long list builds only the rows that show
    /// ([`crate::testing::laid_out`]).
    #[cfg(any(test, feature = "testing"))]
    pub(crate) laid_out: usize,
    /// Whether widgets cut their animations short.
    reduced_motion: bool,
    /// The family and size the cell grid's glyphs are drawn in beyond the
    /// window font's, set by [`Frame::with_font`]; the default for the
    /// window font.
    run_style: RunStyle,
    /// Physical pixels per logical pixel on the window's display.
    scale_factor: f64,
    /// What moves everything drawn now, set by [`Frame::with_transform`].
    transform: Transform,
}

/// An icon's artwork, found, and the colors it is drawn in.
#[derive(Clone, Debug)]
pub(crate) struct FoundIcon {
    /// The colors.
    pub(crate) paint: IconPaint,
    /// The document.
    svg: Svg,
}

/// A paragraph a layout measures at the widths it tries, in a window's
/// font. Made by [`Frame::wrapped_text`].
pub(crate) struct WrappedText {
    /// The font it is set in.
    font: ParagraphFont,
    /// The window's fonts, which keep the shapes for the draw after.
    fonts: Arc<Mutex<Fonts>>,
    /// What it says.
    pub(crate) paragraph: Paragraph,
}

// ========================================================================
// WrappedText Implementations
// ========================================================================

impl WrappedText {
    /// How tall it is in whole pixels, wrapped at `width` less any part of
    /// a pixel: a layout may round its box that much narrower, and the last
    /// word must not wrap once more for it.
    pub(crate) fn height(&self, width: f32) -> f32 {
        let mut fonts = self.fonts.lock().unwrap_or_else(PoisonError::into_inner);
        paragraph::measure(&mut fonts, self.font, &self.paragraph, width.floor()).ceil()
    }
}

// ========================================================================
// Frame Implementations
// ========================================================================

impl Frame {
    /// A frame of a window `width` by `height` physical pixels on a display
    /// scaled by `scale_factor`, whose font is `font_size` physical pixels
    /// and draws cells `metrics` in size, measuring text with `fonts`, its
    /// proportional text at that size in `font_weights` until
    /// [`Frame::set_ui_font`] says otherwise. Left as is, it clears the
    /// window to opaque black.
    pub(crate) fn new(
        (width, height): (u32, u32),
        scale_factor: f64,
        metrics: CellMetrics,
        fonts: Arc<Mutex<Fonts>>,
        font_size: f32,
        font_weights: FaceWeights,
    ) -> Self {
        Self {
            access: AccessTree::default(),
            is_read: true,
            bounds: Rect::new(0.0, 0.0, width as f32, height as f32),
            clear_color: Rgba::BLACK,
            corner_radius: 0.0,
            draw: DrawList::default(),
            font_size,
            ui_line_ratio: None,
            ui_ratio: 1.0,
            ui_weights: font_weights,
            fonts,
            icons: IconSet::new(),
            lands: Lands::AS_DRAWN,
            frameless: false,
            in_overlay: false,
            maximized: false,
            resizable: true,
            label_font: None,
            metrics,
            overlay: DrawList::default(),
            popup_places: RefCell::default(),
            #[cfg(any(test, feature = "testing"))]
            pressables: Vec::new(),
            #[cfg(any(test, feature = "testing"))]
            nested_scrolls: Vec::new(),
            #[cfg(any(test, feature = "testing"))]
            missing_icons: BTreeSet::new(),
            #[cfg(any(test, feature = "testing"))]
            laid_out: 0,
            reduced_motion: false,
            run_style: RunStyle::default(),
            scale_factor,
            transform: Transform::IDENTITY,
        }
    }

    /// Physical pixels per logical pixel on the window's display: what a
    /// size in logical pixels is multiplied by to draw it.
    pub fn scale_factor(&self) -> f64 {
        self.scale_factor
    }

    /// Whether the window has no system frame.
    pub fn is_frameless(&self) -> bool {
        self.frameless
    }

    /// Says whether the window has no system frame.
    pub(crate) fn set_frameless(&mut self, frameless: bool) {
        self.frameless = frameless;
    }

    /// Whether the window is maximized, as the window system last said:
    /// what a title bar shows a restore button for.
    pub fn is_maximized(&self) -> bool {
        self.maximized
    }

    /// Says whether the window is maximized.
    pub(crate) fn set_maximized(&mut self, maximized: bool) {
        self.maximized = maximized;
    }

    /// Whether the user may resize and maximize the window: what a title bar
    /// has a maximize button and resize edges for.
    pub fn is_resizable(&self) -> bool {
        self.resizable
    }

    /// Says whether the user may resize the window.
    pub(crate) fn set_resizable(&mut self, resizable: bool) {
        self.resizable = resizable;
    }

    /// Whether to cut animations short while drawing: scrolls jump, fades
    /// and spinners hold still. It is what the window's
    /// [`EventCx::reduced_motion`](crate::EventCx::reduced_motion) says:
    /// the user's appearance setting unless the app overrode it with
    /// [`AppContext::set_reduced_motion`](crate::AppContext::set_reduced_motion).
    pub fn reduced_motion(&self) -> bool {
        self.reduced_motion
    }

    /// Says whether to cut animations short.
    pub(crate) fn set_reduced_motion(&mut self, reduced_motion: bool) {
        self.reduced_motion = reduced_motion;
    }

    /// Describes `node` to screen readers as `id`, drawn in `rect`, inside
    /// the node [`Frame::enter_access`] opened last (or the window); its
    /// bounds and children are set from these calls. See [`AccessAction`](crate::AccessAction)
    /// for how the tree is built.
    pub fn access(&mut self, id: FocusId, rect: Rect, node: Node) {
        let rect = self.transform.bounds_of(rect);
        self.access.add(id, rect, node);
    }

    /// Notes a region drawn at `rect` that takes a press, called `name`,
    /// lit under the pointer unless it asked not to be (`lit`), for a test
    /// to point at; nothing outside tests.
    #[cfg_attr(not(any(test, feature = "testing")), allow(unused_variables))]
    pub(crate) fn note_pressable(&mut self, rect: Rect, name: impl FnOnce() -> String, lit: bool) {
        #[cfg(any(test, feature = "testing"))]
        {
            let rect = self.transform.bounds_of(rect);
            self.pressables.push((rect, name(), lit));
        }
    }

    /// Describes `node` as [`Frame::access`] does and opens it: the nodes
    /// described until [`Frame::leave_access`] are its children.
    pub fn enter_access(&mut self, id: FocusId, rect: Rect, node: Node) {
        let rect = self.transform.bounds_of(rect);
        self.access.enter(id, rect, node);
    }

    /// Closes the node [`Frame::enter_access`] opened last.
    pub fn leave_access(&mut self) {
        self.access.leave();
    }

    /// Note that the element `name` names scrolls itself inside a
    /// scrolling container, for a test to find; nothing outside tests.
    #[cfg_attr(not(any(test, feature = "testing")), allow(unused_variables))]
    pub(crate) fn note_nested_scroll(&mut self, name: impl FnOnce() -> String) {
        #[cfg(any(test, feature = "testing"))]
        self.nested_scrolls.push(name());
    }

    /// Note that a view built of `elements` elements was drawn, for a test
    /// to count; nothing outside tests.
    #[cfg_attr(not(any(test, feature = "testing")), allow(unused_variables))]
    pub(crate) fn note_laid_out(&mut self, elements: usize) {
        #[cfg(any(test, feature = "testing"))]
        {
            self.laid_out += elements;
        }
    }

    /// How many screen reader nodes this frame described so far.
    pub(crate) fn access_len(&self) -> usize {
        self.access.len()
    }

    /// The screen reader nodes this frame described from the `from`th on
    /// that hint labels go over, as [`AccessTree::hint_targets`] lists.
    pub(crate) fn hint_targets(&self, from: usize) -> Vec<(FocusId, Rect, bool)> {
        self.access.hint_targets(from)
    }

    /// Fills `rect` with `color` (a theme color, or one with alpha, which
    /// blends it over what is under it: a translucent backdrop), over what
    /// was drawn before and under what is drawn after: a row's background
    /// drawn before its text, a search hit's highlight drawn after the page
    /// image it marks, a scrollbar's thumb. It is [`Frame::draw_box`] with
    /// a plain style, without building one.
    pub fn fill_rect(&mut self, rect: Rect, color: impl Into<Rgba>) {
        self.target().push_fill(Quad::solid(rect, color.into()));
    }

    /// Fills `rect` with `color`, as [`Frame::fill_rect`] does: over what
    /// was drawn before and under what is drawn after. Drawn after the
    /// text it marks, it is an underline, a thin caret, a rule over the
    /// glyphs it crosses.
    pub fn fill_rect_over_text(&mut self, rect: Rect, color: impl Into<Rgba>) {
        self.target()
            .push_decoration(Quad::solid(rect, color.into()));
    }

    /// Draws `text` on one line in the window's font and in `color`, its
    /// first cell's top left corner at `origin`, each character in the
    /// cells its width gives it (two for a wide character), with no clip:
    /// a glyph, a short label the caller already fitted to its room.
    /// [`Frame::draw_text`] draws styled text cut to a clip.
    pub fn draw_plain_text(&mut self, text: &str, origin: Point, color: Rgb) {
        let run = LineRun {
            color,
            face: Face::default(),
            text,
            underline: None,
        };
        let font = (self.metrics, self.run_style.clone());
        let area = self.cells_at(origin, width(text));
        self.left_to_right(area, |frame| {
            lay_out_line(&[run], origin, font, None, frame.target());
        });
    }

    /// The room `cells` cells take on the line from `origin`.
    fn cells_at(&self, origin: Point, cells: usize) -> Rect {
        let CellMetrics { height, width, .. } = self.metrics;
        Rect::new(origin.x, origin.y, cells as f32 * width, height)
    }

    /// Draws the spinner started at `epoch` in `color`, a text cell large
    /// and centered across `square` on the line starting at `top`,
    /// as busy work wears it wherever it shows: held on its first frame where
    /// motion is reduced.
    pub fn draw_spinner(&mut self, epoch: Instant, square: Rect, top: f32, color: Rgb) {
        let glyph = spinner::glyph_at(epoch, self.spinner_now(epoch));
        self.draw_spinner_glyph(glyph, square, top, color);
    }

    /// Draws a calm spinner as [`Frame::draw_spinner`] draws a busy one, at
    /// half its pace ([`spinner::calm_glyph_at`]): for work left running
    /// in the background, which a busy spinner would say is under way.
    pub fn draw_calm_spinner(&mut self, epoch: Instant, square: Rect, top: f32, color: Rgb) {
        let glyph = spinner::calm_glyph_at(epoch, self.spinner_now(epoch));
        self.draw_spinner_glyph(glyph, square, top, color);
    }

    /// The moment a spinner started at `epoch` is drawn at: now, or its
    /// first frame where motion is reduced.
    fn spinner_now(&self, epoch: Instant) -> Instant {
        match self.reduced_motion() {
            true => epoch,
            false => Instant::now(),
        }
    }

    /// Draws the spinner frame `glyph` in `color` centered across `square` on
    /// the line at `top`.
    fn draw_spinner_glyph(&mut self, glyph: char, square: Rect, top: f32, color: Rgb) {
        let CellMetrics { height, width, .. } = self.metrics;
        let x = (square.x + (square.width - width) / 2.0).round();
        if let Some(svg) = icon::spinner_frame(glyph) {
            self.draw_tinted_svg(svg, Rect::new(x, top, width, height), color);
        }
    }

    /// The whole window, at 0, 0 and as large as the window, in physical
    /// pixels.
    pub fn bounds(&self) -> Rect {
        self.lands.rect_at(self.bounds)
    }

    /// The radius misty cuts the window's corners out by, in physical
    /// pixels, once the frame is drawn: a frameless window's rounded with
    /// [`WindowOptions::with_rounded_corners`](crate::WindowOptions::with_rounded_corners)
    /// on a system that does not round it, while it is not maximized; 0 for
    /// square corners.
    pub fn corner_radius(&self) -> f32 {
        self.corner_radius
    }

    /// Cuts the window's corners out by `radius` physical pixels once the
    /// frame is drawn.
    pub(crate) fn set_corner_radius(&mut self, radius: f32) {
        self.corner_radius = radius.max(0.0);
    }

    /// Draws a hairline of `color` around the whole window, a logical pixel
    /// thick, in the overlay: the outline a frameless window draws for
    /// itself where the system draws none, following the window's rounded
    /// corners ([`Frame::corner_radius`]) when it has them. Call it last, so
    /// nothing drawn after covers it. A maximized window, whose edges meet
    /// the screen's, gets none.
    pub fn draw_window_outline(&mut self, color: impl Into<Rgba>) {
        if self.is_maximized() {
            return;
        }
        let color = color.into();
        let bounds = self.bounds;
        let width = (self.scale_factor as f32).round().max(1.0);
        if self.corner_radius > 0.0 {
            let style = BoxStyle {
                border: Some(Border { color, width }),
                corner_radius: self.corner_radius,
                fill: Rgba::new(0, 0, 0, 0),
                shadow: None,
            };
            self.overlay(|frame| frame.draw_box(bounds, &style));
            return;
        }
        let edges = [
            Rect::new(bounds.x, bounds.y, bounds.width, width),
            Rect::new(
                bounds.x,
                bounds.y + bounds.height - width,
                bounds.width,
                width,
            ),
            Rect::new(bounds.x, bounds.y, width, bounds.height),
            Rect::new(
                bounds.x + bounds.width - width,
                bounds.y,
                width,
                bounds.height,
            ),
        ];
        self.overlay(|frame| {
            for edge in edges {
                frame.fill_rect(edge, color);
            }
        });
    }

    /// The size of one grid cell in the window's font, in physical pixels:
    /// what [`Frame::draw_cells`] lays cells out by.
    pub fn cell_metrics(&self) -> CellMetrics {
        self.metrics
    }

    /// Clears the whole window to `color`.
    pub fn clear(&mut self, color: Rgba) {
        self.clear_color = color;
    }

    /// Draws `source` as a grid of [`Frame::cell_metrics`] sized cells with
    /// the top left cell at `origin`: each cell's background under the
    /// source's highlights, its glyph in its foreground color, weight, and
    /// slant, its underline and strikethrough, and the source's cursor in
    /// [`Theme::cursor`]. [`CellColor`] values that name no exact color
    /// resolve against `theme`: the default ones to its foreground and
    /// background, an indexed one to its palette's entry.
    ///
    /// [`CellColor`]: crate::grid::CellColor
    pub fn draw_cells(
        &mut self,
        source: &(impl CellSource + ?Sized),
        origin: Point,
        theme: &Theme,
    ) {
        let (metrics, style) = (self.metrics, self.run_style.clone());
        self.draw_cells_as(source, origin, (metrics, style), theme);
    }

    /// The size of a cell in `font` on the window's display, for laying out
    /// a grid drawn in a font other than the window's (a terminal's text,
    /// larger than the bars around it) with [`Frame::draw_cells_in`].
    pub fn cell_metrics_of(&self, font: &Font) -> CellMetrics {
        let mut fonts = self.fonts.lock().unwrap_or_else(PoisonError::into_inner);
        fonts.cell_of(font, self.scale_factor)
    }

    /// [`Frame::draw_cells`] in `font` rather than the window's: cells
    /// [`Frame::cell_metrics_of`] `font` in size, glyphs in its family and
    /// size. The window font's ligature and weight settings hold.
    pub fn draw_cells_in(
        &mut self,
        source: &(impl CellSource + ?Sized),
        origin: Point,
        font: &Font,
        theme: &Theme,
    ) {
        let metrics = self.cell_metrics_of(font);
        let run_style = RunStyle {
            alpha: None,
            family: Some(match font.family() {
                Some(family) => FontFamily::Named(family.to_owned()),
                None => FontFamily::Monospace,
            }),
            inline: None,
            size: Some(font.physical_size(self.scale_factor).to_bits()),
        };
        self.draw_cells_as(source, origin, (metrics, run_style), theme);
    }

    /// Draws `source` from `origin` in cells of `metrics`, its glyphs in
    /// `style`: the first cell at the left of the room they all take, in a
    /// mirrored frame too.
    fn draw_cells_as(
        &mut self,
        source: &(impl CellSource + ?Sized),
        origin: Point,
        (metrics, style): (CellMetrics, RunStyle),
        theme: &Theme,
    ) {
        let scale_factor = self.scale_factor;
        let area = Rect::new(
            origin.x,
            origin.y,
            source.cols() as f32 * metrics.width,
            source.rows() as f32 * metrics.height,
        );
        self.left_to_right(area, |frame| {
            lay_out_cells(
                source,
                origin,
                metrics,
                style,
                theme,
                scale_factor,
                frame.target(),
            );
        });
    }

    /// Draws `text` on one line, its first cell's top left corner at
    /// `origin`, each character in the cells its width gives it (two for a
    /// wide character), its colors resolved through `theme`. Only whole
    /// cells inside `clip` are drawn: a line too long for the room left in
    /// `clip` is cut at a whole character, ending in an ellipsis when
    /// [`StyledText::with_ellipsis`] asked for one, and glyphs are cut at
    /// the clip's top and bottom. Returns how many cells were drawn.
    pub fn draw_text(
        &mut self,
        text: &StyledText,
        origin: Point,
        clip: Rect,
        theme: &Theme,
    ) -> usize {
        let metrics = self.metrics;
        let room = metrics.cols_in(clip.x + clip.width - origin.x);
        let fitted = text.fit(room);
        let runs: Vec<LineRun<'_>> = fitted
            .spans()
            .iter()
            .map(|span| LineRun {
                color: span.color.resolve(theme),
                face: Face {
                    bold: span.bold,
                    italic: span.italic,
                },
                text: &span.text,
                underline: span
                    .underline
                    .then(|| span.underline_color.unwrap_or(span.color).resolve(theme)),
            })
            .collect();
        let font = (metrics, self.run_style.clone());
        let area = self.cells_at(origin, fitted.width());
        let clip = match self.lands.mirrored {
            true => clip.mirrored(area.ends()),
            false => clip,
        };
        self.left_to_right(area, |frame| {
            frame.fill_backgrounds(&fitted, origin, clip, theme);
            lay_out_line(&runs, origin, font, Some(clip), frame.target());
        });
        fitted.width()
    }

    /// Fills the cells behind the spans of `text` that have a background, on
    /// the line whose first cell's top left corner is `origin`, inside
    /// `clip`.
    fn fill_backgrounds(&mut self, text: &StyledText, origin: Point, clip: Rect, theme: &Theme) {
        if text.spans().iter().all(|span| span.background.is_none()) {
            return;
        }
        let line: String = text.spans().iter().map(|span| span.text.as_str()).collect();
        let mut start = 0;
        for span in text.spans() {
            let bytes = start..start + span.text.len();
            start = bytes.end;
            let Some(background) = span.background else {
                continue;
            };
            for cells in bidi::spans(&line, &bytes) {
                let left = origin.x + cells.start as f32 * self.metrics.width;
                let area = self.cells_at(Point::new(left, origin.y), cells.len());
                if let Some(area) = area.intersection(&clip) {
                    self.fill_rect(area, background.resolve_rgba(theme));
                }
            }
        }
    }

    /// How high `paragraph` is when wrapped at `width` pixels in the
    /// proportional font, for laying it out before drawing it.
    pub fn measure_paragraph(&self, paragraph: &Paragraph, width: f32) -> f32 {
        let mut fonts = self.fonts.lock().unwrap_or_else(PoisonError::into_inner);
        paragraph::measure(&mut fonts, self.paragraph_font(), paragraph, width)
    }

    /// `paragraph` in this window's font, to measure while the frame is
    /// away, as [`Frame::measure_paragraph`] does.
    pub(crate) fn wrapped_text(&self, paragraph: Paragraph) -> WrappedText {
        WrappedText {
            font: self.paragraph_font(),
            fonts: Arc::clone(&self.fonts),
            paragraph,
        }
    }

    /// How wide `paragraph` is set on one line in the proportional font,
    /// unwrapped: the room a label needs, for laying it out before drawing
    /// it.
    pub fn paragraph_width(&self, paragraph: &Paragraph) -> f32 {
        let mut fonts = self.fonts.lock().unwrap_or_else(PoisonError::into_inner);
        paragraph::measure_line(&mut fonts, self.paragraph_font(), paragraph)
    }

    /// Draws `paragraph` in the proportional font, wrapped to `rect`'s
    /// width from its top left and clipped to it, its colors resolved
    /// through `theme`, links and underlined spans underlined. Returns
    /// where its lines and links landed, to hit test links in.
    pub fn draw_paragraph(
        &mut self,
        paragraph: &Paragraph,
        rect: Rect,
        theme: &Theme,
    ) -> ParagraphLayout {
        self.draw_paragraph_over(paragraph, rect, theme, |_| {})
    }

    /// Draws `paragraph` as [`Frame::draw_paragraph`] does, running `under`
    /// between its spans' backgrounds and its glyphs: a search match's or
    /// a selection's fill over the backgrounds and under the text.
    pub(crate) fn draw_paragraph_over(
        &mut self,
        paragraph: &Paragraph,
        rect: Rect,
        theme: &Theme,
        under: impl FnOnce(&mut Frame),
    ) -> ParagraphLayout {
        let font = self.paragraph_font();
        let mut shaped = {
            let mut fonts = self.fonts.lock().unwrap_or_else(PoisonError::into_inner);
            paragraph::lay_out(&mut fonts, font, paragraph, rect, theme)
        };
        // Inside `with_font`, text of the window's size is the scope's size,
        // as it was measured: the renderer would draw the window font's.
        // So too is text drawn at an interface size apart from the window
        // font's.
        if self.run_style.size.is_some() || self.ui_ratio != 1.0 {
            let size = Some(self.ui_font_size().to_bits());
            for run in shaped
                .segments
                .iter_mut()
                .flat_map(|segment| &mut segment.runs)
            {
                run.style.size = run.style.size.or(size);
            }
        }
        let backgrounds = DrawPhases {
            fills: shaped.fills,
            ..DrawPhases::default()
        };
        self.left_to_right(rect, |frame| backgrounds.append_to(frame.target()));
        under(self);
        let glyphs = DrawPhases {
            decorations: shaped.decorations,
            text: shaped.segments,
            ..DrawPhases::default()
        };
        self.left_to_right(rect, |frame| glyphs.append_to(frame.target()));
        shaped.layout
    }

    /// Where `paragraph` would land drawn by [`Frame::draw_paragraph`] in
    /// `rect`, without drawing it: for hit testing and placing a caret or
    /// a selection in text laid out but not on screen.
    pub fn paragraph_layout(&self, paragraph: &Paragraph, rect: Rect) -> ParagraphLayout {
        let mut fonts = self.fonts.lock().unwrap_or_else(PoisonError::into_inner);
        paragraph::layout_of(&mut fonts, self.paragraph_font(), paragraph, rect)
    }

    /// A [`ParagraphMeasurer`] in this window's font and scale factor, to
    /// measure and lay out paragraphs on another thread exactly as
    /// [`Frame::measure_paragraph`] and [`Frame::paragraph_layout`] do
    /// here. Making one is cheap but for the first in a process.
    pub fn paragraph_measurer(&self) -> ParagraphMeasurer {
        ParagraphMeasurer::new(self.paragraph_font())
    }

    /// The proportional font paragraphs are drawn in: the window font's
    /// size, line height, and weights.
    pub(crate) fn paragraph_font(&self) -> ParagraphFont {
        ParagraphFont {
            line_height: self.ui_line_height(),
            mirrored: self.lands.mirrored,
            scale_factor: self.scale_factor as f32,
            size: self.ui_font_size(),
            weights: self.ui_weights,
        }
    }

    /// Sets proportional text `size` physical pixels high, at `weights`,
    /// in lines `line_ratio` times its size (`None` for the cell's height
    /// scaled as the size is): the window's [`UiFont`](crate::UiFont).
    /// Kept as a share of the window font's size, so [`Frame::with_font`]
    /// and a scaled view scale proportional text with their cells.
    pub(crate) fn set_ui_font(&mut self, size: f32, weights: FaceWeights, line_ratio: Option<f32>) {
        self.ui_ratio = match self.font_size > 0.0 {
            true => size / self.font_size,
            false => 1.0,
        };
        self.ui_weights = weights;
        self.ui_line_ratio = line_ratio;
    }

    /// How tall a line of proportional text is here, in whole physical
    /// pixels: its [`UiFont`](crate::UiFont)'s line, which is a cell's
    /// height while the interface font is the window font's size. A label,
    /// a page's text, and a proportional list's row are a line tall.
    pub fn ui_line_height(&self) -> f32 {
        let line = match self.ui_line_ratio {
            Some(ratio) => self.ui_font_size() * ratio,
            None => self.metrics.height * self.ui_ratio,
        };
        line.round().max(1.0)
    }

    /// One unit of the space around labels set in `font` here, in whole
    /// physical pixels: a cell's width on the grid, about as wide in the
    /// proportional font, scaled with its size. Widgets count their gaps,
    /// paddings, and indents in it
    /// ([`label_space`](crate::widgets::label_space)).
    pub(crate) fn label_space_in(&self, font: LabelFont) -> f32 {
        match font {
            LabelFont::Cells => self.metrics.width,
            LabelFont::Proportional => (self.ui_font_size() * SPACE_EM).round().max(1.0),
        }
    }

    /// The size proportional text is drawn at here, in physical pixels.
    fn ui_font_size(&self) -> f32 {
        self.font_size * self.ui_ratio
    }

    /// Draws a box over `rect` in `style`: its shadow, then its fill with
    /// its corners rounded, then its border, over what was drawn before
    /// and under what is drawn after. A style with no radius, border, or
    /// shadow fills `rect` exactly as a plain fill does.
    pub fn draw_box(&mut self, rect: Rect, style: &BoxStyle) {
        let radius = style.corner_radius;
        if self.in_overlay {
            let landed = self.lands.rect(rect);
            self.popup_places.get_mut().note_corners(landed, radius);
        }
        if let Some(shadow) = style.shadow {
            if self.in_overlay {
                let offset = shadow.offset.x.abs().max(shadow.offset.y.abs());
                self.popup_places
                    .get_mut()
                    .note_shadow(shadow.blur + offset);
            }
            let moved = Rect::new(
                rect.x + shadow.offset.x,
                rect.y + shadow.offset.y,
                rect.width,
                rect.height,
            );
            self.target().push_fill(Quad {
                blur: shadow.blur,
                radius,
                ..Quad::solid(moved, shadow.color)
            });
        }
        self.target().push_fill(Quad {
            border: style.border,
            radius,
            ..Quad::solid(rect, style.fill)
        });
    }

    /// Draws the box `style` describes over `rect` with what `draw` draws
    /// inside it, as [`Frame::open_box`] and [`Frame::close_box`] around
    /// `draw` do: nothing drawn inside can cover the border or show past a
    /// rounded corner.
    pub fn boxed(&mut self, rect: Rect, style: &BoxStyle, draw: impl FnOnce(&mut Frame)) {
        let open = self.open_box(rect, style);
        draw(self);
        self.close_box(open);
    }

    /// Draws the shadow and fill of the box `style` describes over `rect`
    /// in the current layer, and opens it: what the layer gets until
    /// [`Frame::close_box`] closes it is kept inside the border by a clip
    /// with the box's inner corners ([`Frame::clipped_rounded`]), and the
    /// border is drawn over it then. So a popup or a card can fill its
    /// header or a row edge to edge, as a closure ([`Frame::boxed`]) or
    /// across code that draws in steps. Boxes nest; close the inner first.
    pub fn open_box(&mut self, rect: Rect, style: &BoxStyle) -> OpenBox {
        self.draw_box(
            rect,
            &BoxStyle {
                border: None,
                ..*style
            },
        );
        OpenBox {
            closed: false,
            in_overlay: self.in_overlay,
            marks: self.target().marks(),
            rect,
            style: *style,
        }
    }

    /// Closes the box `open` opened: clips what its layer got since to the
    /// inside of its border, rounded, then draws the border over it.
    pub fn close_box(&mut self, mut open: OpenBox) {
        open.closed = true;
        let (in_overlay, marks, rect, style) = (open.in_overlay, open.marks, open.rect, open.style);
        let width = style.border.map_or(0.0, |border| border.width.max(0.0));
        let inside = Rect::new(
            rect.x + width,
            rect.y + width,
            (rect.width - 2.0 * width).max(0.0),
            (rect.height - 2.0 * width).max(0.0),
        );
        let radius = (style.corner_radius - width).max(0.0);
        let was_in_overlay = mem::replace(&mut self.in_overlay, in_overlay);
        self.target().round_clip_since(marks, inside, radius);
        if style.border.is_some() {
            self.draw_box(
                rect,
                &BoxStyle {
                    fill: Rgba::new(0, 0, 0, 0),
                    shadow: None,
                    ..style
                },
            );
        }
        self.in_overlay = was_in_overlay;
    }

    /// Draws a control's `look` over `rect`: its fill, then its state
    /// layer blended over the fill, then its outline, over what was drawn
    /// before. A look at rest with no fill draws nothing.
    pub fn draw_look(&mut self, rect: Rect, look: &Look) {
        let shape = |fill: Rgba, border: Option<Border>| BoxStyle {
            border,
            corner_radius: look.corner_radius,
            fill,
            shadow: None,
        };
        if let Some(fill) = look.fill {
            self.draw_box(rect, &shape(Rgba::from(fill), None));
        }
        if let Some(layer) = look.layer {
            self.draw_box(rect, &shape(layer, None));
        }
        if look.border.is_some() {
            self.draw_box(rect, &shape(Rgba::new(0, 0, 0, 0), look.border));
        }
    }

    /// Draws `image` stretched over `rect`; [`Image::fit`] gives the rect
    /// that keeps its shape. Like every draw, it paints over what was
    /// drawn before it and under what is drawn after: fill a highlight
    /// after the image to mark part of it.
    pub fn draw_image(&mut self, image: &Image, rect: Rect) {
        self.draw_image_as(image, rect, ImageDraw::default());
    }

    /// Draws `image` over `rect` as [`Frame::draw_image`] does, turned,
    /// mirrored, and sampled as `style` says: an image viewer's rotation,
    /// or sharp pixels at a high zoom.
    pub fn draw_image_as(&mut self, image: &Image, rect: Rect, style: ImageDraw) {
        self.target().push_picture(PictureDraw {
            style,
            ..picture_of(PictureSource::Image(image.clone()), rect, None)
        });
    }

    /// Draws `texture`, which the app renders into, stretched over `rect`
    /// as [`Frame::draw_image`] draws an image: what the texture holds once
    /// the work submitted before this frame is done. To show part of it,
    /// draw it over the whole rect it would fill inside
    /// [`Frame::clipped`] to the part.
    pub fn draw_texture(&mut self, texture: &GpuTexture, rect: Rect) {
        self.picture(PictureSource::Texture(texture.clone()), rect, None);
    }

    /// Draws `svg` in its own colors, rasterized to fill `rect` (rounded to
    /// whole pixels) keeping its shape, centered in the room left.
    pub fn draw_svg(&mut self, svg: &Svg, rect: Rect) {
        self.picture(PictureSource::Svg(svg.clone()), rect, None);
    }

    /// Draws `icon` over `rect`, placed as [`Frame::draw_svg`] places a
    /// document: in `ink`, the color of the words beside it, unless the
    /// icon says otherwise. Whether there was an icon to draw: a name may
    /// be missing from the app's set ([`Frame::set_icons`]).
    pub fn draw_icon(
        &mut self,
        icon: impl Into<AnyIcon>,
        rect: Rect,
        theme: &Theme,
        ink: Rgb,
    ) -> bool {
        let found = self.find_icon(&icon.into(), theme);
        if let Some(found) = &found {
            self.draw_found_icon(found, rect, theme, ink);
        }
        found.is_some()
    }

    /// Takes the app's named icons for what is drawn from here on. An
    /// [`Application`](crate::Application) calls it before it draws; a view
    /// app gives them from [`App::icons`](crate::App::icons) instead.
    pub fn set_icons(&mut self, icons: &IconSet) {
        self.icons = icons.clone();
    }

    /// The artwork of `icon` as it is drawn in this window with `theme`;
    /// `None` for a name the app's set lacks, noted for a test to find.
    pub(crate) fn find_icon(&mut self, icon: &AnyIcon, theme: &Theme) -> Option<FoundIcon> {
        let (svg, own_colors) = match &icon.source {
            IconSource::Named(name) => {
                let Some(svg) = self.icons.get_in(name, theme.is_light()) else {
                    #[cfg(any(test, feature = "testing"))]
                    self.missing_icons.insert(name.to_string());
                    return None;
                };
                (svg.clone(), self.icons.is_colored(name))
            }
            IconSource::Own(icon) if self.is_mirrored() => (icon.mirrored().svg().clone(), false),
            IconSource::Own(icon) => (icon.svg().clone(), false),
            IconSource::Svg(svg) => (svg.clone(), false),
        };
        let paint = match icon.paint {
            IconPaint::Beside if own_colors => IconPaint::Colored,
            paint => paint,
        };
        Some(FoundIcon { paint, svg })
    }

    /// Draws `icon` over `rect` as [`Frame::draw_icon`] does.
    pub(crate) fn draw_found_icon(
        &mut self,
        icon: &FoundIcon,
        rect: Rect,
        theme: &Theme,
        ink: Rgb,
    ) {
        match icon.paint {
            IconPaint::Beside => self.draw_tinted_svg(&icon.svg, rect, ink),
            IconPaint::Colored => self.draw_svg(&icon.svg, rect),
            IconPaint::Tinted(tint) => self.draw_tinted_svg(&icon.svg, rect, theme.color(tint)),
        }
    }

    /// Draws `svg`, a one-color document, as [`Frame::draw_svg`] does but
    /// every pixel in `color`, keeping only its shape and its edges'
    /// softness.
    pub(crate) fn draw_tinted_svg(&mut self, svg: &Svg, rect: Rect, color: Rgb) {
        self.picture(PictureSource::Svg(svg.clone()), rect, Some(color));
    }

    /// Draws misty's own `icon` in `color` over `rect` as
    /// [`Frame::draw_tinted_svg`] does, one that points along the line
    /// turned around with its window.
    pub(crate) fn draw_own_icon(&mut self, icon: Icon, rect: Rect, color: Rgb) {
        let icon = match self.is_mirrored() {
            true => icon.mirrored(),
            false => icon,
        };
        self.draw_tinted_svg(icon.svg(), rect, color);
    }

    /// Draws misty's own `icon` in the middle of `button`, a small button or
    /// one on a bar, at [`ICON_SIZE`].
    pub(crate) fn draw_button_icon(&mut self, icon: Icon, button: Rect, color: Rgb) {
        let side = icon::logical(ICON_SIZE, self.scale_factor());
        self.draw_own_icon(icon, icon::centered(button, side), color);
    }

    /// Draws misty's own `icon` in the middle of `area`, sized to stand on a
    /// line of the window's text ([`Frame::line_icon_side`]).
    pub(crate) fn draw_line_icon(&mut self, icon: Icon, area: Rect, color: Rgb) {
        self.draw_own_icon(icon, icon::centered(area, self.line_icon_side()), color);
    }

    /// The side of the square of an icon on a line of the window's text.
    pub(crate) fn line_icon_side(&self) -> f32 {
        icon::line_side(self.metrics.height)
    }

    /// Runs `draw` with what it draws in the current layer kept inside
    /// `clip`: fills and decorations cut to it, text and pictures clipped
    /// to it, and what lies wholly outside dropped. What `draw` puts in the overlay from the base layer is not
    /// clipped, so a popup opened inside a clipped view still shows whole.
    pub fn clipped(&mut self, clip: Rect, draw: impl FnOnce(&mut Frame)) {
        self.then_since(draw, |layer, marks| layer.clip_since(marks, clip));
    }

    /// Runs `draw` as [`Frame::clipped`] does, with the clip's corners
    /// rounded by `radius` pixels: fills, boxes, paths, and pictures are cut
    /// along the curve, antialiased, so nothing square shows past a rounded
    /// box drawn around them. Text is kept out of the corners' squares,
    /// as glyphs cannot be cut along a curve. A clip inside a turned
    /// transform is not rounded.
    pub fn clipped_rounded(&mut self, clip: Rect, radius: f32, draw: impl FnOnce(&mut Frame)) {
        self.then_since(draw, |layer, marks| {
            layer.round_clip_since(marks, clip, radius);
        });
    }

    /// Runs `draw` with the alpha of everything it draws in the current
    /// layer multiplied by `opacity` (0 to 1): boxes, borders, paths,
    /// pictures, icons, and text, for fades and crossfades. Each shape is
    /// faded on its own, so where two overlap inside, the lower shows
    /// through the upper. Nested calls multiply.
    pub fn with_opacity(&mut self, opacity: f32, draw: impl FnOnce(&mut Frame)) {
        self.then_since(draw, |layer, marks| layer.fade_since(marks, opacity));
    }

    /// Runs `draw` with the pictures it draws in the current layer (images,
    /// SVGs, textures) meeting what is under them by `blend`, as a
    /// highlight multiplied into a page keeps the text under it dark. Boxes,
    /// paths, and text are laid over as ever. The innermost call wins.
    pub fn with_blend(&mut self, blend: Blend, draw: impl FnOnce(&mut Frame)) {
        self.then_since(draw, |layer, marks| layer.blend_since(marks, blend));
    }

    /// Runs `draw` with everything it draws in the current layer moved by
    /// `offset` pixels (right and down), clips included, for a panel
    /// sliding in or a page turning. Only what is drawn moves: a widget
    /// still takes the pointer where it was laid out, so slide content in
    /// and out while it is not meant to be clicked, or lay it out at the
    /// moved place instead. Paths move with it after any
    /// [`Frame::with_transform`].
    pub fn translated(&mut self, offset: Point, draw: impl FnOnce(&mut Frame)) {
        self.then_since(draw, |layer, marks| {
            layer.translate_since(marks, offset.x, offset.y);
        });
    }

    /// Which side what is drawn now starts from: the theme's
    /// ([`Theme::direction`]) in a [`view`](crate::view) tree, and the left
    /// inside [`Frame::left_to_right`] and in an
    /// [`Application`](crate::Application) that draws its frames itself.
    ///
    /// From the right, everything is turned around once the tree is drawn,
    /// text and pictures only moved, so a widget draws, and is told where
    /// the pointer is, as if it started from the left.
    pub fn direction(&self) -> LayoutDirection {
        match self.lands.mirrored {
            true => LayoutDirection::RightToLeft,
            false => LayoutDirection::LeftToRight,
        }
    }

    /// Whether what is drawn now is turned around once it is done.
    pub(crate) fn is_mirrored(&self) -> bool {
        self.lands.mirrored
    }

    /// Runs `draw`, which draws in `area`, with what it draws left as it is
    /// in a window laid out from right to left: a check mark, a ruler, a
    /// chart, which are the same in every language. `area` itself is where
    /// it was laid out, and a point of the pointer in it is still counted
    /// from the side the window starts from.
    pub fn left_to_right<R>(&mut self, area: Rect, draw: impl FnOnce(&mut Frame) -> R) -> R {
        match self.lands.mirrored {
            true => self.mirrored(area, draw),
            false => draw(self),
        }
    }

    /// Runs `draw` with everything it draws and describes to screen readers
    /// mirrored about the middle of `area` once it is done.
    pub(crate) fn mirrored<R>(&mut self, area: Rect, draw: impl FnOnce(&mut Frame) -> R) -> R {
        let ends = area.ends();
        let outer = self.lands;
        self.lands = outer.mirrored(ends);
        let (base, overlay) = (self.draw.marks(), self.overlay.marks());
        let described = self.access.len();
        #[cfg(any(test, feature = "testing"))]
        let pressables = self.pressables.len();
        let drawn = draw(self);
        self.lands = outer;
        if let Some(mirror) = Mirror::new(ends, self.transform) {
            self.draw.mirror_since(base, mirror);
            self.overlay.mirror_since(overlay, mirror);
            self.access.move_since(described, |rect| mirror.rect(rect));
            #[cfg(any(test, feature = "testing"))]
            for (rect, _, _) in self.pressables.iter_mut().skip(pressables) {
                *rect = mirror.rect(*rect);
            }
        }
        drawn
    }

    /// Asks for `request`, a popup that the window has room for only at
    /// `inside`, both as drawn now, and gives where it is outside, as
    /// [`PopupPlaces::place`] does.
    pub(crate) fn place_popup(&self, request: PopupRequest, inside: Rect) -> Option<Rect> {
        let request = PopupRequest {
            anchor: self.lands.rect(request.anchor),
            from_right: self.lands.mirrored,
            ..request
        };
        let inside = self.lands.rect(inside);
        let placed = self.popup_places.borrow_mut().place(request, inside);
        placed.map(|rect| self.lands.rect_at(rect))
    }

    /// Runs `draw` with everything it draws going to the overlay: painted
    /// over the whole base layer, whenever it is drawn, and in the order
    /// drawn among the rest of the overlay. Popups, menus, and tooltips
    /// draw here. Returns what `draw` does.
    pub fn overlay<R>(&mut self, draw: impl FnOnce(&mut Frame) -> R) -> R {
        let was_in_overlay = self.in_overlay;
        self.in_overlay = true;
        let drawn = draw(self);
        self.in_overlay = was_in_overlay;
        drawn
    }

    /// Runs `draw` as its own overlay layer: base draws inside `draw` land
    /// on the overlay first, and any nested [`Frame::overlay`] draws (such
    /// as a control's open dropdown) are appended on top once `draw`
    /// finishes, unclipped by any [`Frame::clipped`] inside `draw`.
    pub(crate) fn overlay_layer(&mut self, draw: impl FnOnce(&mut Frame)) {
        let mut layer_base = DrawList::default();
        let mut layer_popups = DrawList::default();
        layer_base.set_transform(self.transform);
        layer_popups.set_transform(self.transform);
        let outer_draw = mem::replace(&mut self.draw, layer_base);
        let outer_overlay = mem::replace(&mut self.overlay, layer_popups);
        let was_in_overlay = self.in_overlay;
        self.in_overlay = false;
        draw(self);
        self.in_overlay = was_in_overlay;
        let layer_base = mem::replace(&mut self.draw, outer_draw);
        let layer_popups = mem::replace(&mut self.overlay, outer_overlay);
        self.overlay.append(layer_base);
        self.overlay.append(layer_popups);
    }

    /// Fills the area inside `path` with `paint` (a theme color, or a
    /// [`LinearGradient`](crate::LinearGradient)), its edges antialiased,
    /// moved by the transforms of the [`Frame::with_transform`] calls it
    /// is inside. Like every draw, it is painted over what was drawn before
    /// it and under what is drawn after, kept inside a [`Frame::clipped`]
    /// clip, and in the overlay inside [`Frame::overlay`].
    pub fn fill_path(&mut self, path: &VectorPath, paint: impl Into<Paint>) {
        let draw = tessellate::fill(path, paint.into(), self.transform);
        self.push_path(draw);
    }

    /// Draws `path`'s outline as `stroke` says (width, joins, caps,
    /// dashes) with `paint`, as [`Frame::fill_path`] fills. A transform
    /// scales the width and dashes by how much it scales lengths (exactly
    /// for rotations and uniform scales). A one-pixel line is crisp when it
    /// runs along pixel centers (`x.5`), as with any antialiased renderer.
    pub fn stroke_path(&mut self, path: &VectorPath, stroke: &Stroke, paint: impl Into<Paint>) {
        let draw = tessellate::stroke(path, stroke, paint.into(), self.transform);
        self.push_path(draw);
    }

    /// Strokes `path` and fills an arrowhead `head` pixels long at its end
    /// ([`VectorPath::arrowhead`]), both with `paint`: a diagram's or a graph's
    /// edge. The line stops inside the head, so its end never shows past
    /// the tip; its open ends are cut square.
    pub fn draw_arrow(
        &mut self,
        path: &VectorPath,
        stroke: &Stroke,
        paint: impl Into<Paint>,
        head: f32,
    ) {
        let paint = paint.into();
        let Some(arrowhead) = path.arrowhead(head) else {
            return;
        };
        let shaft = path.trimmed_end(head * ARROW_SHAFT_INSIDE_HEAD);
        let stroke = stroke.clone().with_cap(LineCap::Butt);
        self.stroke_path(&shaft, &stroke, paint.clone());
        self.fill_path(&arrowhead, paint);
    }

    /// The font words are set in here: what [`Frame::with_label_font`]
    /// asked for while it runs, else `theme`'s (proportional unless the
    /// theme says otherwise). Every widget asks this before setting a word.
    pub fn label_font(&self, theme: &Theme) -> LabelFont {
        self.label_font.unwrap_or(theme.label_font)
    }

    /// Runs `draw` with every word its widgets set in `font`, whatever the
    /// theme says: [`LabelFont::Cells`] for a part that must line up on
    /// the cell grid, such as code or a key, and [`LabelFont::Proportional`]
    /// to keep a part in the proportional font under the grid look.
    pub fn with_label_font(&mut self, font: LabelFont, draw: impl FnOnce(&mut Frame)) {
        let outer = self.label_font.replace(font);
        draw(self);
        self.label_font = outer;
    }

    /// Runs `draw` as if the window's font were `font`: its cells are
    /// [`Frame::cell_metrics_of`] `font` in size, and the text it draws on
    /// them, the proportional text sized by the window font, and every
    /// widget laid out by them take `font`'s size, and the cell grid its
    /// family. For a part of the window set in smaller type than the rest,
    /// such as a status bar beside a terminal's text.
    pub fn with_font(&mut self, font: &Font, draw: impl FnOnce(&mut Frame)) {
        let size = font.physical_size(self.scale_factor);
        let style = RunStyle {
            family: Some(match font.family() {
                Some(family) => FontFamily::Named(family.to_owned()),
                None => FontFamily::Monospace,
            }),
            size: Some(size.to_bits()),
            ..RunStyle::default()
        };
        let metrics = self.cell_metrics_of(font);
        let outer = (
            std::mem::replace(&mut self.metrics, metrics),
            std::mem::replace(&mut self.font_size, size),
            std::mem::replace(&mut self.run_style, style),
        );
        draw(self);
        (self.metrics, self.font_size, self.run_style) = outer;
    }

    /// Runs `draw` with the text it draws, and the cells it lays out,
    /// `scale` times the size they are now, in the same family: for a
    /// view zoomed in on its text, such as a table's cells. The cells are
    /// the current ones scaled, whole pixels high, rather than measured
    /// again.
    pub(crate) fn with_text_scale(&mut self, scale: f32, draw: impl FnOnce(&mut Frame)) {
        let size = self.font_size * scale;
        let metrics = CellMetrics {
            baseline: (self.metrics.baseline * scale).round(),
            height: (self.metrics.height * scale).round().max(1.0),
            width: self.metrics.width * scale,
        };
        let style = RunStyle {
            size: Some(size.to_bits()),
            ..self.run_style.clone()
        };
        let outer = (
            std::mem::replace(&mut self.metrics, metrics),
            std::mem::replace(&mut self.font_size, size),
            std::mem::replace(&mut self.run_style, style),
        );
        draw(self);
        (self.metrics, self.font_size, self.run_style) = outer;
    }

    /// Runs `draw` with `transform` moving everything it draws, in the
    /// base layer and the overlay alike: boxes (fills, borders, rounded
    /// corners, shadows), vector paths, text (cells, labels, styled text,
    /// paragraphs), and pictures (images, SVG documents, icons, app
    /// textures), each turned, scaled, mirrored, and moved about the
    /// origin, after any transform already in effect: inside
    /// `with_transform(Transform::translate(x, y), ..)`, a nested
    /// `with_transform(Transform::rotate(a), ..)` rotates what it draws
    /// about the origin, then moves it by `x, y`. To turn a shape about its
    /// own center `(cx, cy)`, move the center to the origin, turn, and move
    /// it back:
    ///
    /// ```
    /// use misty::{Frame, Point, Rect, Rgb, Transform};
    ///
    /// fn draw_turned_card(frame: &mut Frame, card: Rect, angle: f32) {
    ///     let (cx, cy) = (card.x + card.width / 2.0, card.y + card.height / 2.0);
    ///     let about_center = Transform::translate(-cx, -cy)
    ///         .then(Transform::rotate(angle))
    ///         .then(Transform::translate(cx, cy));
    ///     frame.with_transform(about_center, |frame| {
    ///         frame.fill_rect(card, Rgb::new(40, 40, 48));
    ///         frame.clipped(card, |frame| {
    ///             let origin = Point::new(card.x + 8.0, card.y + 8.0);
    ///             frame.draw_plain_text("Title", origin, Rgb::new(230, 230, 230));
    ///         });
    ///     });
    /// }
    ///
    /// // A press at `pointer` lands on the card when its point in the
    /// // card's own coordinates does.
    /// fn hits_card(pointer: Point, card: Rect, about_center: Transform) -> bool {
    ///     about_center
    ///         .inverse()
    ///         .is_some_and(|inverse| card.contains(inverse.apply(pointer)))
    /// }
    /// ```
    ///
    /// A transform that only moves draws everything exactly as
    /// [`Frame::translated`] would. Under any other, boxes and pictures
    /// keep antialiased edges, borders, radii, and blurs scale with the
    /// box, and text is rasterized at the size it is scaled to, then
    /// turned and sampled smoothly: a little softer than upright text,
    /// whose glyphs land on whole pixels.
    ///
    /// A [`Frame::clipped`] clip set inside the transform is in the
    /// transform's coordinates and turns with what it clips, its edges
    /// antialiased; one set outside stays an upright rectangle in the
    /// window. A clip set between two nested transforms clips what the
    /// inner one draws exactly when the inner one only moves, scales,
    /// mirrors, or turns by quarter turns; when it turns by another angle,
    /// such a clip is widened to its upright bounds in the window, though
    /// paths are still cut along its turned edges.
    ///
    /// Only drawing is moved: a widget still takes the pointer where it was
    /// laid out. To hit test a turned shape, map the pointer back into its
    /// coordinates with the transform's [`Transform::inverse`] and test it
    /// there, as `hits_card` does. Screen readers are given the upright
    /// bounds of the moved rectangle a [`Frame::access`] call inside names.
    pub fn with_transform(&mut self, transform: Transform, draw: impl FnOnce(&mut Frame)) {
        let outer = self.transform;
        self.set_transform(transform.then(outer));
        draw(self);
        self.set_transform(outer);
    }

    /// Makes `transform` the one everything is drawn through from now on.
    fn set_transform(&mut self, transform: Transform) {
        self.transform = transform;
        self.draw.set_transform(transform);
        self.overlay.set_transform(transform);
    }

    /// Runs `draw`, then `apply` to the layer it started in with that
    /// layer's lengths from before, so `apply` reaches just what `draw`
    /// added there: what [`Frame::clipped`], [`Frame::with_opacity`], and
    /// [`Frame::translated`] share.
    fn then_since(
        &mut self,
        draw: impl FnOnce(&mut Frame),
        apply: impl FnOnce(&mut DrawList, DrawMarks),
    ) {
        let in_overlay = self.in_overlay;
        let marks = self.target().marks();
        draw(self);
        let layer = match in_overlay {
            true => &mut self.overlay,
            false => &mut self.draw,
        };
        apply(layer, marks);
    }

    /// Adds a tessellated path to the current layer.
    fn push_path(&mut self, draw: Option<PathDraw>) {
        if let Some(draw) = draw {
            self.target().push_path(draw);
        }
    }

    /// Adds a picture of `source` over `rect`, tinted `tint`.
    fn picture(&mut self, source: PictureSource, rect: Rect, tint: Option<Rgb>) {
        self.target().push_picture(picture_of(source, rect, tint));
    }

    /// The layer drawing goes to now.
    fn target(&mut self) -> &mut DrawList {
        match self.in_overlay {
            true => &mut self.overlay,
            false => &mut self.draw,
        }
    }
}

// ========================================================================
// OpenBox Implementations
// ========================================================================

impl Drop for OpenBox {
    fn drop(&mut self) {
        // Not while a panic unwinds, which a second panic would abort.
        debug_assert!(
            self.closed || std::thread::panicking(),
            "a box opened over {:?} was dropped without `Frame::close_box`: it has no border",
            self.rect
        );
    }
}

// ========================================================================
// Functions
// ========================================================================

/// A picture of `source` over `rect`, tinted `tint`, as it is, uncropped
/// and unfaded.
fn picture_of(source: PictureSource, rect: Rect, tint: Option<Rgb>) -> PictureDraw {
    PictureDraw {
        blend: Blend::Over,
        crop: None,
        opacity: 1.0,
        rect,
        round_clip: None,
        source,
        style: ImageDraw::default(),
        tint,
        transform: None,
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

    use super::super::access;
    use super::*;
    use crate::app::offscreen;
    use crate::base::cell::{Cell, CellBuffer, CellColor, CellStyle};
    use crate::base::color::Rgb;
    use crate::base::look::{Interaction, Role};
    use crate::base::styled::{Span, TextColor};
    use crate::base::theme::ThemeToken;
    use crate::render::paragraph::Paragraph;
    use crate::testing::own_icons;

    #[test]
    fn test_a_drawn_look_lands_on_the_color_its_over_says() {
        for theme in [Theme::dark(), Theme::light()] {
            let hovered = Interaction {
                hover: 1.0,
                ..Interaction::default()
            };
            let looks = [
                theme.look(Role::Quiet, hovered, 1.0),
                theme.look(Role::Control, hovered, 1.0),
            ];
            for look in looks {
                let Some(snapshot) = offscreen::render(40, 40, |frame| {
                    frame.fill_rect(Rect::new(0.0, 0.0, 40.0, 40.0), theme.background);
                    frame.draw_look(Rect::new(0.0, 0.0, 40.0, 40.0), &look);
                }) else {
                    return;
                };
                snapshot.assert_pixel(20.0, 20.0, look.over(theme.background), "lit");
            }
        }
    }

    #[test]
    fn test_text_inside_a_rounded_clip_stays_out_of_its_corners() {
        let theme = Theme::dark();
        let blocks = "\u{2588}".repeat(40);
        let text = StyledText::from(Span::new(blocks, TextColor::Token(ThemeToken::Foreground)));
        let clip = Rect::new(0.0, 0.0, 200.0, 60.0);
        let Some(snapshot) = offscreen::render(200, 60, |frame| {
            frame.clear(Rgba::from(theme.background));
            frame.clipped_rounded(clip, 12.0, |frame| {
                frame.draw_text(&text, Point::new(0.0, 0.0), clip, &theme);
            });
        }) else {
            return;
        };
        let ink = TextColor::Token(ThemeToken::Foreground).resolve(&theme);
        snapshot.assert_pixel(100.0, 4.0, ink, "the text along the top edge");
        snapshot.assert_pixel(1.0, 3.0, theme.background, "the corner left clear");
    }

    #[test]
    fn test_a_span_s_background_fills_its_own_cells_inside_the_clip() {
        const MARK: Rgba = Rgba::new(1, 2, 3, u8::MAX);
        let theme = Theme::dark();
        let line = |before: &str| {
            StyledText::plain(before, ThemeToken::Foreground.into())
                .with(Span::new("found", ThemeToken::Foreground.into()).background(MARK))
        };
        let fills = |text: &StyledText, cols: f32| -> Vec<Rect> {
            let mut frame = offscreen::plain_frame(400, 100);
            let CellMetrics { height, width, .. } = frame.cell_metrics();
            let clip = Rect::new(0.0, 0.0, cols * width, height);
            frame.draw_text(text, Point::new(0.0, 0.0), clip, &theme);
            let quads = frame.draw.quads();
            let quads = quads.filter(|quad| quad.color == MARK);
            quads
                .map(|quad| Rect::new(quad.rect.x / width, 0.0, quad.rect.width / width, 1.0))
                .collect()
        };
        let cells = |start: f32, count: f32| vec![Rect::new(start, 0.0, count, 1.0)];
        assert_eq!(fills(&line("ab "), 20.0), cells(3.0, 5.0));
        assert_eq!(fills(&line("日 "), 20.0), cells(3.0, 5.0), "two cells wide");
        assert_eq!(
            fills(&line("ab "), 5.0),
            cells(3.0, 2.0),
            "cut with its text"
        );
        // Read from the right, the words after the Hebrew ones are at the left.
        let hebrew = Span::new("אבג ", ThemeToken::Foreground.into());
        let marked = Span::new("דה", ThemeToken::Foreground.into()).background(MARK);
        let turned = StyledText::from(hebrew).with(marked);
        assert_eq!(fills(&turned, 20.0), cells(0.0, 2.0));
    }

    #[test]
    fn test_styled_text_on_cells_is_underlined_in_its_span_s_underline_color() {
        let mut frame = offscreen::plain_frame(400, 200);
        let theme = Theme::dark();
        let text = StyledText::from(
            Span::new("spelt", TextColor::Token(ThemeToken::Foreground))
                .underline_color(ThemeToken::Danger),
        )
        .with(Span::new(" ok", TextColor::Token(ThemeToken::Foreground)).underlined());
        let clip = Rect::new(0.0, 0.0, 400.0, 200.0);
        frame.draw_text(&text, Point::new(0.0, 0.0), clip, &theme);
        let colors: Vec<Rgba> = frame
            .draw
            .decorations()
            .iter()
            .map(|quad| quad.color)
            .collect();
        let error = Rgba::from(TextColor::Token(ThemeToken::Danger).resolve(&theme));
        let foreground = Rgba::from(TextColor::Token(ThemeToken::Foreground).resolve(&theme));
        assert_eq!(colors, [error, foreground]);
    }

    #[test]
    fn test_a_part_drawn_in_a_smaller_font_takes_its_cells_and_text_size_then_returns() {
        let mut frame = offscreen::plain_frame(400, 200);
        let label = Paragraph::plain("Status", TextColor::Token(ThemeToken::Foreground));
        let (cell, width) = (frame.cell_metrics(), frame.paragraph_width(&label));
        let small = Font::new(11.0);
        let mut inside = None;
        frame.with_font(&small, |frame| {
            inside = Some((frame.cell_metrics(), frame.paragraph_width(&label)));
        });
        let (small_cell, small_width) = inside.expect("drawn");
        assert_eq!(small_cell, frame.cell_metrics_of(&small));
        assert!(small_cell.height < cell.height && small_width < width);
        assert_eq!(frame.cell_metrics(), cell, "the window's cells after");
        assert_eq!(frame.paragraph_width(&label), width, "and its text size");
    }

    #[test]
    fn test_the_ui_font_sizes_proportional_text_apart_from_the_cells() {
        let mut frame = offscreen::plain_frame(400, 200);
        let label = Paragraph::plain("Status", TextColor::Token(ThemeToken::Foreground));
        let (cell, width) = (frame.cell_metrics(), frame.paragraph_width(&label));
        let size = frame.font_size;
        frame.set_ui_font(size * 0.5, FaceWeights::DEFAULT, None);
        let half = frame.paragraph_width(&label);
        assert!(half < width * 0.6, "{half} against {width}");
        assert_eq!(frame.cell_metrics(), cell, "the cells keep the window font");
        // A part in a smaller font sets its proportional text at the same
        // share of that font.
        let small = Font::new(11.0);
        let mut inside = 0.0;
        frame.with_font(&small, |frame| inside = frame.paragraph_width(&label));
        assert!(inside < half, "{inside} against {half}");
    }

    #[test]
    fn test_a_ui_line_is_a_cell_until_the_ui_font_differs_or_sets_its_own() {
        let mut frame = offscreen::plain_frame(400, 200);
        let cell = frame.cell_metrics().height;
        assert_eq!(frame.ui_line_height(), cell, "the same size, a cell tall");
        let size = frame.font_size;
        frame.set_ui_font(size * 0.5, FaceWeights::DEFAULT, None);
        assert_eq!(
            frame.ui_line_height(),
            (cell * 0.5).round(),
            "half the size, half a cell"
        );
        frame.set_ui_font(size * 0.5, FaceWeights::DEFAULT, Some(2.0));
        assert_eq!(
            frame.ui_line_height(),
            size.round(),
            "its own ratio of its size"
        );
    }

    #[test]
    fn test_a_window_outline_lines_every_edge_unless_the_window_is_maximized() {
        let (fill, line) = (Rgb::new(10, 20, 30), Rgb::new(200, 100, 50));
        let drawn = |maximized: bool| {
            offscreen::render(100, 60, |frame| {
                frame.clear(Rgba::from(fill));
                frame.set_maximized(maximized);
                frame.draw_window_outline(line);
            })
        };
        let Some(outlined) = drawn(false) else {
            return;
        };
        for (x, y) in [(50.0, 0.0), (50.0, 59.0), (0.0, 30.0), (99.0, 30.0)] {
            outlined.assert_pixel(x, y, line, "an edge");
        }
        outlined.assert_pixel(50.0, 30.0, fill, "inside");
        let Some(maximized) = drawn(true) else {
            return;
        };
        maximized.assert_pixel(0.0, 30.0, fill, "no outline when maximized");
    }

    #[test]
    fn test_rounded_corners_are_cut_out_and_the_rest_left_as_drawn() {
        let fill = Rgb::new(200, 100, 50);
        let Some(snapshot) = offscreen::render(100, 60, |frame| {
            frame.clear(Rgba::from(fill));
            frame.set_corner_radius(10.0);
        }) else {
            return;
        };
        let cut = Rgb::new(0, 0, 0);
        for (x, y) in [(0.0, 0.0), (99.0, 0.0), (0.0, 59.0), (99.0, 59.0)] {
            snapshot.assert_pixel(x, y, cut, "a corner");
        }
        for (x, y) in [(50.0, 30.0), (50.0, 0.0), (0.0, 30.0), (10.0, 10.0)] {
            snapshot.assert_pixel(x, y, fill, "inside the rounded window");
        }
    }

    #[test]
    fn test_cells_in_another_font_take_its_size_and_carry_it_to_their_glyphs() {
        let mut frame = offscreen::plain_frame(400, 200);
        let big = Font::new(30.0);
        let metrics = frame.cell_metrics_of(&big);
        assert!(metrics.height > frame.cell_metrics().height, "{metrics:?}");
        let mut cells = CellBuffer::new(2, 1);
        let style = CellStyle {
            background: CellColor::Rgb(Rgb::new(1, 2, 3)),
            ..CellStyle::default()
        };
        cells.set(0, 0, Cell::new('a', style));
        cells.set(0, 1, Cell::new('b', style));
        frame.draw_cells_in(&cells, Point::new(0.0, 0.0), &big, &Theme::dark());
        let fill = frame.draw.fills().first().expect("the cells' background");
        assert_eq!(fill.rect.width, 2.0 * metrics.width);
        assert_eq!(fill.rect.height, metrics.height);
        let run = &frame.draw.text()[0].runs[0];
        assert_eq!(
            run.style.size,
            Some(big.physical_size(frame.scale_factor()).to_bits())
        );
    }

    #[test]
    fn test_a_font_s_own_line_height_sets_its_cells_height() {
        let frame = offscreen::plain_frame(400, 200);
        let font = Font::new(15.0).with_line_height(4.0 / 3.0);
        let size = font.physical_size(frame.scale_factor());
        let metrics = frame.cell_metrics_of(&font);
        assert_eq!(metrics.height, (size * 4.0 / 3.0).round());
        let shorter = frame.cell_metrics_of(&Font::new(15.0));
        assert_eq!(shorter.height, (size * 1.3).round(), "the default");
    }

    /// The side of the square frames the transform tests draw in.
    const SIDE: u32 = 120;

    /// The frames' center, which the transforms turn about.
    const CENTER: f32 = 60.0;

    const BACKGROUND: Rgb = Rgb::new(0, 0, 0);
    const INK: Rgb = Rgb::new(250, 250, 250);

    /// Turns by `radians` about the frames' center.
    fn turn_about_center(radians: f32) -> Transform {
        Transform::translate(-CENTER, -CENTER)
            .then(Transform::rotate(radians))
            .then(Transform::translate(CENTER, CENTER))
    }

    /// The 40 pixel square at the frames' center.
    fn center_square() -> Rect {
        Rect::new(CENTER - 20.0, CENTER - 20.0, 40.0, 40.0)
    }

    /// Checks `snapshot` shows the center square turned an eighth of a
    /// turn, a diamond: filled at its tips, clear at the square's corners.
    fn assert_diamond(snapshot: &offscreen::Snapshot, what: &str) {
        for (x, y) in [(60.0, 36.0), (84.0, 60.0), (60.0, 60.0), (40.0, 60.0)] {
            snapshot.assert_pixel(x, y, INK, what);
        }
        for (x, y) in [(43.0, 43.0), (77.0, 43.0), (43.0, 77.0), (77.0, 77.0)] {
            snapshot.assert_pixel(x, y, BACKGROUND, what);
        }
    }

    /// Whether `a` and `b`, frames `SIDE` pixels a side, match pixel for
    /// pixel.
    fn same_pixels(a: &offscreen::Snapshot, b: &offscreen::Snapshot) -> bool {
        (0..SIDE)
            .all(|y| (0..SIDE).all(|x| a.pixel(x as f32, y as f32) == b.pixel(x as f32, y as f32)))
    }

    #[test]
    fn test_a_boxed_box_keeps_square_contents_inside_its_rounded_border() {
        const BORDER: Rgb = Rgb::new(200, 40, 40);
        let rect = Rect::new(10.0, 10.0, 100.0, 100.0);
        let style = BoxStyle {
            border: Some(Border {
                color: Rgba::from(BORDER),
                width: 2.0,
            }),
            corner_radius: 20.0,
            fill: Rgba::from(BACKGROUND),
            shadow: None,
        };
        let Some(snapshot) = offscreen::render(SIDE, SIDE, |frame| {
            frame.boxed(rect, &style, |frame| frame.fill_rect(rect, INK));
        }) else {
            return;
        };
        snapshot.assert_pixel(60.0, 60.0, INK, "the contents inside");
        snapshot.assert_pixel(10.5, 60.0, BORDER, "the border over the contents");
        snapshot.assert_pixel(13.0, 13.0, BACKGROUND, "nothing past the rounded corner");
        snapshot.assert_pixel(16.0, 16.0, BORDER, "the border along the curve");
    }

    #[test]
    #[should_panic(expected = "dropped without `Frame::close_box`")]
    #[cfg(debug_assertions)]
    fn test_a_box_dropped_open_stops_a_debug_build() {
        let mut frame = offscreen::plain_frame(SIDE, SIDE);
        let style = BoxStyle {
            border: None,
            corner_radius: 4.0,
            fill: Rgba::from(INK),
            shadow: None,
        };
        drop(frame.open_box(Rect::new(0.0, 0.0, 10.0, 10.0), &style));
    }

    #[test]
    fn test_a_rounded_clip_cuts_fills_paths_and_pictures_along_its_corners() {
        let white = Image::from_rgba(1, 1, vec![250, 250, 250, 255]).expect("1x1");
        let clip = Rect::new(10.0, 10.0, 100.0, 100.0);
        type Draw = fn(&mut Frame, Rect, &Image);
        let kinds: [(&str, Draw); 3] = [
            ("a fill", |frame, rect, _| frame.fill_rect(rect, INK)),
            ("a path", |frame, rect, _| {
                frame.fill_path(&VectorPath::rect(rect), INK);
            }),
            ("a picture", |frame, rect, image| {
                frame.draw_image(image, rect)
            }),
        ];
        for (what, draw) in kinds {
            let Some(snapshot) = offscreen::render(SIDE, SIDE, |frame| {
                frame.clipped_rounded(clip, 20.0, |frame| draw(frame, clip, &white));
            }) else {
                return;
            };
            snapshot.assert_pixel(60.0, 60.0, INK, what);
            snapshot.assert_pixel(60.0, 10.0, INK, what);
            snapshot.assert_pixel(12.0, 12.0, BACKGROUND, what);
            snapshot.assert_pixel(107.0, 107.0, BACKGROUND, what);
        }
    }

    #[test]
    fn test_a_turned_box_fills_its_turned_area() {
        let Some(snapshot) = offscreen::render(SIDE, SIDE, |frame| {
            frame.with_transform(turn_about_center(FRAC_PI_4), |frame| {
                frame.fill_rect(center_square(), INK);
            });
        }) else {
            return;
        };
        assert_diamond(&snapshot, "a turned fill");
    }

    #[test]
    fn test_a_clip_set_inside_a_turn_turns_with_what_it_clips() {
        let everything = Rect::new(0.0, 0.0, SIDE as f32, SIDE as f32);
        let square = VectorPath::rect(everything);
        let fill = offscreen::render(SIDE, SIDE, |frame| {
            frame.with_transform(turn_about_center(FRAC_PI_4), |frame| {
                frame.clipped(center_square(), |frame| frame.fill_rect(everything, INK));
            });
        });
        let path = offscreen::render(SIDE, SIDE, |frame| {
            frame.with_transform(turn_about_center(FRAC_PI_4), |frame| {
                frame.clipped(center_square(), |frame| frame.fill_path(&square, INK));
            });
        });
        let (Some(fill), Some(path)) = (fill, path) else {
            return;
        };
        assert_diamond(&fill, "a fill cut by a turned clip");
        assert_diamond(&path, "a path cut by a turned clip");
    }

    #[test]
    fn test_a_clip_set_inside_a_turn_cuts_a_picture_along_its_turned_edges() {
        let everything = Rect::new(0.0, 0.0, SIDE as f32, SIDE as f32);
        let white = Image::from_rgba(1, 1, vec![250, 250, 250, 255]).expect("1x1");
        let Some(snapshot) = offscreen::render(SIDE, SIDE, |frame| {
            frame.with_transform(turn_about_center(FRAC_PI_4), |frame| {
                frame.clipped(center_square(), |frame| {
                    frame.draw_image(&white, everything)
                });
            });
        }) else {
            return;
        };
        assert_diamond(&snapshot, "a picture cut by a turned clip");
    }

    #[test]
    fn test_a_clip_set_inside_a_turn_cuts_turned_text() {
        let mut metrics = None;
        let Some(snapshot) = offscreen::render(SIDE, SIDE, |frame| {
            let cell = frame.cell_metrics();
            metrics = Some(cell);
            let origin = Point::new(CENTER - 4.0 * cell.width, CENTER - cell.height / 2.0);
            // Only the line's left half is kept, which the quarter turn
            // puts above the center.
            let left_half = Rect::new(origin.x, origin.y, 4.0 * cell.width, cell.height);
            frame.with_transform(turn_about_center(FRAC_PI_2), |frame| {
                frame.clipped(left_half, |frame| {
                    frame.draw_plain_text("MMMMMMMM", origin, INK);
                });
            });
        }) else {
            return;
        };
        let cell = metrics.expect("drawn");
        let left = CENTER - cell.height / 2.0;
        let kept_top = CENTER - 4.0 * cell.width;
        let kept = Rect::new(left, kept_top, cell.height, 4.0 * cell.width);
        let cut = Rect::new(left, CENTER + 1.0, cell.height, SIDE as f32 - CENTER - 1.0);
        assert!(snapshot.contains_color(kept, INK), "the kept half is drawn");
        assert!(
            snapshot.is_plain(cut, BACKGROUND),
            "the clipped half is not"
        );
    }

    #[test]
    fn test_a_clip_set_outside_a_turn_stays_upright() {
        let Some(snapshot) = offscreen::render(SIDE, SIDE, |frame| {
            frame.clipped(Rect::new(0.0, 0.0, CENTER, SIDE as f32), |frame| {
                frame.with_transform(turn_about_center(FRAC_PI_4), |frame| {
                    frame.fill_rect(center_square(), INK);
                });
            });
        }) else {
            return;
        };
        snapshot.assert_pixel(59.0, 40.0, INK, "left of the upright clip's edge");
        snapshot.assert_pixel(60.0, 40.0, BACKGROUND, "right of it");
        snapshot.assert_pixel(80.0, 60.0, BACKGROUND, "the diamond's right tip");
    }

    #[test]
    fn test_turned_text_lands_inside_the_turned_box() {
        let mut metrics = None;
        let Some(snapshot) = offscreen::render(SIDE, SIDE, |frame| {
            let cell = frame.cell_metrics();
            metrics = Some(cell);
            let origin = Point::new(CENTER - 2.0 * cell.width, CENTER - cell.height / 2.0);
            frame.with_transform(turn_about_center(FRAC_PI_2), |frame| {
                frame.draw_plain_text("MMMM", origin, INK);
            });
        }) else {
            return;
        };
        let cell = metrics.expect("drawn");
        // A quarter turn about the center swaps the line's width and
        // height: it runs down the middle of the frame.
        let (width, height) = (4.0 * cell.width, cell.height);
        let turned = Rect::new(CENTER - height / 2.0, CENTER - width / 2.0, height, width);
        assert!(
            snapshot.contains_color(turned, INK),
            "glyph pixels in the turned box"
        );
        let left = Rect::new(0.0, 0.0, turned.x - 1.0, SIDE as f32);
        let right_edge = turned.x + turned.width + 1.0;
        let right = Rect::new(right_edge, 0.0, SIDE as f32 - right_edge, SIDE as f32);
        let above = Rect::new(0.0, 0.0, SIDE as f32, turned.y - 1.0);
        for outside in [left, right, above] {
            assert!(
                snapshot.is_plain(outside, BACKGROUND),
                "nothing in {outside:?}"
            );
        }
    }

    #[test]
    fn test_only_icons_that_point_along_the_line_turn_around_with_their_window() {
        let mut frame = offscreen::plain_frame(200, 40);
        let area = frame.bounds();
        let white = Rgb::new(0xff, 0xff, 0xff);
        let button = Rect::new(0.0, 0.0, 40.0, 40.0);
        frame.mirrored(area, |frame| {
            frame.draw_button_icon(Icon::ChevronRight, button, white);
            frame.draw_button_icon(Icon::Check, button, white);
        });
        assert_eq!(own_icons(&frame), [Icon::ChevronLeft, Icon::Check]);
        assert!(frame.draw.pictures()[0].rect.x > 160.0, "at the right");
    }

    #[test]
    fn test_a_flipped_picture_is_mirrored() {
        let (red, blue) = (Rgb::new(255, 0, 0), Rgb::new(0, 0, 255));
        let image = Image::from_rgba(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 255]).expect("2x1");
        let mirror = Transform::translate(-CENTER, 0.0)
            .then(Transform::scale(-1.0, 1.0))
            .then(Transform::translate(CENTER, 0.0));
        let Some(snapshot) = offscreen::render(SIDE, SIDE, |frame| {
            frame.draw_image(&image, Rect::new(20.0, 10.0, 80.0, 20.0));
            frame.with_transform(mirror, |frame| {
                frame.draw_image(&image, Rect::new(20.0, 50.0, 80.0, 20.0));
            });
        }) else {
            return;
        };
        snapshot.assert_pixel(25.0, 20.0, red, "upright, red on the left");
        snapshot.assert_pixel(95.0, 20.0, blue, "upright, blue on the right");
        snapshot.assert_pixel(25.0, 60.0, blue, "mirrored, blue on the left");
        snapshot.assert_pixel(95.0, 60.0, red, "mirrored, red on the right");
    }

    #[test]
    fn test_nested_transforms_apply_the_inner_one_first() {
        let outer = Transform::scale(2.0, 2.0).then(Transform::translate(40.0, 10.0));
        let Some(snapshot) = offscreen::render(SIDE, SIDE, |frame| {
            frame.with_transform(outer, |frame| {
                frame.with_transform(Transform::rotate(FRAC_PI_2), |frame| {
                    frame.fill_rect(Rect::new(0.0, 0.0, 10.0, 5.0), INK);
                });
            });
        }) else {
            return;
        };
        // Turned to 5 wide and 10 high left of the origin, doubled, then
        // moved: 30 to 40 across and 10 to 30 down.
        snapshot.assert_pixel(35.0, 20.0, INK, "turned, scaled, and moved");
        snapshot.assert_pixel(50.0, 15.0, BACKGROUND, "where it lies unturned");
        snapshot.assert_pixel(25.0, 20.0, BACKGROUND, "left of it");
    }

    #[test]
    fn test_the_identity_and_moves_draw_exactly_as_untransformed() {
        let theme = Theme::dark();
        let style = BoxStyle {
            border: Some(Border {
                color: Rgba::from(INK),
                width: 2.0,
            }),
            corner_radius: 6.0,
            fill: Rgba::new(30, 60, 90, 255),
            shadow: None,
        };
        let image = Image::from_rgba(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 255]).expect("2x1");
        let label = Paragraph::plain("Moved", TextColor::Token(ThemeToken::Foreground));
        let scene = |frame: &mut Frame, at: Point| {
            frame.draw_box(Rect::new(at.x, at.y, 50.0, 30.0), &style);
            frame.draw_plain_text("ab", Point::new(at.x + 4.0, at.y + 4.0), INK);
            frame.draw_image(&image, Rect::new(at.x, at.y + 40.0, 30.0, 10.0));
            frame.draw_paragraph(&label, Rect::new(at.x, at.y + 55.0, 80.0, 30.0), &theme);
        };
        let plain = offscreen::render(SIDE, SIDE, |frame| scene(frame, Point::new(17.0, 9.0)));
        let identity = offscreen::render(SIDE, SIDE, |frame| {
            frame.with_transform(Transform::IDENTITY, |frame| {
                scene(frame, Point::new(17.0, 9.0))
            });
        });
        let moved = offscreen::render(SIDE, SIDE, |frame| {
            frame.with_transform(Transform::translate(7.0, 4.0), |frame| {
                scene(frame, Point::new(10.0, 5.0));
            });
        });
        let (Some(plain), Some(identity), Some(moved)) = (plain, identity, moved) else {
            return;
        };
        assert!(
            same_pixels(&plain, &identity),
            "the identity changes nothing"
        );
        assert!(
            same_pixels(&plain, &moved),
            "a move is drawn as moved coordinates"
        );
    }

    #[test]
    fn test_a_move_is_applied_to_coordinates_and_any_other_transform_carried() {
        let mut frame = offscreen::plain_frame(SIDE, SIDE);
        frame.with_transform(Transform::translate(5.0, 6.0), |frame| {
            frame.fill_rect(Rect::new(1.0, 2.0, 3.0, 4.0), INK);
        });
        frame.with_transform(Transform::rotate(0.5), |frame| {
            frame.fill_rect(Rect::new(1.0, 2.0, 3.0, 4.0), INK);
        });
        frame.fill_rect(Rect::new(1.0, 2.0, 3.0, 4.0), INK);
        let fills = frame.draw.fills();
        assert_eq!(fills[0].rect, Rect::new(6.0, 8.0, 3.0, 4.0));
        assert_eq!(fills[0].transform, None, "drawn by the upright pipeline");
        assert_eq!(
            fills[1].transform.map(|transform| transform.matrix),
            Some(Transform::rotate(0.5))
        );
        assert_eq!(fills[2].transform, None, "the transform ends with the call");
    }

    #[test]
    fn test_screen_readers_get_the_upright_bounds_of_a_turned_rect() {
        let mut frame = offscreen::plain_frame(SIDE, SIDE);
        let id = FocusId::new("turned button");
        frame.with_transform(turn_about_center(FRAC_PI_2), |frame| {
            frame.access(
                id,
                Rect::new(40.0, 50.0, 40.0, 20.0),
                Node::new(accesskit::Role::Button),
            );
        });
        let update = frame.access.tree_update("transformed");
        let node = access::find_node(&update, id).expect("described");
        let bounds = node.bounds().expect("with bounds");
        let expected = [50.0, 40.0, 70.0, 80.0];
        let found = [bounds.x0, bounds.y0, bounds.x1, bounds.y1];
        let close = found
            .iter()
            .zip(expected)
            .all(|(found, expected)| (found - expected).abs() < 1e-3);
        assert!(close, "{found:?}");
    }

    #[test]
    fn test_overlay_layer_paints_nested_popups_above_later_siblings_and_unclipped() {
        let mut frame = offscreen::plain_frame(SIDE, SIDE);
        let clip = Rect::new(0.0, 0.0, 40.0, 40.0);
        let popup = Rect::new(10.0, 10.0, 60.0, 60.0);
        let sibling = Rect::new(5.0, 5.0, 20.0, 20.0);
        frame.overlay_layer(|frame| {
            frame.clipped(clip, |frame| {
                frame.overlay(|frame| frame.fill_rect(popup, Rgba::rgb(255, 0, 0)));
            });
            frame.fill_rect(sibling, INK);
        });
        let fills = frame.overlay.fills();
        assert_eq!(fills.len(), 2);
        assert_eq!(fills[0].rect, sibling, "sibling draws in the layer base");
        assert_eq!(fills[1].rect, popup, "nested overlay draws above siblings");
        assert_eq!(
            fills[1].clip, None,
            "nested overlay is not clipped by the layer's scroll viewport"
        );
    }
}
