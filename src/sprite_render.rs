//! Real wgpu render path for [`crate::hd2d_postfx::Sprite3D`]. Builds a
//! complete vertex + fragment pipeline (no GBuffer dependency), uploads a
//! tinted sprite, draws into an offscreen RGBA8 texture, and returns the
//! readback bytes. Intended both as the production starting point for
//! HD-2D rendering and as a deterministic CPU-side smoke test that confirms
//! the rendering path end-to-end on a real GPU.

use crate::hd2d_postfx::Sprite3D;

/// Complete WGSL containing a vertex stage (builds a unit quad billboard)
/// and a fragment stage (textured + tinted). Designed to compile under
/// `Limits::downlevel_defaults()`.
#[must_use]
pub const fn sprite3d_pipeline_wgsl() -> &'static str {
    r"
struct Frame {
    view_proj: mat4x4<f32>,
    sprite_pos: vec4<f32>, // xyz = world position, w = size
    tint:       vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: Frame;
@group(1) @binding(0) var atlas: texture_2d<f32>;
@group(1) @binding(1) var atlas_sampler: sampler;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    // Two-triangle strip for a billboard quad in NDC, then translated into
    // world-space via sprite_pos.xyz.
    var positions = array<vec2<f32>, 6>(
        vec2<f32>(-0.5, -0.5),
        vec2<f32>( 0.5, -0.5),
        vec2<f32>(-0.5,  0.5),
        vec2<f32>(-0.5,  0.5),
        vec2<f32>( 0.5, -0.5),
        vec2<f32>( 0.5,  0.5),
    );
    var uvs = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0),
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(1.0, 0.0),
    );
    let p = positions[vid] * frame.sprite_pos.w;
    let world = vec4<f32>(p.x + frame.sprite_pos.x,
                          p.y + frame.sprite_pos.y,
                          frame.sprite_pos.z,
                          1.0);

    var out: VsOut;
    out.clip_pos = frame.view_proj * world;
    out.uv = uvs[vid];
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let tex_color = textureSample(atlas, atlas_sampler, in.uv);
    return tex_color * frame.tint;
}
"
}

/// Errors that can come out of [`render_sprite_to_rgba8`].
#[derive(Debug)]
pub enum SpriteRenderError {
    NoAdapter,
    NoDevice(String),
    PixelLayout(String),
}

impl std::fmt::Display for SpriteRenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoAdapter => f.write_str("no wgpu adapter available"),
            Self::NoDevice(msg) => write!(f, "device init: {msg}"),
            Self::PixelLayout(msg) => write!(f, "pixel layout: {msg}"),
        }
    }
}

impl std::error::Error for SpriteRenderError {}

/// Render the given [`Sprite3D`] into a `width × height` RGBA8 buffer
/// using a fresh wgpu device. `atlas_rgba8` is the sprite texture
/// (`atlas_width * atlas_height * 4` bytes).
///
/// The view-projection matrix is hard-coded to an orthographic camera
/// that maps world `(-1, -1) .. (1, 1)` to the viewport — adequate for a
/// 2D / HD-2D billboard validation pass.
///
/// # Errors
/// Returns [`SpriteRenderError`] when the wgpu adapter / device fail to
/// initialise, or when the requested viewport size produces an invalid
/// row layout.
#[cfg(feature = "gpu")]
pub fn render_sprite_to_rgba8(
    sprite: &Sprite3D,
    atlas_rgba8: &[u8],
    atlas_width: u32,
    atlas_height: u32,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, SpriteRenderError> {
    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::default(),
        compatible_surface: None,
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }))
    .map_err(|_| SpriteRenderError::NoAdapter)?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("sprite_render"),
        required_features: wgpu::Features::empty(),
        required_limits: wgpu::Limits::downlevel_defaults(),
        memory_hints: wgpu::MemoryHints::default(),
        trace: wgpu::Trace::Off,
        default_queue: wgpu::QueueDescriptor::default(),
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
    }))
    .map_err(|e| SpriteRenderError::NoDevice(format!("{e:?}")))?;

    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("sprite3d"),
        source: wgpu::ShaderSource::Wgsl(sprite3d_pipeline_wgsl().into()),
    });

    // Frame uniform layout matches the WGSL struct ordering.
    let view_proj = orthographic_matrix(-1.5, 1.5, -1.5, 1.5, -1.0, 1.0);
    let mut frame_bytes = Vec::with_capacity(96);
    for v in view_proj {
        frame_bytes.extend_from_slice(&v.to_le_bytes());
    }
    for v in [
        sprite.position.x(),
        sprite.position.y(),
        sprite.position.z(),
        sprite.size,
    ] {
        frame_bytes.extend_from_slice(&v.to_le_bytes());
    }
    let tint = [sprite.tint.r, sprite.tint.g, sprite.tint.b, sprite.tint.a];
    for v in tint {
        frame_bytes.extend_from_slice(&v.to_le_bytes());
    }

    let uniform = buffer_via_queue(
        &device,
        &queue,
        "uniform",
        &frame_bytes,
        wgpu::BufferUsages::UNIFORM,
    );

    // Atlas texture upload.
    let atlas = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("atlas"),
        size: wgpu::Extent3d {
            width: atlas_width,
            height: atlas_height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &atlas,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        atlas_rgba8,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(atlas_width * 4),
            rows_per_image: Some(atlas_height),
        },
        wgpu::Extent3d {
            width: atlas_width,
            height: atlas_height,
            depth_or_array_layers: 1,
        },
    );
    let atlas_view = atlas.create_view(&wgpu::TextureViewDescriptor::default());
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("nearest"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Nearest,
        min_filter: wgpu::FilterMode::Nearest,
        ..Default::default()
    });

    let group0_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("g0"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    });
    let group1_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("g1"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
                count: None,
            },
        ],
    });

    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("sprite3d"),
        bind_group_layouts: &[Some(&group0_layout), Some(&group1_layout)],
        immediate_size: 0,
    });

    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("sprite3d"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });

    let g0 = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("g0"),
        layout: &group0_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        }],
    });
    let g1 = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("g1"),
        layout: &group1_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&atlas_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
        ],
    });

    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("target"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());

    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("draw"),
    });
    {
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("rp"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.0,
                        g: 0.0,
                        b: 0.05,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &g0, &[]);
        pass.set_bind_group(1, &g1, &[]);
        pass.draw(0..6, 0..1);
    }

    // Texture → readback buffer.
    let unpadded_row = width * 4;
    let padded_row = align_up(unpadded_row, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buf_size = u64::from(padded_row) * u64::from(height);
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: buf_size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &target,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_row),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    crate::gpu_wait::before_host_read(&mut enc, &readback);
    queue.submit(std::iter::once(enc.finish()));

    crate::gpu_wait::read_buffer(&device, &readback, |data| {
        // strip the padding of each row
        let mut out = Vec::with_capacity((unpadded_row * height) as usize);
        for row in 0..height {
            let start = (row * padded_row) as usize;
            out.extend_from_slice(&data[start..start + unpadded_row as usize]);
        }
        out
    })
    .map_err(SpriteRenderError::PixelLayout)
}

#[inline]
const fn align_up(v: u32, alignment: u32) -> u32 {
    (v + alignment - 1) & !(alignment - 1)
}

/// Build a simple orthographic projection matrix in column-major order
/// (matches wgpu / glam expectations).
fn orthographic_matrix(l: f32, r: f32, b: f32, t: f32, n: f32, f: f32) -> [f32; 16] {
    let rl = r - l;
    let tb = t - b;
    let fne = f - n;
    [
        2.0 / rl,
        0.0,
        0.0,
        0.0,
        0.0,
        2.0 / tb,
        0.0,
        0.0,
        0.0,
        0.0,
        1.0 / fne,
        0.0,
        -(r + l) / rl,
        -(t + b) / tb,
        -n / fne,
        1.0,
    ]
}

/// A buffer of `bytes`, written through the queue. A buffer that cannot be made is an error of the
/// device (its error scope gets it); `wgpu::util::DeviceExt::create_buffer_init` panics there,
/// because it maps the buffer it has just asked for
pub(crate) fn buffer_via_queue(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    bytes: &[u8],
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes.len() as u64,
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&buffer, 0, bytes);
    buffer
}

/// WGSL for an SDF-glyph quad — samples a luminance-encoded SDF where
/// values around `128` mark the glyph contour, applies a `smoothstep`
/// edge, and tints the result.
#[must_use]
pub const fn sdf_glyph_wgsl() -> &'static str {
    r"
struct Frame {
    view_proj: mat4x4<f32>,
    sprite_pos: vec4<f32>,
    tint:       vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: Frame;
@group(1) @binding(0) var atlas: texture_2d<f32>;
@group(1) @binding(1) var atlas_sampler: sampler;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var positions = array<vec2<f32>, 6>(
        vec2<f32>(-0.5, -0.5),
        vec2<f32>( 0.5, -0.5),
        vec2<f32>(-0.5,  0.5),
        vec2<f32>(-0.5,  0.5),
        vec2<f32>( 0.5, -0.5),
        vec2<f32>( 0.5,  0.5),
    );
    var uvs = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0),
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(1.0, 0.0),
    );
    let p = positions[vid] * frame.sprite_pos.w;
    let world = vec4<f32>(p.x + frame.sprite_pos.x,
                          p.y + frame.sprite_pos.y,
                          frame.sprite_pos.z,
                          1.0);
    var out: VsOut;
    out.clip_pos = frame.view_proj * world;
    out.uv = uvs[vid];
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    // Atlas stores SDF where >0.5 = inside the glyph (we map 0..255 → 0..1).
    let s = textureSample(atlas, atlas_sampler, in.uv).r;
    let edge = 0.5;
    let smoothing = 0.06;
    let alpha = smoothstep(edge - smoothing, edge + smoothing, s);
    var color = frame.tint;
    color.a = color.a * alpha;
    return color;
}
"
}

/// Render a single SDF glyph (e.g. from [`crate::bridge::SdfFontProvider`])
/// to an RGBA8 buffer. `glyph_sdf` is a `glyph_w × glyph_h` array of
/// 0..255 values where pixels around `128` are at the glyph contour.
///
/// # Errors
/// Returns [`SpriteRenderError`] when the wgpu adapter / device fail to
/// initialise.
#[cfg(feature = "gpu")]
pub fn render_glyph_to_rgba8(
    glyph_sdf: &[u8],
    glyph_w: u32,
    glyph_h: u32,
    tint: crate::math::Color,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, SpriteRenderError> {
    // Repack the single-channel SDF as RGBA8 (stick the value into all
    // four channels so a generic texture format works).
    assert_eq!(glyph_sdf.len(), (glyph_w * glyph_h) as usize);
    let mut atlas = Vec::with_capacity((glyph_w * glyph_h * 4) as usize);
    for &s in glyph_sdf {
        atlas.extend_from_slice(&[s, s, s, 255]);
    }
    let sprite = Sprite3D {
        position: crate::math::Vec3::ZERO,
        size: 1.5,
        texture_id: 0,
        tint,
        mode: crate::hd2d_postfx::SpriteMode::Unlit,
        billboard_bias: 1.0,
    };
    render_with_wgsl(
        sdf_glyph_wgsl(),
        &sprite,
        &atlas,
        glyph_w,
        glyph_h,
        width,
        height,
    )
}

/// Internal helper that the two `render_*` entry points share. Lets us
/// pick a different WGSL fragment stage while reusing the rest of the
/// pipeline scaffolding.
#[cfg(feature = "gpu")]
fn render_with_wgsl(
    wgsl: &str,
    sprite: &Sprite3D,
    atlas_rgba8: &[u8],
    atlas_width: u32,
    atlas_height: u32,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, SpriteRenderError> {
    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::default(),
        compatible_surface: None,
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }))
    .map_err(|_| SpriteRenderError::NoAdapter)?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("glyph_render"),
        required_features: wgpu::Features::empty(),
        required_limits: wgpu::Limits::downlevel_defaults(),
        memory_hints: wgpu::MemoryHints::default(),
        trace: wgpu::Trace::Off,
        default_queue: wgpu::QueueDescriptor::default(),
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
    }))
    .map_err(|e| SpriteRenderError::NoDevice(format!("{e:?}")))?;

    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("frag"),
        source: wgpu::ShaderSource::Wgsl(wgsl.into()),
    });
    let view_proj = orthographic_matrix(-1.5, 1.5, -1.5, 1.5, -1.0, 1.0);
    let mut frame_bytes = Vec::with_capacity(96);
    for v in view_proj {
        frame_bytes.extend_from_slice(&v.to_le_bytes());
    }
    for v in [
        sprite.position.x(),
        sprite.position.y(),
        sprite.position.z(),
        sprite.size,
    ] {
        frame_bytes.extend_from_slice(&v.to_le_bytes());
    }
    let tint = [sprite.tint.r, sprite.tint.g, sprite.tint.b, sprite.tint.a];
    for v in tint {
        frame_bytes.extend_from_slice(&v.to_le_bytes());
    }
    let uniform = buffer_via_queue(
        &device,
        &queue,
        "uniform",
        &frame_bytes,
        wgpu::BufferUsages::UNIFORM,
    );

    let atlas_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("atlas"),
        size: wgpu::Extent3d {
            width: atlas_width,
            height: atlas_height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &atlas_tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        atlas_rgba8,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(atlas_width * 4),
            rows_per_image: Some(atlas_height),
        },
        wgpu::Extent3d {
            width: atlas_width,
            height: atlas_height,
            depth_or_array_layers: 1,
        },
    );
    let atlas_view = atlas_tex.create_view(&wgpu::TextureViewDescriptor::default());
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("nearest"),
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });

    let group0_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("g0"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    });
    let group1_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("g1"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("glyph"),
        bind_group_layouts: &[Some(&group0_layout), Some(&group1_layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("glyph"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });
    let g0 = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("g0"),
        layout: &group0_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        }],
    });
    let g1 = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("g1"),
        layout: &group1_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&atlas_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
        ],
    });
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("target"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("draw"),
    });
    {
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("rp"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &g0, &[]);
        pass.set_bind_group(1, &g1, &[]);
        pass.draw(0..6, 0..1);
    }
    let unpadded_row = width * 4;
    let padded_row = align_up(unpadded_row, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buf_size = u64::from(padded_row) * u64::from(height);
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: buf_size,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &target,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_row),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    crate::gpu_wait::before_host_read(&mut enc, &readback);
    queue.submit(std::iter::once(enc.finish()));

    crate::gpu_wait::read_buffer(&device, &readback, |data| {
        // strip the padding of each row
        let mut out = Vec::with_capacity((unpadded_row * height) as usize);
        for row in 0..height {
            let start = (row * padded_row) as usize;
            out.extend_from_slice(&data[start..start + unpadded_row as usize]);
        }
        out
    })
    .map_err(SpriteRenderError::PixelLayout)
}

/// The four world-space corners of a [`Sprite3D`] seen from `camera`, in the order
/// (-x, -y), (+x, -y), (-x, +y), (+x, +y) of the quad (texture u 0 at -x, v 0 at +y).
///
/// The facing normal is `normalize(lerp(n0, n1, billboard_bias))`, where `n0` is the world
/// plane's normal `+Z` flipped to `-Z` when the camera is behind that plane, and `n1` is the
/// horizontal direction from the sprite to the camera (`n0` when it is shorter than 1e-6).
/// Up is world `+Y`; right is `normalize(cross(up, n))`. Both normals are horizontal, so the
/// quad stays upright and the interpolation never passes through zero length.
///
/// `None` for a non-finite position, size or camera, a size that is not positive, or a bias
/// outside `0..=1`.
#[must_use]
pub fn billboard_corners(sprite: &Sprite3D, camera: [f32; 3]) -> Option<[[f32; 3]; 4]> {
    let p = sprite.position.0;
    let b = sprite.billboard_bias;
    let finite = p.is_finite() && camera.iter().all(|c| c.is_finite()) && sprite.size.is_finite();
    if !finite || sprite.size <= 0.0 || !(0.0..=1.0).contains(&b) {
        return None;
    }
    let to_cam = [camera[0] - p.x, camera[1] - p.y, camera[2] - p.z];
    let n0 = if to_cam[2] < 0.0 {
        [0.0, 0.0, -1.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    let flat = to_cam[0].hypot(to_cam[2]);
    let n1 = if flat < 1e-6 {
        n0
    } else {
        [to_cam[0] / flat, 0.0, to_cam[2] / flat]
    };
    let mixed = [
        n0[0].mul_add(1.0 - b, n1[0] * b),
        0.0,
        n0[2].mul_add(1.0 - b, n1[2] * b),
    ];
    let len = mixed[0].hypot(mixed[2]);
    let n = if len < 1e-6 {
        n0
    } else {
        [mixed[0] / len, 0.0, mixed[2] / len]
    };
    // cross((0, 1, 0), n) = (n.z, 0, -n.x), of length 1 because n is a horizontal unit vector
    let right = [n[2], 0.0, -n[0]];
    let h = sprite.size * 0.5;
    let corner = |sx: f32, sy: f32| {
        [
            (sx * h).mul_add(right[0], p.x),
            sy.mul_add(h, p.y),
            (sx * h).mul_add(right[2], p.z),
        ]
    };
    Some([
        corner(-1.0, -1.0),
        corner(1.0, -1.0),
        corner(-1.0, 1.0),
        corner(1.0, 1.0),
    ])
}

/// The shader of [`DepthSpriteRenderer`]: quads whose corners the CPU placed
/// ([`billboard_corners`]), the scene's `view_proj`, a nearest-sampled atlas times the tint.
/// `fs_cutout` discards alpha below 0.5 (and the pipeline writes depth); `fs_blend` keeps every
/// alpha (and the pipeline does not write depth)
#[must_use]
pub const fn depth_sprite_wgsl() -> &'static str {
    r"
struct Frame {
    view_proj: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> frame: Frame;
@group(1) @binding(0) var atlas: texture_2d<f32>;
@group(1) @binding(1) var atlas_sampler: sampler;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) tint: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) tint: vec4<f32>,
};

@vertex
fn vs_main(v: VsIn) -> VsOut {
    var out: VsOut;
    out.clip_pos = frame.view_proj * vec4<f32>(v.pos, 1.0);
    out.uv = v.uv;
    out.tint = v.tint;
    return out;
}

@fragment
fn fs_cutout(in: VsOut) -> @location(0) vec4<f32> {
    let c = textureSample(atlas, atlas_sampler, in.uv) * in.tint;
    if (c.a < 0.5) {
        discard;
    }
    return c;
}

@fragment
fn fs_blend(in: VsOut) -> @location(0) vec4<f32> {
    return textureSample(atlas, atlas_sampler, in.uv) * in.tint;
}
"
}

/// Why [`DepthSpriteRenderer`] refused a draw
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DepthSpriteError {
    /// A sample count other than 1 or 4
    BadSamples(u32),
    /// The renderer and the kept scene differ in samples per pixel
    SampleCountMismatch {
        /// The renderer's samples
        renderer: u32,
        /// The scene's samples
        scene: u32,
    },
    /// The renderer and the kept scene differ in colour format
    FormatMismatch,
    /// A non-finite `view_proj` or camera
    BadCamera,
    /// A sprite [`billboard_corners`] refuses, or a non-finite tint
    BadSprite {
        /// The sprite's index in the list
        index: usize,
    },
    /// A sprite whose mode is not `Unlit` (this renderer does no lighting)
    UnsupportedMode {
        /// The sprite's index in the list
        index: usize,
    },
    /// A sprite whose `texture_id` names no atlas in the list
    NoAtlas {
        /// The sprite's index in the list
        index: usize,
        /// Its `texture_id`
        texture_id: u32,
    },
    /// An atlas of zero size, too large, or with the wrong number of bytes
    BadAtlas(String),
}

impl std::fmt::Display for DepthSpriteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadSamples(n) => write!(f, "{n} samples, 1 or 4"),
            Self::SampleCountMismatch { renderer, scene } => write!(
                f,
                "the sprite renderer draws {renderer} samples, the scene has {scene}"
            ),
            Self::FormatMismatch => {
                f.write_str("the sprite renderer and the scene differ in format")
            }
            Self::BadCamera => f.write_str("a non-finite view_proj or camera"),
            Self::BadSprite { index } => {
                write!(f, "sprite {index}: bad position, size, bias or tint")
            }
            Self::UnsupportedMode { index } => {
                write!(f, "sprite {index}: only Unlit sprites are drawn here")
            }
            Self::NoAtlas { index, texture_id } => {
                write!(f, "sprite {index}: no atlas {texture_id}")
            }
            Self::BadAtlas(e) => write!(f, "bad atlas: {e}"),
        }
    }
}

impl std::error::Error for DepthSpriteError {}

/// The order sprites are drawn in: cutout sprites (tint alpha 1), then blended ones (tint alpha
/// below 1), each group back to front by the squared distance from the camera to the sprite's
/// position, ties by index. Returns `(index, blended)` pairs
#[must_use]
pub fn depth_sprite_order(sprites: &[Sprite3D], camera: [f32; 3]) -> Vec<(usize, bool)> {
    let key = |s: &Sprite3D| {
        let p = s.position.0;
        let d = [camera[0] - p.x, camera[1] - p.y, camera[2] - p.z];
        d[2].mul_add(d[2], d[0].mul_add(d[0], d[1] * d[1]))
    };
    let mut order: Vec<(usize, bool)> = sprites
        .iter()
        .enumerate()
        .map(|(i, s)| (i, s.tint.a < 1.0))
        .collect();
    order.sort_by(|&(a, ba), &(b, bb)| {
        ba.cmp(&bb)
            .then(key(&sprites[b]).total_cmp(&key(&sprites[a])))
            .then(a.cmp(&b))
    });
    order
}

#[cfg(feature = "gpu")]
pub use depth_gpu::{DepthSpriteRenderer, SpriteAtlas};

#[cfg(feature = "gpu")]
mod depth_gpu {
    use super::{
        billboard_corners, buffer_via_queue, depth_sprite_order, depth_sprite_wgsl,
        DepthSpriteError,
    };
    use crate::hd2d_postfx::{Sprite3D, SpriteMode};
    use crate::vrm_render::SceneDepth;

    const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
    /// pos (3) + uv (2) + tint (4) floats
    const VERTEX_FLOATS: usize = 9;

    /// An image sprites sample, made by [`DepthSpriteRenderer::atlas`]
    pub struct SpriteAtlas {
        bind: wgpu::BindGroup,
    }

    /// Draws [`Sprite3D`] quads into a scene a
    /// [`crate::vrm_render::ToonRenderer::draw_parts_terms_keep_depth_into`] kept, on the same
    /// device: they are depth-tested against the 3D parts (and each other), with the scene's
    /// samples per pixel, and with 4 samples this pass resolves the image
    pub struct DepthSpriteRenderer {
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
        samples: u32,
        cutout: wgpu::RenderPipeline,
        blend: wgpu::RenderPipeline,
        frame_layout: wgpu::BindGroupLayout,
        atlas_layout: wgpu::BindGroupLayout,
        sampler: wgpu::Sampler,
    }

    impl DepthSpriteRenderer {
        /// A renderer on the 3D renderer's device and queue, for images of `format` drawn with
        /// `samples` per pixel (the same as the 3D renderer's)
        ///
        /// # Errors
        ///
        /// [`DepthSpriteError::BadSamples`] for a count other than 1 or 4
        #[allow(clippy::too_many_lines)]
        pub fn new(
            device: wgpu::Device,
            queue: wgpu::Queue,
            format: wgpu::TextureFormat,
            samples: u32,
        ) -> Result<Self, DepthSpriteError> {
            if samples != 1 && samples != 4 {
                return Err(DepthSpriteError::BadSamples(samples));
            }
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("depth sprite"),
                source: wgpu::ShaderSource::Wgsl(depth_sprite_wgsl().into()),
            });
            let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("depth sprite frame"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });
            let atlas_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("depth sprite atlas"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("depth sprite"),
                bind_group_layouts: &[Some(&frame_layout), Some(&atlas_layout)],
                immediate_size: 0,
            });
            let pipeline = |entry: &str, write_depth: bool| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(entry),
                    layout: Some(&layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vs_main"),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        buffers: &[Some(wgpu::VertexBufferLayout {
                            array_stride: (VERTEX_FLOATS * 4) as u64,
                            step_mode: wgpu::VertexStepMode::Vertex,
                            attributes: &wgpu::vertex_attr_array![
                                0 => Float32x3, 1 => Float32x2, 2 => Float32x4
                            ],
                        })],
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some(entry),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format,
                            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    primitive: wgpu::PrimitiveState {
                        topology: wgpu::PrimitiveTopology::TriangleList,
                        cull_mode: None,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: DEPTH,
                        depth_write_enabled: Some(write_depth),
                        depth_compare: Some(wgpu::CompareFunction::Less),
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: wgpu::MultisampleState {
                        count: samples,
                        mask: !0,
                        alpha_to_coverage_enabled: false,
                    },
                    multiview_mask: None,
                    cache: None,
                })
            };
            let cutout = pipeline("fs_cutout", true);
            let blend = pipeline("fs_blend", false);
            let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("depth sprite nearest"),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                mag_filter: wgpu::FilterMode::Nearest,
                min_filter: wgpu::FilterMode::Nearest,
                ..Default::default()
            });
            Ok(Self {
                device,
                queue,
                format,
                samples,
                cutout,
                blend,
                frame_layout,
                atlas_layout,
                sampler,
            })
        }

        /// Uploads a `width` x `height` RGBA8 image (rows top first) for sprites to sample
        ///
        /// # Errors
        ///
        /// [`DepthSpriteError::BadAtlas`] for a zero size, one past the device's limit, or a
        /// byte count other than `width * height * 4`
        pub fn atlas(
            &self,
            width: u32,
            height: u32,
            rgba: &[u8],
        ) -> Result<SpriteAtlas, DepthSpriteError> {
            let max = self.device.limits().max_texture_dimension_2d;
            if width == 0 || height == 0 || width > max || height > max {
                return Err(DepthSpriteError::BadAtlas(format!("{width} x {height}")));
            }
            let want = u64::from(width) * u64::from(height) * 4;
            if u64::try_from(rgba.len()).ok() != Some(want) {
                return Err(DepthSpriteError::BadAtlas(format!(
                    "{} bytes for {width} x {height}",
                    rgba.len()
                )));
            }
            let size = wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            };
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("depth sprite atlas"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: Some(height),
                },
                size,
            );
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("depth sprite atlas"),
                layout: &self.atlas_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            Ok(SpriteAtlas { bind })
        }

        /// Draws `sprites` into the kept `scene` and `view` (the view the scene was drawn
        /// into), with the scene's `view_proj` (column-major, as `ToonParams::view_proj`) and
        /// the camera's world position. Order: [`depth_sprite_order`]. Cutout sprites (tint
        /// alpha 1) discard texels below alpha 0.5 and write depth; blended ones (tint alpha
        /// below 1) write no depth. With 4 samples the pass resolves into `view`, with no
        /// sprite too
        ///
        /// # Errors
        ///
        /// [`DepthSpriteError::SampleCountMismatch`] / [`DepthSpriteError::FormatMismatch`]
        /// when the scene was drawn otherwise, [`DepthSpriteError::BadCamera`],
        /// [`DepthSpriteError::BadSprite`], [`DepthSpriteError::UnsupportedMode`],
        /// [`DepthSpriteError::NoAtlas`]; nothing is drawn then
        #[allow(clippy::too_many_lines)]
        pub fn draw(
            &self,
            scene: &SceneDepth<'_>,
            view_proj: [f32; 16],
            camera: [f32; 3],
            sprites: &[Sprite3D],
            atlases: &[&SpriteAtlas],
            view: &wgpu::TextureView,
        ) -> Result<(), DepthSpriteError> {
            if scene.samples() != self.samples {
                return Err(DepthSpriteError::SampleCountMismatch {
                    renderer: self.samples,
                    scene: scene.samples(),
                });
            }
            if scene.format() != self.format {
                return Err(DepthSpriteError::FormatMismatch);
            }
            if !view_proj.iter().chain(camera.iter()).all(|x| x.is_finite()) {
                return Err(DepthSpriteError::BadCamera);
            }
            let order = depth_sprite_order(sprites, camera);
            let mut vertices: Vec<f32> = Vec::with_capacity(sprites.len() * 6 * VERTEX_FLOATS);
            let mut draws: Vec<(usize, bool)> = Vec::with_capacity(sprites.len());
            for &(index, blended) in &order {
                let s = &sprites[index];
                if s.mode != SpriteMode::Unlit {
                    return Err(DepthSpriteError::UnsupportedMode { index });
                }
                let atlas = usize::try_from(s.texture_id)
                    .ok()
                    .filter(|&a| a < atlases.len());
                let Some(atlas) = atlas else {
                    return Err(DepthSpriteError::NoAtlas {
                        index,
                        texture_id: s.texture_id,
                    });
                };
                let tint = [s.tint.r, s.tint.g, s.tint.b, s.tint.a];
                if !tint.iter().all(|t| t.is_finite()) {
                    return Err(DepthSpriteError::BadSprite { index });
                }
                let c =
                    billboard_corners(s, camera).ok_or(DepthSpriteError::BadSprite { index })?;
                let uv = [[0.0, 1.0], [1.0, 1.0], [0.0, 0.0], [1.0, 0.0]];
                for k in [0usize, 1, 2, 2, 1, 3] {
                    vertices.extend_from_slice(&c[k]);
                    vertices.extend_from_slice(&uv[k]);
                    vertices.extend_from_slice(&tint);
                }
                draws.push((atlas, blended));
            }
            let frame = buffer_via_queue(
                &self.device,
                &self.queue,
                "depth sprite frame",
                bytemuck::cast_slice(&view_proj),
                wgpu::BufferUsages::UNIFORM,
            );
            let frame_bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("depth sprite frame"),
                layout: &self.frame_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame.as_entire_binding(),
                }],
            });
            let vbuf = (!vertices.is_empty()).then(|| {
                buffer_via_queue(
                    &self.device,
                    &self.queue,
                    "depth sprite vertices",
                    bytemuck::cast_slice(&vertices),
                    wgpu::BufferUsages::VERTEX,
                )
            });
            let mut enc = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("depth sprite"),
                });
            {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("depth sprite"),
                    // with 4 samples: load the kept multisampled colour and resolve into the
                    // view here; with 1: load the view itself
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: scene.msaa().unwrap_or(view),
                        resolve_target: scene.msaa().map(|_| view),
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: if scene.msaa().is_some() {
                                wgpu::StoreOp::Discard
                            } else {
                                wgpu::StoreOp::Store
                            },
                        },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: scene.depth(),
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Discard,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                if let Some(vbuf) = &vbuf {
                    pass.set_bind_group(0, &frame_bind, &[]);
                    pass.set_vertex_buffer(0, vbuf.slice(..));
                    for (k, &(atlas, blended)) in draws.iter().enumerate() {
                        pass.set_pipeline(if blended { &self.blend } else { &self.cutout });
                        pass.set_bind_group(1, &atlases[atlas].bind, &[]);
                        let first = u32::try_from(k * 6).unwrap_or(u32::MAX);
                        pass.draw(first..first.saturating_add(6), 0..1);
                    }
                }
            }
            self.queue.submit(Some(enc.finish()));
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hd2d_postfx::Sprite3D;
    use crate::math::{Color, Vec3};

    /// 4×4 solid-red atlas.
    fn red_atlas() -> (Vec<u8>, u32, u32) {
        let mut bytes = Vec::with_capacity(16 * 4);
        for _ in 0..16 {
            bytes.extend_from_slice(&[255, 0, 0, 255]);
        }
        (bytes, 4, 4)
    }

    #[test]
    fn depth_sprite_wgsl_parses_with_naga() {
        let m = naga::front::wgsl::parse_str(depth_sprite_wgsl()).expect("parse");
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&m)
        .expect("validate");
        let entries: Vec<&str> = m.entry_points.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(entries, ["vs_main", "fs_cutout", "fs_blend"]);
    }

    #[test]
    fn pipeline_wgsl_parses_with_naga() {
        let m = naga::front::wgsl::parse_str(sprite3d_pipeline_wgsl()).expect("parse");
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&m)
        .expect("validate");
    }

    #[cfg(feature = "gpu")]
    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn sprite_render_produces_red_pixel_in_center() {
        let (atlas, aw, ah) = red_atlas();
        let mut sprite = Sprite3D::new(Vec3::ZERO, 1.5, 0);
        sprite.tint = Color::WHITE;
        let rgba = render_sprite_to_rgba8(&sprite, &atlas, aw, ah, 64, 64).expect("render");
        assert_eq!(rgba.len(), 64 * 64 * 4);
        let off = (32 * 64 + 32) * 4;
        let r = rgba[off];
        let g = rgba[off + 1];
        let b = rgba[off + 2];
        // The sprite tint was white over a solid-red atlas, so the central
        // pixel should be dominantly red.
        assert!(
            r > 200 && g < 60 && b < 60,
            "expected red, got ({r},{g},{b})"
        );
    }

    #[test]
    fn sdf_glyph_wgsl_parses_with_naga() {
        let m = naga::front::wgsl::parse_str(sdf_glyph_wgsl()).expect("parse");
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&m)
        .expect("validate");
    }

    #[cfg(feature = "gpu")]
    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn glyph_render_inside_is_tinted_outside_transparent() {
        // 8×8 SDF where the inside half (top rows) is filled (255) and the
        // outside half (bottom rows) is empty (0). After rendering, the
        // central pixel should be the tint colour with full alpha; a
        // pixel near the bottom edge should be the clear-colour black.
        let mut sdf = Vec::with_capacity(8 * 8);
        for y in 0..8 {
            for _x in 0..8 {
                sdf.push(if y < 4 { 255 } else { 0 });
            }
        }
        let tint = Color::new(1.0, 0.5, 0.2, 1.0);
        let rgba = render_glyph_to_rgba8(&sdf, 8, 8, tint, 64, 64).expect("render");
        // Sample 18,32 — somewhere clearly inside the top half.
        let off = (18 * 64 + 32) * 4;
        let r = rgba[off];
        let g = rgba[off + 1];
        let b = rgba[off + 2];
        assert!(
            r > 200 && g > 80 && g < 180 && b < 80,
            "expected tinted inside pixel, got ({r},{g},{b})"
        );
        // Sample near the bottom — should be near-zero (cleared).
        let off2 = (50 * 64 + 32) * 4;
        let rb = rgba[off2];
        let gb = rgba[off2 + 1];
        let bb = rgba[off2 + 2];
        assert!(
            rb < 30 && gb < 30 && bb < 30,
            "expected cleared outside pixel, got ({rb},{gb},{bb})"
        );
    }

    #[cfg(feature = "gpu")]
    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn sprite_render_respects_tint() {
        let (atlas, aw, ah) = red_atlas();
        let mut sprite = Sprite3D::new(Vec3::ZERO, 1.5, 0);
        sprite.tint = Color::new(0.0, 0.0, 1.0, 1.0); // multiply red by blue → black
        let rgba = render_sprite_to_rgba8(&sprite, &atlas, aw, ah, 64, 64).expect("render");
        let off = (32 * 64 + 32) * 4;
        let r = rgba[off];
        let g = rgba[off + 1];
        let b = rgba[off + 2];
        // tint blue × atlas red → black (0,0,0).
        assert!(
            r < 30 && g < 30 && b < 30,
            "expected near-black, got ({r},{g},{b})"
        );
    }
}
