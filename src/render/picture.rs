//! Draws [`PictureDraw`]s, images, SVG documents, and app textures, as
//! textured instanced four-vertex strips, one texture each, kept in a
//! [`TextureCache`] across frames: an image is uploaded once, an SVG once
//! per size it is drawn at, and an app texture is only bound, since the app
//! renders into it. A picture drawn inside a transform is drawn by a
//! pipeline of its own reading its placement from a second instance
//! buffer, as transformed quads are; an SVG document is rasterized at the
//! size the transform scales it to.

use std::collections::HashMap;
use std::mem;
use std::num::NonZeroU64;
use std::ops::Range;

use wgpu::{
    AddressMode, BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayout,
    BindGroupLayoutDescriptor, BindGroupLayoutEntry, BindingResource, BindingType, BlendComponent,
    BlendFactor, BlendOperation, BlendState, Buffer, BufferAddress, BufferBindingType,
    BufferDescriptor, BufferUsages, ColorTargetState, ColorWrites, Extent3d, FilterMode,
    FragmentState, MultisampleState, PipelineCompilationOptions, PipelineLayoutDescriptor,
    PrimitiveState, PrimitiveTopology, RenderPass, RenderPipeline, RenderPipelineDescriptor,
    Sampler, SamplerBindingType, SamplerDescriptor, ShaderStages, TexelCopyBufferLayout, Texture,
    TextureDescriptor, TextureDimension, TextureFormat, TextureSampleType, TextureUsages,
    TextureView, TextureViewDescriptor, TextureViewDimension, VertexAttribute, VertexBufferLayout,
    VertexFormat, VertexState, VertexStepMode,
};

use super::super::base::color::Rgba;
use super::super::base::geometry::Rect;
use super::draw::{PictureDraw, PictureSource};
use super::gpu::GpuContext;
use super::image::{BYTES_PER_PIXEL, Blend, PictureId, raster_box};
use super::quad::{FLOATS_PER_PLACEMENT, PLACEMENT_SIZE, float_bytes, placement_floats};
use super::texture::GpuTexture;
use super::{FLOATS_PER_ROUND_CLIP, color_for_target, round_clip_floats, shader_with_shapes};

// ========================================================================
// Constants
// ========================================================================

/// The label GPU debuggers show for the picture pipeline and its resources.
const LABEL: &str = "misty pictures";

/// The floats each picture instance holds: a rect, a tint, a mode and an
/// opacity, the part of the texture shown, and its rounded clip.
const FLOATS_PER_PICTURE: usize = 16 + FLOATS_PER_ROUND_CLIP;

/// The bytes of one picture instance.
const PICTURE_SIZE: BufferAddress = (FLOATS_PER_PICTURE * mem::size_of::<f32>()) as BufferAddress;

/// The bytes of the viewport uniform: a size and padding to 16 bytes.
const VIEWPORT_SIZE: BufferAddress = 4 * mem::size_of::<f32>() as BufferAddress;

/// The vertices of one picture's strip.
const VERTICES_PER_PICTURE: Range<u32> = 0..4;

/// How many pictures the instance buffer holds before it first grows.
const INITIAL_CAPACITY: usize = 16;

/// How many frames a texture is kept without being drawn.
const EVICT_AFTER_FRAMES: u64 = 120;

/// The most texture bytes a window keeps unless its options say otherwise;
/// past it the least recently drawn go first.
pub(crate) const DEFAULT_BUDGET_BYTES: usize = 256 * 1024 * 1024;

/// The mode of an instance drawn in its own colors.
const OWN_COLORS: f32 = 0.0;

/// The mode of an instance drawn in its tint.
const TINTED: f32 = 1.0;

/// The mode of an instance drawn in its own colors, decoded from sRGB by
/// the shader: an app texture drawn to an sRGB target, sampled through a
/// view of its own format, since not every backend (OpenGL) can view it
/// as sRGB.
const DECODED: f32 = 2.0;

/// The quarter turns that make a whole turn.
const QUARTER_TURNS: u8 = 4;

// ========================================================================
// Data Structures
// ========================================================================

/// The pipeline that draws pictures, the buffers it reads, and the
/// textures of the pictures drawn lately.
pub(crate) struct PicturePipeline {
    /// The textures of pictures drawn lately.
    cache: TextureCache<GpuPicture>,
    /// How many pictures `instances` has room for.
    capacity: usize,
    /// How each uploaded instance is drawn, in order; `None` for a picture
    /// whose texture could not be made, which keeps its place but is not
    /// drawn.
    draws: Vec<Option<Drawn>>,
    /// The pictures of the frame being drawn.
    instances: Buffer,
    /// Where each layer's instances start.
    layers: Vec<usize>,
    /// The pipelines, each blend's at its [`Blend::index`]: the first for
    /// pictures drawn as they are, the second for transformed ones.
    pipelines: [[RenderPipeline; 2]; 3],
    /// Whether each uploaded picture is transformed, in order; empty when
    /// none of the frame's is.
    placed: Vec<bool>,
    /// How many placements `placements` has room for.
    placement_capacity: usize,
    /// Each uploaded picture's placement, when any is transformed.
    placements: Buffer,
    /// Samples every picture, linearly, clamped at its edges.
    sampler: Sampler,
    /// Samples a picture drawn with sharp pixels: the nearest texel.
    sampler_nearest: Sampler,
    /// Whether the target's format is sRGB, which wants linear colors and
    /// sRGB textures.
    srgb: bool,
    /// How a picture's texture and the sampler are bound.
    texture_layout: BindGroupLayout,
    /// The target size, for converting pixels to clip space.
    viewport: Buffer,
    /// Binds the viewport uniform.
    viewport_group: BindGroup,
}

/// How one uploaded picture is drawn.
#[derive(Clone, Copy)]
struct Drawn {
    /// How it meets what is under it.
    blend: Blend,
    /// Its texture.
    key: TextureKey,
    /// Whether it is sampled nearest.
    nearest: bool,
}

/// One picture's texture on the GPU.
struct GpuPicture {
    /// Binds the texture and the sampler.
    bind_group: BindGroup,
    /// Binds the texture and the nearest sampler.
    bind_group_nearest: BindGroup,
    /// The texture, kept alive while it is bound.
    _texture: Texture,
}

/// Textures by what they show, kept while they are drawn now and then
/// and within a byte budget.
struct TextureCache<V> {
    /// The most bytes kept, unless the frame being drawn needs more.
    budget: usize,
    /// The textures.
    entries: HashMap<TextureKey, CacheEntry<V>>,
    /// The number of the frame being drawn.
    frame: u64,
    /// The bytes all entries take.
    total: usize,
}

/// One cached texture.
struct CacheEntry<V> {
    /// The bytes it takes.
    bytes: usize,
    /// The last frame it was drawn in.
    last_used: u64,
    /// The texture.
    value: V,
}

/// What a texture shows.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum TextureKey {
    /// An image.
    Image(PictureId),
    /// An SVG document rasterized at one size.
    Svg(SvgKey),
    /// A texture the app renders into.
    Texture(PictureId),
}

/// An SVG document rasterized at one size.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct SvgKey {
    /// The raster's height in pixels.
    height: u32,
    /// The document.
    id: PictureId,
    /// The raster's width in pixels.
    width: u32,
}

/// A picture's pixels ready to upload.
struct Pixels<'a> {
    /// RGBA, straight alpha, row by row.
    data: &'a [u8],
    /// The height in pixels.
    height: u32,
    /// The width in pixels.
    width: u32,
}

// ========================================================================
// PicturePipeline Implementations
// ========================================================================

impl PicturePipeline {
    /// A pipeline drawing to textures of `format`.
    pub(crate) fn new(gpu: &GpuContext, format: TextureFormat) -> Self {
        let device = &gpu.device;
        let viewport_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            entries: &[BindGroupLayoutEntry {
                binding: 0,
                count: None,
                ty: BindingType::Buffer {
                    has_dynamic_offset: false,
                    min_binding_size: NonZeroU64::new(VIEWPORT_SIZE),
                    ty: BufferBindingType::Uniform,
                },
                visibility: ShaderStages::VERTEX,
            }],
            label: Some(LABEL),
        });
        let texture_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    count: None,
                    ty: BindingType::Texture {
                        multisampled: false,
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2,
                    },
                    visibility: ShaderStages::FRAGMENT,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    count: None,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    visibility: ShaderStages::FRAGMENT,
                },
            ],
            label: Some(LABEL),
        });
        let viewport = device.create_buffer(&BufferDescriptor {
            label: Some(LABEL),
            mapped_at_creation: false,
            size: VIEWPORT_SIZE,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        });
        let viewport_group = device.create_bind_group(&BindGroupDescriptor {
            entries: &[BindGroupEntry {
                binding: 0,
                resource: viewport.as_entire_binding(),
            }],
            label: Some(LABEL),
            layout: &viewport_layout,
        });
        let sampler = device.create_sampler(&SamplerDescriptor {
            address_mode_u: AddressMode::ClampToEdge,
            address_mode_v: AddressMode::ClampToEdge,
            label: Some(LABEL),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..SamplerDescriptor::default()
        });
        let sampler_nearest = device.create_sampler(&SamplerDescriptor {
            address_mode_u: AddressMode::ClampToEdge,
            address_mode_v: AddressMode::ClampToEdge,
            label: Some(LABEL),
            mag_filter: FilterMode::Nearest,
            min_filter: FilterMode::Linear,
            ..SamplerDescriptor::default()
        });
        Self {
            cache: TextureCache::new(DEFAULT_BUDGET_BYTES),
            capacity: INITIAL_CAPACITY,
            draws: Vec::new(),
            instances: create_instance_buffer(gpu, INITIAL_CAPACITY, PICTURE_SIZE),
            layers: Vec::new(),
            pipelines: Blend::ALL.map(|blend| {
                [false, true].map(|placed| {
                    create_pipeline(
                        gpu,
                        format,
                        &viewport_layout,
                        &texture_layout,
                        placed,
                        blend,
                    )
                })
            }),
            placed: Vec::new(),
            placement_capacity: INITIAL_CAPACITY,
            placements: create_instance_buffer(gpu, INITIAL_CAPACITY, PLACEMENT_SIZE),
            sampler,
            sampler_nearest,
            srgb: format.is_srgb(),
            texture_layout,
            viewport,
            viewport_group,
        }
    }

    /// Uploads the pictures of `layers` for a target `width` by `height`
    /// pixels, making the textures not cached yet. A picture whose texture
    /// cannot be made (larger than the GPU allows) is reported and left
    /// out.
    pub(crate) fn prepare(
        &mut self,
        gpu: &GpuContext,
        (width, height): (u32, u32),
        layers: &[&[PictureDraw]],
    ) {
        let viewport = [width as f32, height as f32, 0.0, 0.0];
        gpu.queue
            .write_buffer(&self.viewport, 0, &float_bytes(&viewport));
        self.draws.clear();
        self.layers.clear();
        self.placed.clear();
        let whole = Rect::new(0.0, 0.0, width as f32, height as f32);
        let mut floats = Vec::new();
        let mut placements = Vec::new();
        let mut any_placed = false;
        for layer in layers {
            self.layers.push(self.draws.len());
            for draw in layer.iter() {
                if draw.transform.is_some() && !any_placed {
                    // The first transformed picture: those before it get
                    // the identity, so every picture has a placement at
                    // its index.
                    any_placed = true;
                    let before = self.draws.len();
                    self.placed = vec![false; before];
                    for _ in 0..before {
                        placements.extend(placement_floats(None, whole));
                    }
                }
                if any_placed {
                    self.placed.push(draw.transform.is_some());
                    placements.extend(placement_floats(draw.transform.as_ref(), whole));
                }
                let (key, rect) = match &draw.source {
                    PictureSource::Image(image) => (TextureKey::Image(image.id()), draw.rect),
                    PictureSource::Texture(texture) => {
                        (TextureKey::Texture(texture.id()), draw.rect)
                    }
                    PictureSource::Svg(svg) => svg_raster(svg.id(), draw),
                };
                if !self.ensure_texture(gpu, key, &draw.source) {
                    self.draws.push(None);
                    floats.extend([0.0; FLOATS_PER_PICTURE]);
                    continue;
                }
                self.draws.push(Some(Drawn {
                    blend: draw.blend,
                    key,
                    nearest: draw.style.nearest,
                }));
                let shown = draw.crop.unwrap_or(rect);
                floats.extend([shown.x, shown.y, shown.width, shown.height]);
                let decoded = self.srgb && matches!(draw.source, PictureSource::Texture(_));
                let (tint, mode) = match (draw.tint, decoded) {
                    (Some(color), _) => (color_for_target(Rgba::from(color), self.srgb), TINTED),
                    (None, true) => ([0.0; 4], DECODED),
                    (None, false) => ([0.0; 4], OWN_COLORS),
                };
                floats.extend(tint);
                let turns = f32::from(draw.style.quarter_turns % QUARTER_TURNS);
                let flipped = f32::from(u8::from(draw.style.flipped));
                floats.extend([mode, draw.opacity, turns, flipped]);
                floats.extend(texture_part(rect, shown));
                floats.extend(round_clip_floats(draw.round_clip));
            }
        }
        if self.draws.len() > self.capacity {
            self.capacity = self.draws.len().next_power_of_two();
            self.instances = create_instance_buffer(gpu, self.capacity, PICTURE_SIZE);
        }
        if !floats.is_empty() {
            gpu.queue
                .write_buffer(&self.instances, 0, &float_bytes(&floats));
        }
        if !placements.is_empty() {
            debug_assert_eq!(placements.len(), self.placed.len() * FLOATS_PER_PLACEMENT);
            if self.placed.len() > self.placement_capacity {
                self.placement_capacity = self.placed.len().next_power_of_two();
                self.placements =
                    create_instance_buffer(gpu, self.placement_capacity, PLACEMENT_SIZE);
            }
            gpu.queue
                .write_buffer(&self.placements, 0, &float_bytes(&placements));
        }
    }

    /// Draws the uploaded pictures `pictures` of layer `layer` into
    /// `pass`.
    pub(crate) fn draw(&self, pass: &mut RenderPass<'_>, layer: usize, pictures: Range<usize>) {
        let Some(&start) = self.layers.get(layer) else {
            return;
        };
        let end = (start + pictures.end).min(self.draws.len());
        let range = (start + pictures.start).min(end)..end;
        if range.is_empty() {
            return;
        }
        pass.set_bind_group(0, &self.viewport_group, &[]);
        pass.set_vertex_buffer(0, self.instances.slice(..));
        if !self.placed.is_empty() {
            pass.set_vertex_buffer(1, self.placements.slice(..));
        }
        let mut bound = None;
        for index in range {
            let Some(drawn) = self.draws[index] else {
                continue;
            };
            let Some(picture) = self.cache.get(drawn.key) else {
                continue;
            };
            let placed = self.placed.get(index).copied().unwrap_or(false);
            if bound != Some((placed, drawn.blend)) {
                pass.set_pipeline(&self.pipelines[drawn.blend.index()][usize::from(placed)]);
                bound = Some((placed, drawn.blend));
            }
            let index = instance_index(index);
            let group = match drawn.nearest {
                true => &picture.bind_group_nearest,
                false => &picture.bind_group,
            };
            pass.set_bind_group(1, group, &[]);
            pass.draw(VERTICES_PER_PICTURE, index..index + 1);
        }
    }

    /// Keeps at most `bytes` of textures from the end of this frame on.
    pub(crate) fn set_budget(&mut self, bytes: usize) {
        self.cache.budget = bytes;
    }

    /// Ends the frame: textures not drawn lately, or past the budget, are
    /// let go.
    pub(crate) fn finish_frame(&mut self) {
        self.cache.end_frame();
    }

    /// Makes sure the texture of `key`, showing `source`, is cached and
    /// marked drawn this frame; whether it is.
    fn ensure_texture(
        &mut self,
        gpu: &GpuContext,
        key: TextureKey,
        source: &PictureSource,
    ) -> bool {
        if self.cache.touch(key) {
            return true;
        }
        if let PictureSource::Texture(texture) = source {
            // The app's memory, not the cache's: it counts for nothing
            // against the budget, and letting it go drops only the binding.
            let picture = self.bind_texture(gpu, texture);
            self.cache.insert(key, 0, picture);
            return true;
        }
        let raster;
        let pixels = match (source, key) {
            (PictureSource::Image(image), _) => Pixels {
                data: image.pixels(),
                height: image.height(),
                width: image.width(),
            },
            (PictureSource::Svg(svg), TextureKey::Svg(size)) => {
                let Some(rasterized) = svg.rasterize(size.width, size.height) else {
                    return false;
                };
                raster = rasterized;
                Pixels {
                    data: &raster.pixels,
                    height: raster.height,
                    width: raster.width,
                }
            }
            (PictureSource::Svg(_), TextureKey::Image(_) | TextureKey::Texture(_))
            | (PictureSource::Texture(_), _) => return false,
        };
        let max_side = gpu.device.limits().max_texture_dimension_2d;
        if pixels.width > max_side || pixels.height > max_side {
            log::warn!(
                "a {}x{} picture is larger than the GPU's {max_side} pixel textures; not drawn",
                pixels.width,
                pixels.height
            );
            return false;
        }
        let bytes = pixels.data.len();
        let picture = self.upload(gpu, &pixels);
        self.cache.insert(key, bytes, picture);
        true
    }

    /// A texture holding `pixels`, bound with the sampler.
    fn upload(&self, gpu: &GpuContext, pixels: &Pixels<'_>) -> GpuPicture {
        let size = Extent3d {
            depth_or_array_layers: 1,
            height: pixels.height,
            width: pixels.width,
        };
        // An sRGB texture decodes to linear as it is sampled, as an sRGB
        // target wants; any other target takes the bytes as they are.
        let format = match self.srgb {
            true => TextureFormat::Rgba8UnormSrgb,
            false => TextureFormat::Rgba8Unorm,
        };
        let texture = gpu.device.create_texture(&TextureDescriptor {
            dimension: TextureDimension::D2,
            format,
            label: Some(LABEL),
            mip_level_count: 1,
            sample_count: 1,
            size,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        gpu.queue.write_texture(
            texture.as_image_copy(),
            pixels.data,
            TexelCopyBufferLayout {
                bytes_per_row: Some(pixels.width * BYTES_PER_PIXEL as u32),
                offset: 0,
                rows_per_image: Some(pixels.height),
            },
            size,
        );
        let view = texture.create_view(&TextureViewDescriptor::default());
        self.bind(gpu, texture, &view)
    }

    /// The app's `texture`, bound with the sampler through a view of its
    /// own format: an sRGB target has the shader decode it
    /// ([`DECODED`]).
    fn bind_texture(&self, gpu: &GpuContext, texture: &GpuTexture) -> GpuPicture {
        // Only sampled, whatever else the texture is for.
        let view = texture.texture().create_view(&TextureViewDescriptor {
            usage: Some(TextureUsages::TEXTURE_BINDING),
            ..TextureViewDescriptor::default()
        });
        self.bind(gpu, texture.texture().clone(), &view)
    }

    /// `texture`, seen through `view`, bound with each sampler.
    fn bind(&self, gpu: &GpuContext, texture: Texture, view: &TextureView) -> GpuPicture {
        let bind = |sampler: &Sampler| {
            gpu.device.create_bind_group(&BindGroupDescriptor {
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: BindingResource::TextureView(view),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::Sampler(sampler),
                    },
                ],
                label: Some(LABEL),
                layout: &self.texture_layout,
            })
        };
        GpuPicture {
            bind_group: bind(&self.sampler),
            bind_group_nearest: bind(&self.sampler_nearest),
            _texture: texture,
        }
    }
}

// ========================================================================
// TextureCache Implementations
// ========================================================================

impl<V> TextureCache<V> {
    /// An empty cache keeping at most `budget` bytes.
    fn new(budget: usize) -> Self {
        Self {
            budget,
            entries: HashMap::new(),
            frame: 0,
            total: 0,
        }
    }

    /// The texture of `key`, if cached.
    fn get(&self, key: TextureKey) -> Option<&V> {
        self.entries.get(&key).map(|entry| &entry.value)
    }

    /// Marks the texture of `key` drawn this frame; whether it is cached.
    fn touch(&mut self, key: TextureKey) -> bool {
        let frame = self.frame;
        self.entries
            .get_mut(&key)
            .map(|entry| entry.last_used = frame)
            .is_some()
    }

    /// Caches `value`, `bytes` large, as the texture of `key`, drawn this
    /// frame.
    fn insert(&mut self, key: TextureKey, bytes: usize, value: V) {
        let entry = CacheEntry {
            bytes,
            last_used: self.frame,
            value,
        };
        self.total += bytes;
        if let Some(replaced) = self.entries.insert(key, entry) {
            self.total -= replaced.bytes;
        }
    }

    /// Ends a frame: drops the textures not drawn for
    /// [`EVICT_AFTER_FRAMES`] frames, then, while over the budget, the
    /// least recently drawn of those not drawn this frame.
    fn end_frame(&mut self) {
        let frame = self.frame;
        let stale: Vec<TextureKey> = self
            .entries
            .iter()
            .filter(|(_, entry)| frame - entry.last_used > EVICT_AFTER_FRAMES)
            .map(|(key, _)| *key)
            .collect();
        for key in stale {
            self.remove(key);
        }
        while self.total > self.budget {
            let oldest = self
                .entries
                .iter()
                .filter(|(_, entry)| entry.last_used < frame)
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| *key);
            let Some(key) = oldest else {
                break;
            };
            self.remove(key);
        }
        self.frame += 1;
    }

    /// Drops the texture of `key`.
    fn remove(&mut self, key: TextureKey) {
        if let Some(entry) = self.entries.remove(&key) {
            self.total -= entry.bytes;
        }
    }
}

// ========================================================================
// Functions
// ========================================================================

/// The texture key of the SVG document `id` as `draw` draws it, and the
/// rect it is stretched over: rasterized at the whole pixels of `draw`'s
/// rect, or, inside a transform, at the size the transform scales it to
/// and stretched over the rect as it is.
fn svg_raster(id: PictureId, draw: &PictureDraw) -> (TextureKey, Rect) {
    let (raster, rect) = match draw.transform {
        Some(transform) => {
            let scale = transform.matrix.length_scale();
            let rect = draw.rect;
            let scaled = Rect::new(0.0, 0.0, rect.width * scale, rect.height * scale);
            (raster_box(scaled), rect)
        }
        None => {
            let raster = raster_box(draw.rect);
            (raster, raster)
        }
    };
    let key = TextureKey::Svg(SvgKey {
        height: raster.height as u32,
        id,
        width: raster.width as u32,
    });
    (key, rect)
}

/// The part of a texture stretched over `rect` that falls in `shown`, a
/// part of `rect`: its left, top, width, and height as fractions of the
/// texture.
fn texture_part(rect: Rect, shown: Rect) -> [f32; 4] {
    if rect.width <= 0.0 || rect.height <= 0.0 {
        return [0.0, 0.0, 1.0, 1.0];
    }
    [
        (shown.x - rect.x) / rect.width,
        (shown.y - rect.y) / rect.height,
        shown.width / rect.width,
        shown.height / rect.height,
    ]
}

/// `index` as an instance index. No frame comes near `u32::MAX` pictures.
fn instance_index(index: usize) -> u32 {
    u32::try_from(index).unwrap_or(u32::MAX)
}

/// A vertex buffer with room for `capacity` instances of `stride` bytes.
fn create_instance_buffer(gpu: &GpuContext, capacity: usize, stride: BufferAddress) -> Buffer {
    gpu.device.create_buffer(&BufferDescriptor {
        label: Some(LABEL),
        mapped_at_creation: false,
        size: capacity as BufferAddress * stride,
        usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
    })
}

/// The picture pipeline for targets of `format`, reading the viewport
/// through `viewport_layout` and each texture through `texture_layout`:
/// the one for transformed pictures, which reads their placements too,
/// when `placed`.
fn create_pipeline(
    gpu: &GpuContext,
    format: TextureFormat,
    viewport_layout: &BindGroupLayout,
    texture_layout: &BindGroupLayout,
    placed: bool,
    blend: Blend,
) -> RenderPipeline {
    let device = &gpu.device;
    let shader = shader_with_shapes(device, LABEL, include_str!("picture.wgsl"));
    let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
        bind_group_layouts: &[Some(viewport_layout), Some(texture_layout)],
        label: Some(LABEL),
        ..PipelineLayoutDescriptor::default()
    });
    let float4 = mem::size_of::<[f32; 4]>() as BufferAddress;
    let attribute = |format, offset, shader_location| VertexAttribute {
        format,
        offset,
        shader_location,
    };
    // The rect, tint, mode, and part, then the rounded clip's rect and
    // radius.
    let attributes = [
        attribute(VertexFormat::Float32x4, 0, 0),
        attribute(VertexFormat::Float32x4, float4, 1),
        attribute(VertexFormat::Float32x4, 2 * float4, 2),
        attribute(VertexFormat::Float32x4, 3 * float4, 3),
        attribute(VertexFormat::Float32x4, 4 * float4, 4),
        attribute(VertexFormat::Float32, 5 * float4, 5),
    ];
    let placement_attributes = [0, 1, 2].map(|index| VertexAttribute {
        format: VertexFormat::Float32x4,
        offset: float4 * BufferAddress::from(index),
        shader_location: attributes.len() as u32 + index,
    });
    let both = [
        Some(VertexBufferLayout {
            array_stride: PICTURE_SIZE,
            attributes: &attributes,
            step_mode: VertexStepMode::Instance,
        }),
        Some(VertexBufferLayout {
            array_stride: PLACEMENT_SIZE,
            attributes: &placement_attributes,
            step_mode: VertexStepMode::Instance,
        }),
    ];
    let (buffers, vertex_entry) = match placed {
        true => (&both[..], "vs_placed"),
        false => (&both[..1], "vs_main"),
    };
    let fragment_entry = match (blend, placed) {
        (Blend::Over, false) => "fs_main",
        (Blend::Over, true) => "fs_placed",
        (Blend::Multiply | Blend::Screen, false) => "fs_main_premultiplied",
        (Blend::Multiply | Blend::Screen, true) => "fs_placed_premultiplied",
    };
    device.create_render_pipeline(&RenderPipelineDescriptor {
        cache: None,
        depth_stencil: None,
        fragment: Some(FragmentState {
            compilation_options: PipelineCompilationOptions::default(),
            entry_point: Some(fragment_entry),
            module: &shader,
            targets: &[Some(ColorTargetState {
                blend: Some(blend_state(blend)),
                format,
                write_mask: ColorWrites::ALL,
            })],
        }),
        label: Some(LABEL),
        layout: Some(&pipeline_layout),
        multisample: MultisampleState::default(),
        multiview_mask: None,
        primitive: PrimitiveState {
            topology: PrimitiveTopology::TriangleStrip,
            ..PrimitiveState::default()
        },
        vertex: VertexState {
            buffers,
            compilation_options: PipelineCompilationOptions::default(),
            entry_point: Some(vertex_entry),
            module: &shader,
        },
    })
}

/// How a pipeline drawing by `blend` meets the target. Multiplying and
/// screening draw a picture of color `c` and alpha `a` as `s = a * c`, and
/// make `d * (1 - a) + d * s` of what is under it, `d`, multiplied, and
/// `s + d * (1 - s)` screened, keeping the target's own alpha.
fn blend_state(blend: Blend) -> BlendState {
    let (src_factor, dst_factor) = match blend {
        Blend::Multiply => (BlendFactor::Dst, BlendFactor::OneMinusSrcAlpha),
        Blend::Over => return BlendState::ALPHA_BLENDING,
        Blend::Screen => (BlendFactor::One, BlendFactor::OneMinusSrc),
    };
    BlendState {
        alpha: BlendComponent {
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Add,
            src_factor: BlendFactor::Zero,
        },
        color: BlendComponent {
            dst_factor,
            operation: BlendOperation::Add,
            src_factor,
        },
    }
}

// ========================================================================
// Tests
// ========================================================================

#[cfg(test)]
mod tests {
    use super::super::image::{Image, ImageError, Svg};
    use super::*;
    use crate::app::offscreen;
    use crate::base::color::Rgb;
    use crate::base::geometry::Rect;
    use crate::base::theme::Theme;

    /// A 10 unit square in the middle of a 20 unit view.
    const SQUARE_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20">
        <rect x="5" y="5" width="10" height="10" fill="#000000"/></svg>"##;

    fn key() -> TextureKey {
        let image = Image::from_rgba(1, 1, vec![0; BYTES_PER_PIXEL]).expect("an image");
        TextureKey::Image(image.id())
    }

    #[test]
    fn test_a_texture_not_drawn_for_a_while_is_let_go() {
        let mut cache = TextureCache::new(usize::MAX);
        let (kept, dropped) = (key(), key());
        cache.insert(kept, 4, ());
        cache.insert(dropped, 4, ());
        for _ in 0..=EVICT_AFTER_FRAMES {
            assert!(cache.touch(kept));
            cache.end_frame();
        }
        assert!(cache.touch(dropped), "drawn within the window, kept");
        for _ in 0..=EVICT_AFTER_FRAMES + 1 {
            cache.touch(kept);
            cache.end_frame();
        }
        assert!(cache.get(kept).is_some());
        assert!(cache.get(dropped).is_none());
        assert_eq!(cache.total, 4);
    }

    #[test]
    fn test_over_budget_the_least_recently_drawn_go_but_never_this_frames() {
        let mut cache = TextureCache::new(10);
        let (oldest, older, current) = (key(), key(), key());
        cache.insert(oldest, 6, ());
        cache.end_frame();
        cache.insert(older, 6, ());
        cache.end_frame();
        // 18 bytes over a budget of 10: the oldest goes, then the older.
        cache.insert(current, 6, ());
        cache.end_frame();
        assert!(cache.get(oldest).is_none());
        assert!(cache.get(older).is_none());
        assert!(cache.get(current).is_some());
        // A frame needing more than the budget keeps all it drew.
        let (a, b) = (key(), key());
        cache.insert(a, 20, ());
        cache.insert(b, 20, ());
        cache.touch(current);
        cache.end_frame();
        assert!(cache.get(a).is_some() && cache.get(b).is_some());
    }

    #[test]
    fn test_a_lowered_budget_lets_textures_go_at_the_end_of_the_next_frame() {
        let mut cache = TextureCache::new(DEFAULT_BUDGET_BYTES);
        let (older, newer) = (key(), key());
        cache.insert(older, 8, ());
        cache.end_frame();
        cache.insert(newer, 8, ());
        cache.end_frame();
        assert!(cache.get(older).is_some(), "16 bytes fit the default");
        cache.budget = 10;
        cache.end_frame();
        assert!(cache.get(older).is_none(), "the least recently drawn went");
        assert!(cache.get(newer).is_some());
        assert_eq!(cache.total, 8);
    }

    #[test]
    fn test_replacing_a_texture_counts_its_bytes_once() {
        let mut cache = TextureCache::new(usize::MAX);
        let same = key();
        cache.insert(same, 8, ());
        cache.insert(same, 12, ());
        assert_eq!(cache.total, 12);
    }

    #[test]
    fn test_an_image_stretches_over_its_rect_and_an_icon_takes_its_tint() {
        let theme = Theme::dark();
        let (red, green, blue, white) = (
            Rgb::new(255, 0, 0),
            Rgb::new(0, 255, 0),
            Rgb::new(0, 0, 255),
            Rgb::new(255, 255, 255),
        );
        let pixels = [red, green, blue, white]
            .iter()
            .flat_map(|color| [color.r, color.g, color.b, u8::MAX])
            .collect();
        let image = Image::from_rgba(2, 2, pixels).expect("an image");
        let icon = Svg::parse(SQUARE_SVG.as_bytes()).expect("an svg");
        let Some(snapshot) = offscreen::render(100, 50, |frame| {
            frame.clear(Rgba::from(theme.background));
            frame.draw_image(&image, Rect::new(0.0, 0.0, 40.0, 40.0));
            frame.draw_tinted_svg(&icon, Rect::new(50.0, 0.0, 40.0, 40.0), theme.accent);
        }) else {
            return;
        };
        snapshot.assert_pixel(5.0, 5.0, red, "the top left texel");
        snapshot.assert_pixel(35.0, 5.0, green, "the top right texel");
        snapshot.assert_pixel(5.0, 35.0, blue, "the bottom left texel");
        snapshot.assert_pixel(35.0, 35.0, white, "the bottom right texel");
        snapshot.assert_pixel(45.0, 20.0, theme.background, "between them");
        snapshot.assert_pixel(70.0, 20.0, theme.accent, "the icon, tinted");
        snapshot.assert_pixel(52.0, 2.0, theme.background, "outside its shape");
    }

    #[test]
    fn test_an_app_texture_draws_what_was_rendered_into_it_and_clips_like_an_image() {
        let Some(gpu) = offscreen::gpu() else {
            return;
        };
        let (red, blue) = (Rgb::new(255, 0, 0), Rgb::new(0, 0, 255));
        let texture = GpuTexture::new(&gpu, 2, 1).expect("a texture");
        let pixels: Vec<u8> = [red, blue]
            .iter()
            .flat_map(|color| [color.r, color.g, color.b, u8::MAX])
            .collect();
        assert!(matches!(
            texture.write_rgba(&gpu, &pixels[..7]),
            Err(ImageError::WrongLength(7))
        ));
        texture
            .write_rgba(&gpu, &pixels)
            .expect("the texture's pixels");
        let theme = Theme::dark();
        let Some(snapshot) = offscreen::render(100, 50, |frame| {
            frame.clear(Rgba::from(theme.background));
            frame.draw_texture(&texture, Rect::new(0.0, 0.0, 40.0, 40.0));
            frame.clipped(Rect::new(70.0, 0.0, 20.0, 40.0), |frame| {
                frame.draw_texture(&texture, Rect::new(50.0, 0.0, 40.0, 40.0));
            });
        }) else {
            return;
        };
        snapshot.assert_pixel(5.0, 20.0, red, "the left texel");
        snapshot.assert_pixel(35.0, 20.0, blue, "the right texel");
        snapshot.assert_pixel(60.0, 20.0, theme.background, "clipped away");
        snapshot.assert_pixel(85.0, 20.0, blue, "the part the clip shows");
        assert!(matches!(
            GpuTexture::new(&gpu, 0, 4),
            Err(ImageError::Empty)
        ));
    }

    #[test]
    fn test_what_is_written_through_the_srgb_view_draws_encoded() {
        let Some(gpu) = offscreen::gpu() else {
            return;
        };
        let texture = GpuTexture::new(&gpu, 4, 4).expect("a texture");
        let Some(view) = texture.srgb_view() else {
            return;
        };
        // Linear 0.2158 is sRGB 128: a mid grey once encoded.
        let linear = 0.215_860_5;
        let mut encoder = gpu.device().create_command_encoder(&Default::default());
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        a: 1.0,
                        b: linear,
                        g: linear,
                        r: linear,
                    }),
                    store: wgpu::StoreOp::Store,
                },
                resolve_target: None,
                view: &view,
            })],
            ..Default::default()
        });
        gpu.queue().submit([encoder.finish()]);
        let Some(snapshot) = offscreen::render(10, 10, |frame| {
            frame.draw_texture(&texture, Rect::new(0.0, 0.0, 10.0, 10.0));
        }) else {
            return;
        };
        snapshot.assert_pixel(5.0, 5.0, Rgb::new(128, 128, 128), "the encoded grey");
    }

    #[test]
    fn test_with_opacity_fades_images_and_boxes_alike_over_the_background() {
        let white = Rgb::new(255, 255, 255);
        let pixels = [white; 4]
            .iter()
            .flat_map(|color| [color.r, color.g, color.b, u8::MAX])
            .collect();
        let image = Image::from_rgba(2, 2, pixels).expect("an image");
        let Some(snapshot) = offscreen::render(100, 50, |frame| {
            frame.clear(Rgba::BLACK);
            frame.with_opacity(0.5, |frame| {
                frame.draw_image(&image, Rect::new(0.0, 0.0, 40.0, 40.0));
                frame.fill_rect(Rect::new(50.0, 0.0, 40.0, 40.0), white);
            });
        }) else {
            return;
        };
        let image_pixel = snapshot.pixel(20.0, 20.0);
        let box_pixel = snapshot.pixel(70.0, 20.0);
        assert!(
            image_pixel.r > 0 && image_pixel.r < u8::MAX,
            "half way to white: {image_pixel:?}"
        );
        assert!(
            image_pixel.r.abs_diff(box_pixel.r) <= 1,
            "faded the same way, but for rounding: {image_pixel:?} {box_pixel:?}"
        );
    }

    #[test]
    fn test_a_multiplied_highlight_keeps_black_black_and_a_screened_one_white_white() {
        let (black, white) = (Rgb::new(0, 0, 0), Rgb::new(255, 255, 255));
        // Yellow, two thirds opaque, as a search match's highlight.
        let highlight = Image::from_rgba(1, 1, vec![255, 213, 79, 170]).expect("an image");
        let Some(snapshot) = offscreen::render(100, 100, |frame| {
            frame.clear(Rgba::BLACK);
            frame.fill_rect(Rect::new(0.0, 0.0, 50.0, 100.0), white);
            frame.with_blend(Blend::Multiply, |frame| {
                frame.draw_image(&highlight, Rect::new(0.0, 0.0, 100.0, 50.0));
            });
            frame.with_blend(Blend::Screen, |frame| {
                frame.draw_image(&highlight, Rect::new(0.0, 50.0, 100.0, 50.0));
            });
        }) else {
            return;
        };
        snapshot.assert_pixel(75.0, 25.0, black, "black text under a multiplied highlight");
        snapshot.assert_pixel(25.0, 75.0, white, "white text under a screened one");
        let paper = snapshot.pixel(25.0, 25.0);
        assert!(
            paper.r == u8::MAX && paper.b < 200,
            "the light page tinted yellow: {paper:?}"
        );
        let dark = snapshot.pixel(75.0, 75.0);
        assert!(
            dark.r > 100 && dark.b < dark.r,
            "the dark page lit yellow: {dark:?}"
        );
    }

    #[test]
    fn test_a_fill_drawn_after_an_image_covers_it_and_one_drawn_before_is_covered() {
        let theme = Theme::dark();
        let red = Rgb::new(255, 0, 0);
        let pixels = [red; 4]
            .iter()
            .flat_map(|color| [color.r, color.g, color.b, u8::MAX])
            .collect();
        let image = Image::from_rgba(2, 2, pixels).expect("an image");
        let Some(snapshot) = offscreen::render(100, 50, |frame| {
            frame.clear(Rgba::from(theme.background));
            frame.fill_rect(Rect::new(0.0, 0.0, 40.0, 40.0), theme.accent);
            frame.draw_image(&image, Rect::new(0.0, 0.0, 40.0, 40.0));
            frame.fill_rect(Rect::new(10.0, 10.0, 10.0, 10.0), theme.danger);
        }) else {
            return;
        };
        snapshot.assert_pixel(5.0, 5.0, red, "the image over the fill before it");
        snapshot.assert_pixel(15.0, 15.0, theme.danger, "the fill after it, on top");
        snapshot.assert_pixel(30.0, 30.0, red, "the image beside the later fill");
    }

    #[test]
    fn test_a_clipped_image_shows_only_its_part_inside_the_clip_unsqueezed() {
        let theme = Theme::dark();
        let (red, green) = (Rgb::new(255, 0, 0), Rgb::new(0, 255, 0));
        let pixels = [red, green, red, green]
            .iter()
            .flat_map(|color| [color.r, color.g, color.b, u8::MAX])
            .collect();
        let image = Image::from_rgba(2, 2, pixels).expect("an image");
        let Some(snapshot) = offscreen::render(100, 50, |frame| {
            frame.clear(Rgba::from(theme.background));
            frame.clipped(Rect::new(30.0, 0.0, 100.0, 50.0), |frame| {
                frame.draw_image(&image, Rect::new(0.0, 0.0, 40.0, 40.0));
            });
        }) else {
            return;
        };
        snapshot.assert_pixel(10.0, 20.0, theme.background, "left of the clip");
        snapshot.assert_pixel(35.0, 20.0, green, "the right texel, where it was");
        snapshot.assert_pixel(45.0, 20.0, theme.background, "past the image");
    }
}
