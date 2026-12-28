//! A frame's draws written into a page of a PDF document: boxes and paths as
//! shapes, text as text in its own fonts, so it stays sharp at any size and
//! can be searched and copied, and images as they are. An SVG document and a
//! shadow, which a page has no simple shape for, are written as pictures at
//! the frame's own resolution.

use std::collections::HashMap;
use std::sync::Arc;

use glyphon::cosmic_text::{self, CacheKeyFlags};
use glyphon::{LayoutGlyph, LayoutRun, Metrics};
use krilla::Data;
use krilla::blend::BlendMode;
use krilla::color::rgb;
use krilla::geom;
use krilla::image;
use krilla::num::NormalizedF32;
use krilla::paint;
use krilla::surface::Surface;
use krilla::text::{self, GlyphId, KrillaGlyph, Tag};

use super::super::base::color::Rgba;
use super::super::base::geometry::{Point, Rect};
use super::super::base::paint::{LinearGradient, Paint};
use super::super::base::transform::Transform;
use super::draw::{
    BatchKind, DrawList, PathDraw, PictureDraw, PictureSource, Quad, RoundClip, TextSegment,
};
use super::image::{Blend, Image, raster_box};
use super::text::{Fonts, ShapingFont, place_segment, shape_text};

// ========================================================================
// Constants
// ========================================================================

/// How far a cubic curve's control points sit from its ends, as a share of
/// the radius, to follow a quarter of a circle.
const CIRCLE_KAPPA: f32 = 0.552_284_8;

/// How much of a pixel a path covers at its edge.
const EDGE_COVERAGE: f32 = 0.5;

/// How many pixels of a shadow's picture its blur spans: enough for a
/// smooth fade.
const SHADOW_STEPS: f32 = 8.0;

/// The largest side of a shadow's picture, in pixels.
const MAX_SHADOW_SIDE: f32 = 512.0;

/// How far slanted text leans that has no italic font of its own, sideways
/// for each pixel up: 14 degrees, as on the screen.
const SLANT: f32 = 0.249_328;

/// The axis of a variable font its weight is set along.
const WEIGHT_AXIS: [u8; 4] = *b"wght";

// ========================================================================
// Data Structures
// ========================================================================

/// The fonts a document's pages use, each read once.
#[derive(Default)]
pub(crate) struct PdfFonts {
    /// By the font's id and weight; `None` for one no page can hold.
    read: HashMap<(cosmic_text::fontdb::ID, u16), Option<text::Font>>,
}

/// A font's file, kept as long as the document reads it.
struct FontFile(Arc<cosmic_text::Font>);

/// What a stretch of glyphs drawn at once has in common.
#[derive(Clone, Copy, PartialEq)]
struct GlyphStyle {
    /// The font's id and weight.
    font: (cosmic_text::fontdb::ID, u16),
    /// Whether it is slanted for want of an italic font.
    is_slanted: bool,
    /// The text run it is of, which has its color.
    run: usize,
    /// The font size.
    size: f32,
}

/// Where drawing goes on: the page, and how many changes to it are to be
/// undone after the draw.
struct Pen<'a, 'p> {
    /// How many changes are to be undone.
    pushed: usize,
    /// The page.
    surface: &'a mut Surface<'p>,
}

// ========================================================================
// FontFile Implementations
// ========================================================================

impl AsRef<[u8]> for FontFile {
    fn as_ref(&self) -> &[u8] {
        self.0.data()
    }
}

// ========================================================================
// PdfFonts Implementations
// ========================================================================

impl PdfFonts {
    /// The font `id` at `weight`, read from `fonts` the first time.
    fn get(
        &mut self,
        fonts: &mut Fonts,
        id: cosmic_text::fontdb::ID,
        weight: u16,
    ) -> Option<text::Font> {
        let read = self.read.entry((id, weight)).or_insert_with(|| {
            let (system, _) = fonts.systems();
            let index = system.db().face(id)?.index;
            let file = system.get_font(id, cosmic_text::Weight(weight))?;
            let is_variable = file
                .as_swash()
                .variations()
                .any(|axis| axis.tag().to_be_bytes() == WEIGHT_AXIS);
            let data = || -> Data {
                let file: Arc<dyn AsRef<[u8]> + Send + Sync> =
                    Arc::new(FontFile(Arc::clone(&file)));
                file.into()
            };
            match is_variable {
                true => {
                    let axis = (Tag::new(&WEIGHT_AXIS), f32::from(weight));
                    text::Font::new_variable(data(), index, &[axis])
                }
                false => text::Font::new(data(), index),
            }
        });
        read.clone()
    }
}

// ========================================================================
// Pen Implementations
// ========================================================================

impl<'a, 'p> Pen<'a, 'p> {
    fn new(surface: &'a mut Surface<'p>) -> Self {
        Self { pushed: 0, surface }
    }

    /// Keeps the draw inside `rect`, if any.
    fn clip(&mut self, rect: Option<Rect>) {
        if let Some(path) = rect.and_then(|rect| rounded(rect, 0.0)) {
            self.surface
                .push_clip_path(&path, &paint::FillRule::NonZero);
            self.pushed += 1;
        }
    }

    /// Keeps the draw inside `clip`, if any.
    fn clip_round(&mut self, clip: Option<RoundClip>) {
        if let Some(path) = clip.and_then(|clip| rounded(clip.rect, clip.radius)) {
            self.surface
                .push_clip_path(&path, &paint::FillRule::NonZero);
            self.pushed += 1;
        }
    }

    /// Places the draw through `transform`.
    fn place(&mut self, transform: Transform) {
        let [a, b, c, d, e, f] = transform.coefficients();
        self.surface
            .push_transform(&geom::Transform::from_row(a, b, c, d, e, f));
        self.pushed += 1;
    }

    /// Draws with `opacity`.
    fn fade(&mut self, opacity: f32) {
        if opacity < 1.0 {
            self.surface.push_opacity(share(opacity));
            self.pushed += 1;
        }
    }

    /// Mixes the draw with what is under it as `blend` says.
    fn blend(&mut self, blend: Blend) {
        let mode = match blend {
            Blend::Multiply => BlendMode::Multiply,
            Blend::Over => return,
            Blend::Screen => BlendMode::Screen,
        };
        self.surface.push_blend_mode(mode);
        self.pushed += 1;
    }

    /// Fills `path` with `fill`.
    fn fill(&mut self, path: &geom::Path, fill: paint::Fill) {
        self.surface.set_fill(Some(fill));
        self.surface.draw_path(path);
    }

    /// Draws `pixels`, `width` by `height` of them in RGBA, over `rect`.
    fn picture(&mut self, pixels: Vec<u8>, (width, height): (u32, u32), rect: Rect) {
        let Some(size) = geom::Size::from_wh(rect.width, rect.height) else {
            return;
        };
        self.place(Transform::translate(rect.x, rect.y));
        self.surface
            .draw_image(image::Image::from_rgba8(pixels, width, height), size);
    }

    /// Leaves the page as it was before the draw.
    fn lift(self) {
        for _ in 0..self.pushed {
            self.surface.pop();
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// Writes `draws` onto `surface`, in the order they are painted, the text on
/// the cell grid in `font`.
pub(crate) fn write_draws(
    surface: &mut Surface<'_>,
    draws: &DrawList,
    fonts: &mut Fonts,
    font: &ShapingFont<'_>,
    read: &mut PdfFonts,
) {
    let quads: Vec<&Quad> = draws.quads().collect();
    for batch in draws.batches() {
        match batch.kind {
            BatchKind::Paths => {
                for path in &draws.paths()[batch.range] {
                    write_path(surface, path);
                }
            }
            BatchKind::Pictures => {
                for picture in &draws.pictures()[batch.range] {
                    write_picture(surface, picture);
                }
            }
            BatchKind::Quads => {
                for quad in &quads[batch.range] {
                    write_quad(surface, quad);
                }
            }
            BatchKind::Text => {
                for segment in &draws.text()[batch.range] {
                    write_text(surface, segment, fonts, font, read);
                }
            }
        }
    }
}

/// Fills all of `rect` with `color`.
pub(crate) fn write_background(surface: &mut Surface<'_>, rect: Rect, color: Rgba) {
    if let Some(path) = rounded(rect, 0.0) {
        Pen::new(surface).fill(&path, solid(color));
    }
}

/// Writes a box, its border along the inside of its edge, or a shadow.
fn write_quad(surface: &mut Surface<'_>, quad: &Quad) {
    let mut pen = Pen::new(surface);
    pen.clip_round(quad.round_clip);
    if let Some(transform) = quad.transform {
        pen.clip(transform.clip);
        pen.place(transform.matrix);
    }
    pen.clip(quad.clip);
    match quad.blur > 0.0 {
        true => write_shadow(&mut pen, quad),
        false => write_box(&mut pen, quad),
    }
    pen.lift();
}

/// Writes a sharp-edged box.
fn write_box(pen: &mut Pen<'_, '_>, quad: &Quad) {
    let border = quad.border.filter(|border| border.width > 0.0);
    let inset = border.map_or(0.0, |border| border.width);
    let inner = Rect::new(
        quad.rect.x + inset,
        quad.rect.y + inset,
        quad.rect.width - 2.0 * inset,
        quad.rect.height - 2.0 * inset,
    );
    let inner_radius = (quad.radius - inset).max(0.0);
    if quad.color.a > 0
        && let Some(path) = rounded(inner, inner_radius)
    {
        pen.fill(&path, solid(quad.color));
    }
    let Some(border) = border.filter(|border| border.color.a > 0) else {
        return;
    };
    let mut ring = geom::PathBuilder::new();
    push_rounded(&mut ring, quad.rect, quad.radius);
    push_rounded(&mut ring, inner, inner_radius);
    if let Some(ring) = ring.finish() {
        let fill = paint::Fill {
            rule: paint::FillRule::EvenOdd,
            ..solid(border.color)
        };
        pen.fill(&ring, fill);
    }
}

/// Writes a shadow as a picture of it, as fine as its blur needs.
fn write_shadow(pen: &mut Pen<'_, '_>, quad: &Quad) {
    let (rect, blur) = (quad.rect, quad.blur);
    let whole = Rect::new(
        rect.x - blur,
        rect.y - blur,
        rect.width + 2.0 * blur,
        rect.height + 2.0 * blur,
    );
    let longest = whole.width.max(whole.height);
    let step = (blur / SHADOW_STEPS)
        .max(longest / MAX_SHADOW_SIDE)
        .max(1.0);
    let cols = (whole.width / step).ceil().max(1.0);
    let rows = (whole.height / step).ceil().max(1.0);
    let (across, down) = (whole.width / cols, whole.height / rows);
    let (half_width, half_height) = (rect.width / 2.0, rect.height / 2.0);
    let radius = quad.radius.clamp(0.0, half_width.min(half_height).max(0.0));
    let color = quad.color;
    let mut pixels = Vec::new();
    for row in 0..rows as u32 {
        for col in 0..cols as u32 {
            // How far the pixel's middle is outside the box's edge.
            let x = (col as f32 + 0.5) * across - blur - half_width;
            let y = (row as f32 + 0.5) * down - blur - half_height;
            let (dx, dy) = (
                x.abs() - half_width + radius,
                y.abs() - half_height + radius,
            );
            let distance = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;
            let along = ((distance + blur) / (2.0 * blur)).clamp(0.0, 1.0);
            let fade = 1.0 - along * along * (3.0 - 2.0 * along);
            let alpha = (f32::from(color.a) * fade).round() as u8;
            pixels.extend([color.r, color.g, color.b, alpha]);
        }
    }
    pen.picture(pixels, (cols as u32, rows as u32), whole);
}

/// Writes a path: its triangles up to its edge, as one shape.
fn write_path(surface: &mut Surface<'_>, path: &PathDraw) {
    let Some(fill) = fill_of(path) else {
        return;
    };
    let mut shape = geom::PathBuilder::new();
    for corners in path.indices.as_chunks::<3>().0 {
        let [a, b, c] = corners.map(|at| {
            let vertex = path.vertices.get(at as usize)?;
            Some((vertex.position, vertex.coverage))
        });
        if let (Some(a), Some(b), Some(c)) = (a, b, c) {
            push_covered(&mut shape, [a, b, c]);
        }
    }
    let Some(shape) = shape.finish() else {
        return;
    };
    let mut pen = Pen::new(surface);
    pen.clip(path.clip);
    pen.clip_round(path.round_clip);
    pen.fade(path.opacity);
    pen.fill(&shape, fill);
    pen.lift();
}

/// Adds the part of a triangle to `shape` that is inside the path's edge.
/// Every part goes around the same way, so no two that touch undo each
/// other.
fn push_covered(shape: &mut geom::PathBuilder, corners: [(Point, f32); 3]) {
    let mut kept: Vec<Point> = Vec::with_capacity(4);
    for (at, &(from, covered)) in corners.iter().enumerate() {
        let (to, next) = corners[(at + 1) % corners.len()];
        if covered >= EDGE_COVERAGE {
            kept.push(from);
        }
        if (covered >= EDGE_COVERAGE) != (next >= EDGE_COVERAGE) {
            let along = (EDGE_COVERAGE - covered) / (next - covered);
            kept.push(Point::new(
                from.x + (to.x - from.x) * along,
                from.y + (to.y - from.y) * along,
            ));
        }
    }
    let area: f32 = (0..kept.len())
        .map(|at| {
            let (from, to) = (kept[at], kept[(at + 1) % kept.len()]);
            from.x * to.y - to.x * from.y
        })
        .sum();
    if area < 0.0 {
        kept.reverse();
    }
    let Some((first, rest)) = kept.split_first() else {
        return;
    };
    shape.move_to(first.x, first.y);
    for point in rest {
        shape.line_to(point.x, point.y);
    }
    shape.close();
}

/// What `path` is filled with, or `None` for nothing.
fn fill_of(path: &PathDraw) -> Option<paint::Fill> {
    match &path.paint {
        Paint::LinearGradient(gradient) => gradient_fill(path, gradient),
        Paint::Solid(color) => (color.a > 0).then(|| solid(*color)),
    }
}

/// The fill of `path` in `gradient`, whose line is found from where along it
/// the corners of the path's largest triangle fall.
fn gradient_fill(path: &PathDraw, gradient: &LinearGradient) -> Option<paint::Fill> {
    let twice_area = |[a, b, c]: [usize; 3]| {
        let [a, b, c] = [a, b, c].map(|at| path.vertices[at].position);
        (b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y)
    };
    let largest = path
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|corners| corners.map(|at| at as usize))
        .filter(|corners| corners.iter().all(|at| *at < path.vertices.len()))
        .max_by(|a, b| twice_area(*a).abs().total_cmp(&twice_area(*b).abs()))?;
    let area = twice_area(largest);
    let [a, b, c] = largest.map(|at| path.vertices[at]);
    let (to_b, to_c) = (b.gradient - a.gradient, c.gradient - a.gradient);
    // How fast the offset grows to the right and down.
    let across =
        (to_b * (c.position.y - a.position.y) - to_c * (b.position.y - a.position.y)) / area;
    let down = (to_c * (b.position.x - a.position.x) - to_b * (c.position.x - a.position.x)) / area;
    let steep = across * across + down * down;
    if !steep.is_finite() || steep == 0.0 {
        return gradient.stops.last().map(|stop| solid(stop.color));
    }
    let (x1, y1) = (
        a.position.x - a.gradient * across / steep,
        a.position.y - a.gradient * down / steep,
    );
    let stops: Vec<paint::Stop> = gradient
        .stops
        .iter()
        .map(|stop| paint::Stop {
            color: color_of(stop.color).into(),
            offset: share(stop.offset),
            opacity: alpha_of(stop.color),
        })
        .collect();
    if stops.is_empty() {
        return None;
    }
    let along = paint::LinearGradient {
        anti_alias: false,
        spread_method: paint::SpreadMethod::Pad,
        stops,
        transform: geom::Transform::identity(),
        x1,
        x2: x1 + across / steep,
        y1,
        y2: y1 + down / steep,
    };
    Some(paint::Fill {
        opacity: NormalizedF32::ONE,
        paint: along.into(),
        rule: paint::FillRule::NonZero,
    })
}

/// Writes an image or an SVG document. A texture an app renders on the GPU
/// is left out: its pixels are not at hand.
fn write_picture(surface: &mut Surface<'_>, picture: &PictureDraw) {
    let (pixels, size, rect) = match &picture.source {
        PictureSource::Image(image) => (
            turned(image, picture.style.quarter_turns, picture.style.flipped),
            match picture.style.quarter_turns % 2 {
                0 => (image.width(), image.height()),
                _ => (image.height(), image.width()),
            },
            picture.rect,
        ),
        PictureSource::Svg(svg) => {
            let placed = raster_box(picture.rect);
            let size = (placed.width as u32, placed.height as u32);
            let Some(raster) = svg.rasterize(size.0, size.1) else {
                return;
            };
            (raster.pixels, size, picture.rect)
        }
        PictureSource::Texture(_) => {
            log::debug!("a texture drawn on the GPU is left out of a PDF document");
            return;
        }
    };
    let pixels = match picture.tint {
        Some(tint) => pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| [tint.r, tint.g, tint.b, pixel[3]])
            .collect(),
        None => pixels,
    };
    let mut pen = Pen::new(surface);
    pen.clip_round(picture.round_clip);
    if let Some(transform) = picture.transform {
        pen.clip(transform.clip);
        pen.place(transform.matrix);
    }
    pen.clip(picture.crop);
    pen.blend(picture.blend);
    pen.fade(picture.opacity);
    pen.picture(pixels, size, rect);
    pen.lift();
}

/// The pixels of `image` turned clockwise by `quarter_turns`, then mirrored
/// left to right if `flipped`.
fn turned(image: &Image, quarter_turns: u8, flipped: bool) -> Vec<u8> {
    let turns = quarter_turns % 4;
    if turns == 0 && !flipped {
        return image.pixels().to_vec();
    }
    let (from_width, from_height) = (image.width() as usize, image.height() as usize);
    let (width, height) = match turns % 2 {
        0 => (from_width, from_height),
        _ => (from_height, from_width),
    };
    let mut pixels = Vec::with_capacity(image.pixels().len());
    for y in 0..height {
        for x in 0..width {
            let x = match flipped {
                true => width - 1 - x,
                false => x,
            };
            let (from_x, from_y) = match turns {
                1 => (y, from_height - 1 - x),
                2 => (from_width - 1 - x, from_height - 1 - y),
                3 => (from_width - 1 - y, x),
                _ => (x, y),
            };
            let at = (from_y * from_width + from_x) * 4;
            pixels.extend_from_slice(&image.pixels()[at..at + 4]);
        }
    }
    pixels
}

/// Writes `segment` as text, laid out as it is on the screen.
fn write_text(
    surface: &mut Surface<'_>,
    segment: &TextSegment,
    fonts: &mut Fonts,
    font: &ShapingFont<'_>,
    read: &mut PdfFonts,
) {
    let buffer = shape_text(
        fonts.systems().0,
        Metrics::new(font.size, font.metrics.height),
        font.family,
        &segment.runs,
        segment.wrap,
        font.ligatures,
        font.weights,
    );
    let line_width = buffer.layout_runs().next().map_or(0.0, |run| run.line_w);
    let placed = place_segment(segment, line_width, font.metrics.baseline);
    let mut pen = Pen::new(surface);
    pen.clip_round(segment.round_clip);
    if let Some(transform) = segment.transform {
        pen.clip(transform.clip);
        pen.place(transform.matrix);
    }
    pen.clip(segment.clip);
    let place = Transform::scale(placed.scale, placed.scale);
    pen.place(place.then(Transform::translate(placed.x, placed.y)));
    for line in buffer.layout_runs() {
        for glyphs in line.glyphs.chunk_by(|a, b| style_of(a) == style_of(b)) {
            write_glyphs(&mut pen, segment, &line, glyphs, fonts, read);
        }
    }
    pen.lift();
}

/// Writes `glyphs` of `line`, which share one style.
fn write_glyphs(
    pen: &mut Pen<'_, '_>,
    segment: &TextSegment,
    line: &LayoutRun<'_>,
    glyphs: &[LayoutGlyph],
    fonts: &mut Fonts,
    read: &mut PdfFonts,
) {
    let Some(first) = glyphs.first() else {
        return;
    };
    let style = style_of(first);
    // An inline box's place is a glyph with nothing to show.
    let run = segment.runs.get(style.run);
    let Some(run) = run.filter(|run| run.style.inline.is_none()) else {
        return;
    };
    let Some(font) = read.get(fonts, style.font.0, style.font.1) else {
        log::warn!("a font whose text cannot be written into a PDF document is left out");
        return;
    };
    let written: Vec<KrillaGlyph> = glyphs
        .iter()
        .enumerate()
        .map(|(at, glyph)| {
            let next = glyphs.get(at + 1).map_or(glyph.x + glyph.w, |next| next.x);
            KrillaGlyph::new(
                GlyphId::new(glyph.glyph_id.into()),
                (next - glyph.x) / style.size,
                glyph.x_offset,
                glyph.y_offset - glyph.y / style.size,
                0.0,
                glyph.start..glyph.end,
                None,
            )
        })
        .collect();
    let alpha = run.style.alpha.unwrap_or(u8::MAX);
    pen.surface
        .set_fill(Some(solid(run.color.with_alpha(alpha))));
    if style.is_slanted {
        // Leaning about the baseline.
        let lean = geom::Transform::from_row(1.0, 0.0, -SLANT, 1.0, SLANT * line.line_y, 0.0);
        pen.surface.push_transform(&lean);
    }
    pen.surface.draw_glyphs(
        geom::Point::from_xy(first.x, line.line_y),
        &written,
        font,
        line.text,
        style.size,
        false,
    );
    if style.is_slanted {
        pen.surface.pop();
    }
}

/// What `glyph` shares with those it is written with.
fn style_of(glyph: &LayoutGlyph) -> GlyphStyle {
    GlyphStyle {
        font: (glyph.font_id, glyph.font_weight.0),
        is_slanted: glyph.cache_key_flags.contains(CacheKeyFlags::FAKE_ITALIC),
        run: glyph.metadata,
        size: glyph.font_size,
    }
}

/// The outline of `rect` with its corners rounded by `radius`; `None` when
/// it holds nothing.
fn rounded(rect: Rect, radius: f32) -> Option<geom::Path> {
    let mut path = geom::PathBuilder::new();
    push_rounded(&mut path, rect, radius);
    path.finish()
}

/// Adds the outline of `rect` with its corners rounded by `radius` to
/// `path`.
fn push_rounded(path: &mut geom::PathBuilder, rect: Rect, radius: f32) {
    if rect.width <= 0.0 || rect.height <= 0.0 {
        return;
    }
    let (left, top) = (rect.x, rect.y);
    let (right, bottom) = (left + rect.width, top + rect.height);
    let r = radius.clamp(0.0, rect.width.min(rect.height) / 2.0);
    let rest = r * (1.0 - CIRCLE_KAPPA);
    path.move_to(left + r, top);
    path.line_to(right - r, top);
    if r > 0.0 {
        path.cubic_to(right - rest, top, right, top + rest, right, top + r);
    }
    path.line_to(right, bottom - r);
    if r > 0.0 {
        path.cubic_to(
            right,
            bottom - rest,
            right - rest,
            bottom,
            right - r,
            bottom,
        );
    }
    path.line_to(left + r, bottom);
    if r > 0.0 {
        path.cubic_to(left + rest, bottom, left, bottom - rest, left, bottom - r);
    }
    path.line_to(left, top + r);
    if r > 0.0 {
        path.cubic_to(left, top + rest, left + rest, top, left + r, top);
    }
    path.close();
}

/// A fill in `color`.
fn solid(color: Rgba) -> paint::Fill {
    paint::Fill {
        opacity: alpha_of(color),
        paint: color_of(color).into(),
        rule: paint::FillRule::NonZero,
    }
}

/// `color` without its alpha.
fn color_of(color: Rgba) -> rgb::Color {
    rgb::Color::new(color.r, color.g, color.b)
}

/// How opaque `color` is.
fn alpha_of(color: Rgba) -> NormalizedF32 {
    share(f32::from(color.a) / f32::from(u8::MAX))
}

/// `value` kept between 0 and 1.
fn share(value: f32) -> NormalizedF32 {
    NormalizedF32::new(value.clamp(0.0, 1.0)).unwrap_or(NormalizedF32::ZERO)
}
