//! A window that shows a finished RGBA picture and hands over the mouse
//!
//! A program that answers [`AppCallbacks::picture_size`](crate::app::AppCallbacks::picture_size)
//! draws its own picture (on the CPU, or read back from another device) and
//! [`run_windowed`](crate::app::run_windowed) shows it: every byte of the picture is a byte of the
//! window's image, at the largest whole multiple that fits, centred, the rest black. A window
//! smaller than the picture shows it shrunk, with its proportions kept, and only then are
//! neighbouring pixels mixed.
//!
//! The parts that decide are here without a window: [`Placement`] (where the picture lies and
//! which picture point is under the mouse), [`start_size`], [`InputQueue`] (which input a frame
//! gets), `choose_formats` and `PictureCopy` (feature `gpu`).

use std::collections::VecDeque;

use crate::input::{InputState, Key, MouseButton};
use crate::input_script::InputEvent;

/// What a program shows this frame
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picture<'a> {
    /// Another picture: RGBA rows from the top, 4 bytes a pixel, colours as sRGB values. Alpha is
    /// not used, the window is opaque
    New(&'a [u8]),
    /// The picture of the last [`Picture::New`]; nothing is sent to the GPU
    Same,
    /// The program cannot go on; `run_windowed` returns this text as its error
    Failed(String),
}

impl Picture<'_> {
    /// Why the picture cannot be shown in a window opened for `size`; `held` tells whether there
    /// was a picture before
    ///
    /// # Errors
    ///
    /// The program's own failure, another number of bytes, or `Same` before the first picture
    pub fn check(&self, size: (u32, u32), held: bool) -> Result<(), String> {
        match self {
            Self::New(rgba) => {
                let wanted = u64::from(size.0) * u64::from(size.1) * 4;
                if rgba.len() as u64 == wanted {
                    Ok(())
                } else {
                    Err(format!(
                        "picture: {} bytes, {}x{} needs {wanted}",
                        rgba.len(),
                        size.0,
                        size.1
                    ))
                }
            }
            Self::Same if held => Ok(()),
            Self::Same => Err("picture: the same as before, but there was none".into()),
            Self::Failed(why) => Err(format!("picture: {why}")),
        }
    }
}

// ---------------------------------------------------------------------------
// Placement
// ---------------------------------------------------------------------------

/// Where a picture lies in a window, in the window's physical pixels
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    /// Left edge
    pub x: u32,
    /// Top edge
    pub y: u32,
    /// Width in the window
    pub width: u32,
    /// Height in the window
    pub height: u32,
    /// Size of the picture itself
    pub picture: (u32, u32),
}

impl Placement {
    /// The largest whole multiple of `picture` that fits `window`, centred (an odd rest leaves the
    /// extra pixel right and below). A window smaller than the picture gets the largest size with
    /// the picture's proportions, rounded down. Sizes of 0 count as 1
    #[must_use]
    pub fn new(picture: (u32, u32), window: (u32, u32)) -> Self {
        let picture = (picture.0.max(1), picture.1.max(1));
        let window = (window.0.max(1), window.1.max(1));
        let times = (window.0 / picture.0).min(window.1 / picture.1);
        let (width, height) = if times >= 1 {
            (picture.0 * times, picture.1 * times)
        } else {
            let (pw, ph) = (u64::from(picture.0), u64::from(picture.1));
            let (ww, wh) = (u64::from(window.0), u64::from(window.1));
            if ww * ph <= wh * pw {
                (window.0, ((ph * ww / pw) as u32).max(1))
            } else {
                (((pw * wh / ph) as u32).max(1), window.1)
            }
        };
        Self {
            x: (window.0 - width) / 2,
            y: (window.1 - height) / 2,
            width,
            height,
            picture,
        }
    }

    /// The point of the picture under the window's point (`x`, `y`). Points beside the picture stay
    /// outside `0..width` or `0..height`
    #[must_use]
    pub fn to_picture(&self, x: f64, y: f64) -> (f32, f32) {
        let along = |at: f64, from: u32, long: u32, picture: u32| {
            ((at - f64::from(from)) * f64::from(picture) / f64::from(long)) as f32
        };
        (
            along(x, self.x, self.width, self.picture.0),
            along(y, self.y, self.height, self.picture.1),
        )
    }

    /// A vertical distance of the window, in pixels of the picture
    #[must_use]
    pub fn to_picture_distance(&self, y: f64) -> f64 {
        y * f64::from(self.picture.1) / f64::from(self.height)
    }
}

/// The inner size a window for `picture` starts with, in physical pixels: the largest whole
/// multiple that fits `screen` together with the window's `border` (title bar and edges, both
/// sides summed). One times the picture when the screen is unknown or too small
#[must_use]
pub fn start_size(
    picture: (u32, u32),
    screen: Option<(u32, u32)>,
    border: (u32, u32),
) -> (u32, u32) {
    let times = screen.map_or(1, |s| {
        let room = (s.0.saturating_sub(border.0), s.1.saturating_sub(border.1));
        (room.0 / picture.0.max(1))
            .min(room.1 / picture.1.max(1))
            .max(1)
    });
    (picture.0 * times, picture.1 * times)
}

// ---------------------------------------------------------------------------
// InputQueue
// ---------------------------------------------------------------------------

/// Wheel movement, in pixels of the picture, that makes one step
pub const WHEEL_STEP: f64 = 60.0;

/// Input in the order it came, handed out so that a frame gets one act: one key or button press, or
/// one wheel step. What came after the act waits for the next frame, so the pointer is where it was
/// when the button went down, and two presses are never one
#[derive(Debug, Clone, Default)]
pub struct InputQueue {
    waiting: VecDeque<InputEvent>,
    keys: Vec<Key>,
    buttons: Vec<MouseButton>,
    wheel: f64,
}

impl InputQueue {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A key went down or up. `repeat`: the system sends this press because the key is held (or was
    /// already down when the window got the focus); it is dropped
    pub fn key(&mut self, key: Key, down: bool, repeat: bool) {
        if !down {
            self.keys.retain(|k| *k != key);
            self.waiting.push_back(InputEvent::KeyUp(key));
        } else if !repeat {
            if !self.keys.contains(&key) {
                self.keys.push(key);
            }
            self.waiting.push_back(InputEvent::KeyDown(key));
        }
    }

    /// A mouse button went down or up
    pub fn button(&mut self, button: MouseButton, down: bool) {
        if down {
            if !self.buttons.contains(&button) {
                self.buttons.push(button);
            }
            self.waiting.push_back(InputEvent::ButtonDown(button));
        } else {
            self.buttons.retain(|b| *b != button);
            self.waiting.push_back(InputEvent::ButtonUp(button));
        }
    }

    /// The pointer is at (`x`, `y`) of the picture
    pub fn pointer(&mut self, x: f32, y: f32) {
        let to = InputEvent::Move { x, y };
        if let Some(last @ InputEvent::Move { .. }) = self.waiting.back_mut() {
            *last = to;
        } else {
            self.waiting.push_back(to);
        }
    }

    /// A wheel that counts lines moved: one step, whatever the number of lines. A movement that is
    /// only sideways (`lines` = 0) is no step
    pub fn wheel_lines(&mut self, lines: f64) {
        if lines.is_finite() && lines != 0.0 {
            self.wheel = 0.0;
            self.waiting
                .push_back(InputEvent::Scroll(lines.signum() as f32));
        }
    }

    /// A wheel or touch pad that counts pixels moved by `pixels` of the picture: one step for every
    /// [`WHEEL_STEP`] summed. A change of direction drops the rest of the sum
    pub fn wheel_pixels(&mut self, pixels: f64) {
        if !pixels.is_finite() || pixels == 0.0 {
            return;
        }
        if self.wheel * pixels < 0.0 {
            self.wheel = 0.0;
        }
        self.wheel += pixels;
        let steps = (self.wheel / WHEEL_STEP).trunc();
        self.wheel -= steps * WHEEL_STEP;
        for _ in 0..steps.abs() as u32 {
            self.waiting
                .push_back(InputEvent::Scroll(steps.signum() as f32));
        }
    }

    /// The window lost the focus: everything still held is let go, after what already waits
    pub fn release_all(&mut self) {
        for key in std::mem::take(&mut self.keys) {
            self.waiting.push_back(InputEvent::KeyUp(key));
        }
        for button in std::mem::take(&mut self.buttons) {
            self.waiting.push_back(InputEvent::ButtonUp(button));
        }
        self.wheel = 0.0;
    }

    /// Hands the next frame its input: events up to and including the first act
    pub fn feed(&mut self, input: &mut InputState) {
        let from = input.mouse_position();
        while let Some(event) = self.waiting.pop_front() {
            event.apply(input);
            if matches!(
                event,
                InputEvent::KeyDown(_) | InputEvent::ButtonDown(_) | InputEvent::Scroll(_)
            ) {
                break;
            }
        }
        // the movement of the whole frame, not of its last event
        let to = input.mouse_position();
        input.mouse_move(to, to - from);
    }

    /// Whether no event waits
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }
}

// ---------------------------------------------------------------------------
// Formats
// ---------------------------------------------------------------------------

/// The format of a window's surface and the format it is written through, out of the `formats` the
/// surface offers.
///
/// The surface gets its first sRGB format, or its first format when it has none, and is written
/// through that same format. With `picture`, bytes are to arrive unchanged, so an sRGB surface is
/// written through its twin without the sRGB encoding (`can_view`: the device can do that);
/// otherwise the surface itself gets an 8-bit format without it
///
/// # Errors
///
/// No format at all, or with `picture` none that keeps the bytes
#[cfg(feature = "gpu")]
pub fn choose_formats(
    formats: &[wgpu::TextureFormat],
    can_view: bool,
    picture: bool,
) -> Result<(wgpu::TextureFormat, wgpu::TextureFormat), String> {
    use wgpu::TextureFormat::{Bgra8Unorm, Rgba8Unorm};
    let first = *formats.first().ok_or("surface: it offers no format")?;
    let format = formats
        .iter()
        .find(|f| f.has_srgb_suffix())
        .copied()
        .unwrap_or(first);
    if !picture {
        return Ok((format, format));
    }
    let plain = |f: wgpu::TextureFormat| matches!(f, Rgba8Unorm | Bgra8Unorm);
    let twin = format.remove_srgb_suffix();
    if plain(twin) && (twin == format || can_view) {
        return Ok((format, twin));
    }
    formats
        .iter()
        .copied()
        .find(|f| plain(*f))
        .map(|f| (f, f))
        .ok_or_else(|| format!("surface: no format keeps the picture's bytes, only {formats:?}"))
}

// ---------------------------------------------------------------------------
// PictureCopy
// ---------------------------------------------------------------------------

#[cfg(feature = "gpu")]
const COPY_WGSL: &str = r"
struct Place {
    at: vec2<u32>,
    size: vec2<u32>,
    picture: vec2<u32>,
    unused: vec2<u32>,
}
@group(0) @binding(0) var<uniform> place: Place;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(0) @binding(2) var smooth_sampler: sampler;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<u32>(position.xy);
    if (any(p < place.at) || any(p >= place.at + place.size)) {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let q = p - place.at;
    var colour: vec3<f32>;
    if (all(place.size >= place.picture)) {
        colour = textureLoad(picture, q / (place.size / place.picture), 0).rgb;
    } else {
        let uv = (vec2<f32>(q) + 0.5) / vec2<f32>(place.size);
        colour = textureSampleLevel(picture, smooth_sampler, uv, 0.0).rgb;
    }
    return vec4<f32>(colour, 1.0);
}
";

/// The picture a window shows, kept on the GPU, and the pass that writes it to an image
#[cfg(feature = "gpu")]
pub struct PictureCopy {
    size: (u32, u32),
    texture: wgpu::Texture,
    place: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    pipeline: wgpu::RenderPipeline,
}

#[cfg(feature = "gpu")]
impl PictureCopy {
    /// For pictures of `size`, written to views of `target` (a format without sRGB encoding, see
    /// [`choose_formats`])
    ///
    /// # Errors
    ///
    /// A size of 0 or beyond the device's largest texture, or a target with sRGB encoding
    #[allow(clippy::too_many_lines)] // one list of descriptors
    pub fn new(
        device: &wgpu::Device,
        target: wgpu::TextureFormat,
        size: (u32, u32),
    ) -> Result<Self, String> {
        let most = device.limits().max_texture_dimension_2d;
        if size.0 == 0 || size.1 == 0 || size.0 > most || size.1 > most {
            return Err(format!(
                "picture: {}x{} is not within 1..={most}",
                size.0, size.1
            ));
        }
        if target.has_srgb_suffix() {
            return Err(format!("picture: {target:?} would change its bytes"));
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("picture"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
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
        let place = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("picture_place"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("picture_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..wgpu::SamplerDescriptor::default()
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("picture_copy"),
            source: wgpu::ShaderSource::Wgsl(COPY_WGSL.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("picture_copy"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                targets: &[Some(target.into())],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("picture_copy"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: place.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        &texture.create_view(&wgpu::TextureViewDescriptor::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        Ok(Self {
            size,
            texture,
            place,
            bind_group,
            pipeline,
        })
    }

    /// Keeps `rgba` as the picture, whether or not the window has an image this frame
    ///
    /// # Errors
    ///
    /// Another number of bytes than the size needs
    pub fn upload(&self, queue: &wgpu::Queue, rgba: &[u8]) -> Result<(), String> {
        Picture::New(rgba).check(self.size, true)?;
        queue.write_texture(
            self.texture.as_image_copy(),
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(self.size.0 * 4),
                rows_per_image: None,
            },
            self.texture.size(),
        );
        // hands the bytes over now: writes would pile up while a hidden window submits nothing
        queue.submit(std::iter::empty());
        Ok(())
    }

    /// Writes the picture, and black beside it, to all of `view`, an image of `window` pixels
    pub fn draw(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        window: (u32, u32),
    ) {
        let p = Placement::new(self.size, window);
        let words = [
            p.x,
            p.y,
            p.width,
            p.height,
            self.size.0,
            self.size.1,
            0,
            0_u32,
        ];
        queue.write_buffer(&self.place, 0, bytemuck::cast_slice(&words));
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("picture_copy"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}
