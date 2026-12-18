//! An image of a 3D scene with standing sprites, drawn off screen by one call
//!
//! [`SceneImageRenderer`] owns the device. [`SceneImageRenderer::draw`] takes the opaque parts
//! ([`crate::vrm_render::ToonPart`]), the sprites ([`crate::hd2d_postfx::Sprite3D`], whose
//! `texture_id` is an id [`SceneImageRenderer::add_image`] returned) and a camera, and returns
//! the image as RGBA8 rows, top row first. 4 samples per pixel, colours written as given (no sRGB
//! conversion), the sprites depth-tested against the parts and each other. The caller needs no
//! wgpu type.
//!
//! # Device errors
//!
//! A validation or out-of-memory error comes back as [`SceneImageError::Device`], not as a panic
//! of the uncaptured-error handler. After the device has reported its loss, every later call
//! returns that loss without touching the device. The call during which the driver reports the
//! loss, or runs out of memory in the wait, is not covered: wgpu 25 handles both inside its own
//! submit and wait, where it can panic or, for a loss, block.

use crate::gpu_wait::{before_host_read, poll_due, read_buffer, wait_for_gpu};
use crate::hd2d_postfx::Sprite3D;
use crate::math::{Mat4, Vec3};
use crate::sprite_render::{DepthSpriteError, DepthSpriteRenderer, SpriteAtlas};
use crate::vrm_render::{RenderError, ToonPart, ToonRenderer};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const SAMPLES: u32 = 4;

/// Where the scene is seen from: a right-handed perspective view with +Y up
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneCamera {
    /// The camera's position
    pub eye: Vec3,
    /// The point in the middle of the image
    pub target: Vec3,
    /// The vertical field of view in radians, between 0 and pi
    pub fov_y: f32,
    /// The distance of the near plane, above 0
    pub near: f32,
    /// The distance of the far plane, above `near`
    pub far: f32,
}

impl SceneCamera {
    /// The column-major view-projection matrix for an image `aspect` times as wide as high
    fn view_proj(&self, aspect: f32) -> Result<[f32; 16], SceneImageError> {
        let bad = |what: &str| Err(SceneImageError::BadCamera(format!("{what}: {self:?}")));
        let (forward, up) = (self.target.0 - self.eye.0, glam::Vec3::Y);
        if !(self.eye.0.is_finite() && self.target.0.is_finite()) {
            return bad("a non-finite position");
        }
        // the sine of the angle to the up direction; 0 for a target at the eye
        let side = forward.normalize_or_zero().cross(up).length();
        if side < 1e-4 {
            return bad("no direction, or one along the up axis");
        }
        if !(self.fov_y > 0.0 && self.fov_y < std::f32::consts::PI) {
            return bad("a field of view outside 0..pi");
        }
        if !(self.near > 0.0 && self.far > self.near && self.far.is_finite()) {
            return bad("near and far planes out of order");
        }
        let m = Mat4::perspective(self.fov_y, aspect, self.near, self.far)
            * Mat4::look_at(self.eye, self.target, Vec3(up));
        Ok(m.0.to_cols_array())
    }
}

/// An image and how long it took
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneImage {
    /// Pixels per row
    pub width: u32,
    /// Rows
    pub height: u32,
    /// `width * height * 4` bytes, top row first
    pub rgba: Vec<u8>,
    /// From the call to the end of the GPU's drawing
    pub draw_time: Duration,
    /// Copying the image back to memory, after the drawing
    pub read_time: Duration,
}

/// Why a scene image was not drawn
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum SceneImageError {
    /// A camera that gives no view (the reason and the camera)
    BadCamera(String),
    /// No device, a part or a size the 3D pass refuses, or a failed readback
    Render(RenderError),
    /// An image or a sprite the sprite pass refuses
    Sprite(DepthSpriteError),
    /// A validation or out-of-memory error, or a loss the device reported (see the module's
    /// section on device errors for the loss that is not returned)
    Device(String),
}

impl std::fmt::Display for SceneImageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadCamera(e) => write!(f, "bad camera: {e}"),
            Self::Render(e) => write!(f, "{e}"),
            Self::Sprite(e) => write!(f, "{e}"),
            Self::Device(e) => write!(f, "device error: {e}"),
        }
    }
}

impl std::error::Error for SceneImageError {}

impl From<RenderError> for SceneImageError {
    fn from(e: RenderError) -> Self {
        Self::Render(e)
    }
}

impl From<DepthSpriteError> for SceneImageError {
    fn from(e: DepthSpriteError) -> Self {
        Self::Sprite(e)
    }
}

/// What does the drawing, as far as the driver says
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SceneAdapterKind {
    /// Graphics hardware
    Hardware,
    /// The processor alone
    Software,
    /// The driver does not say, or the hardware is another machine's, seen through a virtual one
    Unknown,
}

/// The adapter a renderer draws on
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SceneAdapter {
    /// The name the driver gives
    pub name: String,
    /// What does the drawing
    pub kind: SceneAdapterKind,
}

/// Draws scene images of one size on its own device
pub struct SceneImageRenderer {
    adapter: SceneAdapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    lost: Arc<Mutex<Option<String>>>,
    toon: ToonRenderer,
    sprites: DepthSpriteRenderer,
    images: Vec<SpriteAtlas>,
    target: wgpu::Texture,
    view: wgpu::TextureView,
    readback: wgpu::Buffer,
    /// Bytes between the starts of two rows in `readback`
    stride: u32,
    width: u32,
    height: u32,
}

const fn adapter_kind(device: wgpu::DeviceType) -> SceneAdapterKind {
    match device {
        wgpu::DeviceType::DiscreteGpu | wgpu::DeviceType::IntegratedGpu => {
            SceneAdapterKind::Hardware
        }
        wgpu::DeviceType::Cpu => SceneAdapterKind::Software,
        wgpu::DeviceType::VirtualGpu | wgpu::DeviceType::Other => SceneAdapterKind::Unknown,
    }
}

/// The loss the device has reported
fn loss(lost: &Mutex<Option<String>>) -> Option<String> {
    lost.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Runs `f` and returns its result, or the error the device reported meanwhile. The callbacks
/// that are due run first and last, so a device that was destroyed reports its loss; `f` does not
/// run on a device already lost
fn checked<T>(
    device: &wgpu::Device,
    lost: &Mutex<Option<String>>,
    f: impl FnOnce() -> Result<T, SceneImageError>,
) -> Result<T, SceneImageError> {
    // a destroyed device says so only through the lost callback, which runs at a poll
    if let Err(e) = poll_due(device) {
        return Err(SceneImageError::Device(e));
    }
    if let Some(e) = loss(lost) {
        return Err(SceneImageError::Device(e));
    }
    let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let out = f();
    let validation = pollster::block_on(validation.pop());
    let memory = pollster::block_on(memory.pop());
    let reported = validation.or(memory).map(|e| e.to_string());
    if let Err(e) = poll_due(device) {
        return Err(SceneImageError::Device(e));
    }
    match loss(lost).or(reported) {
        Some(e) => Err(SceneImageError::Device(e)),
        None => out,
    }
}

impl SceneImageRenderer {
    /// A renderer on the default adapter, drawing `width` x `height` images
    ///
    /// # Errors
    ///
    /// [`SceneImageError::Render`] for a size outside 1..=8192 or no device,
    /// [`SceneImageError::Device`] when the device cannot make an image of this size
    pub fn new(width: u32, height: u32) -> Result<Self, SceneImageError> {
        Self::with_limits(width, height, wgpu::Limits::default())
    }

    fn with_limits(
        width: u32,
        height: u32,
        required_limits: wgpu::Limits,
    ) -> Result<Self, SceneImageError> {
        if !(1..=8192).contains(&width) || !(1..=8192).contains(&height) {
            return Err(RenderError::BadMesh(format!("image size {width} x {height}")).into());
        }
        let none = |e: String| SceneImageError::Render(RenderError::NoDevice(e));
        let instance = wgpu::Instance::default();
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .map_err(|e| none(e.to_string()))?;
        let info = adapter.get_info();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("scene image"),
            required_limits,
            ..wgpu::DeviceDescriptor::default()
        }))
        .map_err(|e| none(e.to_string()))?;
        let lost = Arc::new(Mutex::new(None));
        let report = Arc::clone(&lost);
        device.set_device_lost_callback(move |reason, message| {
            *report.lock().unwrap_or_else(PoisonError::into_inner) =
                Some(format!("lost ({reason:?}): {message}"));
        });
        let stride = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let (toon, sprites, target, readback) = checked(&device, &lost, || {
            let mut toon =
                ToonRenderer::with_device(device.clone(), queue.clone(), FORMAT, width, height)?;
            toon.set_samples(SAMPLES)?;
            let sprites = DepthSpriteRenderer::new(device.clone(), queue.clone(), FORMAT, SAMPLES)?;
            let target = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("scene image"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            let readback = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("scene image readback"),
                size: u64::from(stride) * u64::from(height),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            Ok((toon, sprites, target, readback))
        })?;
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        Ok(Self {
            adapter: SceneAdapter {
                name: info.name,
                kind: adapter_kind(info.device_type),
            },
            device,
            queue,
            lost,
            toon,
            sprites,
            images: Vec::new(),
            target,
            view,
            readback,
            stride,
            width,
            height,
        })
    }

    /// What this renderer draws on
    #[must_use]
    pub const fn adapter(&self) -> &SceneAdapter {
        &self.adapter
    }

    /// Uploads a `width` x `height` RGBA8 image (rows top first) and returns its id, the
    /// `texture_id` of the sprites that show it. It is kept as long as the renderer
    ///
    /// # Errors
    ///
    /// [`SceneImageError::Sprite`] for a size of 0 or past the device's limit, or a byte count
    /// other than `width * height * 4`; [`SceneImageError::Device`]
    pub fn add_image(
        &mut self,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<u32, SceneImageError> {
        let id = u32::try_from(self.images.len()).map_err(|_| {
            SceneImageError::Sprite(DepthSpriteError::BadAtlas("too many images".into()))
        })?;
        let image = checked(&self.device, &self.lost, || {
            Ok(self.sprites.atlas(width, height, rgba)?)
        })?;
        self.images.push(image);
        Ok(id)
    }

    /// Draws the parts and the sprites as `camera` sees them, over the colour `clear`. The
    /// `view_proj` and `clear` of a part's parameters are not used
    ///
    /// # Errors
    ///
    /// [`SceneImageError::BadCamera`]; [`SceneImageError::Render`] as
    /// [`ToonRenderer::draw_parts`] (no part among them); [`SceneImageError::Sprite`] as
    /// [`DepthSpriteRenderer::draw`] (an id that was not added among them);
    /// [`SceneImageError::Device`]
    pub fn draw(
        &mut self,
        camera: &SceneCamera,
        clear: [f32; 4],
        parts: &[ToonPart<'_>],
        sprites: &[Sprite3D],
    ) -> Result<SceneImage, SceneImageError> {
        let start = Instant::now();
        #[allow(clippy::cast_precision_loss)] // both are at most 8192
        let view_proj = camera.view_proj(self.width as f32 / self.height as f32)?;
        let seen: Vec<ToonPart<'_>> = parts
            .iter()
            .map(|p| {
                let mut p = *p;
                p.params.view_proj = view_proj;
                p
            })
            .collect();
        let images: Vec<&SpriteAtlas> = self.images.iter().collect();
        let pass = checked(&self.device, &self.lost, || {
            let scene =
                self.toon
                    .draw_parts_terms_keep_depth_into(&seen, &[], clear, &self.view)?;
            self.sprites.draw(
                &scene,
                view_proj,
                camera.eye.0.to_array(),
                sprites,
                &images,
                &self.view,
            )?;
            wait_for_gpu(&self.device).map_err(SceneImageError::Device)
        });
        if matches!(pass, Err(SceneImageError::Device(_))) && loss(&self.lost).is_none() {
            self.toon.forget_kept();
        }
        pass?;
        let drawn = Instant::now();
        let rgba = checked(&self.device, &self.lost, || self.read_back())?;
        Ok(SceneImage {
            width: self.width,
            height: self.height,
            rgba,
            draw_time: drawn - start,
            read_time: drawn.elapsed(),
        })
    }

    fn read_back(&self) -> Result<Vec<u8>, SceneImageError> {
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("scene image readback"),
            });
        encoder.copy_texture_to_buffer(
            self.target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.stride),
                    rows_per_image: Some(self.height),
                },
            },
            self.target.size(),
        );
        before_host_read(&mut encoder, &self.readback);
        self.queue.submit(Some(encoder.finish()));
        let row = self.width as usize * 4;
        read_buffer(&self.device, &self.readback, |bytes| {
            bytes
                .chunks_exact(self.stride as usize)
                .flat_map(|r| &r[..row])
                .copied()
                .collect()
        })
        .map_err(SceneImageError::Device)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vrm_render::ToonParams;

    #[test]
    fn scene_image_names_every_device_type() {
        use wgpu::DeviceType::{Cpu, DiscreteGpu, IntegratedGpu, Other, VirtualGpu};
        let kinds = [DiscreteGpu, IntegratedGpu, VirtualGpu, Cpu, Other].map(adapter_kind);
        assert_eq!(
            kinds,
            [
                SceneAdapterKind::Hardware,
                SceneAdapterKind::Hardware,
                SceneAdapterKind::Unknown,
                SceneAdapterKind::Software,
                SceneAdapterKind::Unknown,
            ]
        );
    }

    /// A device that takes images up to 256 wide reports a validation error for 300: it is
    /// returned (the uncaptured-error handler would panic), and 200 works
    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn scene_image_returns_the_device_error() {
        let small = wgpu::Limits {
            max_texture_dimension_2d: 256,
            ..wgpu::Limits::default()
        };
        let got = SceneImageRenderer::with_limits(300, 70, small.clone()).err();
        assert!(matches!(got, Some(SceneImageError::Device(_))), "{got:?}");
        let ok = SceneImageRenderer::with_limits(200, 70, small).err();
        assert!(ok.is_none(), "{ok:?}");
    }

    /// A device destroyed between two calls reports its loss at the next call, before that call's
    /// work runs. The work here makes no wgpu call, so only the poll at the start of `checked` can
    /// run the lost callback
    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn a_device_destroyed_before_a_call_stops_the_call() {
        let r = SceneImageRenderer::new(8, 8).expect("renderer");
        r.device.destroy();
        let mut runs = 0;
        let got = checked(&r.device, &r.lost, || {
            runs += 1;
            Ok(())
        });
        assert!(
            matches!(&got, Err(SceneImageError::Device(e)) if e.contains("Destroyed")),
            "{got:?}"
        );
        assert_eq!(runs, 0);
    }

    /// A device destroyed during a call's work makes that call return the loss. The work makes no
    /// wgpu call after `destroy`, so only the poll at the end of `checked` can run the lost callback
    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn a_device_destroyed_during_a_call_fails_the_call() {
        let r = SceneImageRenderer::new(8, 8).expect("renderer");
        let mut runs = 0;
        let got = checked(&r.device, &r.lost, || {
            runs += 1;
            r.device.destroy();
            Ok(())
        });
        assert!(
            matches!(&got, Err(SceneImageError::Device(e)) if e.contains("Destroyed")),
            "{got:?}"
        );
        assert_eq!(runs, 1);
    }

    /// Once the loss is reported, the work of a call does not run and the call returns the loss
    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn scene_image_runs_nothing_on_a_lost_device() {
        let r = SceneImageRenderer::new(8, 8).expect("renderer");
        let mut runs = 0;
        let mut call = || {
            checked(&r.device, &r.lost, || {
                runs += 1;
                Ok(())
            })
        };
        assert_eq!(call(), Ok(()));
        *r.lost.lock().expect("lost") = Some("gone".into());
        assert_eq!(call(), Err(SceneImageError::Device("gone".into())));
        assert_eq!(runs, 1);
    }

    const CAMERA: SceneCamera = SceneCamera {
        eye: Vec3::new(0.0, 1.0, 5.0),
        target: Vec3::ZERO,
        fov_y: 1.0,
        near: 0.1,
        far: 50.0,
    };
    const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
    /// A triangle facing the camera, larger than the view
    const TRIANGLE: [[f32; 3]; 3] = [[-50.0, -50.0, 0.0], [50.0, -50.0, 0.0], [0.0, 50.0, 0.0]];

    /// A part with `n` copies of the white triangle
    fn draw_white(
        r: &mut SceneImageRenderer,
        n: usize,
        sprites: &[Sprite3D],
    ) -> Result<SceneImage, SceneImageError> {
        let white = [1.0; 4];
        let part = ToonPart {
            positions: &TRIANGLE.repeat(n),
            normals: &vec![[0.0, 0.0, 1.0]; 3 * n],
            indices: &(0..).take(3 * n).collect::<Vec<u32>>(),
            params: ToonParams {
                view_proj: [0.0; 16],
                base_color: white,
                shade_color: white,
                light_dir: [0.0, 0.0, 1.0],
                shading_shift: 0.0,
                shading_toony: 1.0,
                clear: [0.0; 4],
            },
            paint: None,
            outline: None,
            surface: None,
        };
        r.draw(&CAMERA, BLACK, &[part], sprites)
    }

    /// The calls of the API on a destroyed device return errors, the first and the later ones
    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn scene_image_on_a_destroyed_device_is_an_error() {
        let mut r = SceneImageRenderer::new(8, 8).expect("renderer");
        let before = draw_white(&mut r, 1, &[]);
        assert_eq!(before.expect("image").rgba, [255; 8 * 8 * 4]);
        r.device.destroy();
        for call in 0..2 {
            let image = r.add_image(1, 1, &[255; 4]);
            assert!(
                matches!(image, Err(SceneImageError::Device(_))),
                "{call}: {image:?}"
            );
            let drawn = draw_white(&mut r, 1, &[]);
            assert!(
                matches!(drawn, Err(SceneImageError::Device(_))),
                "{call}: {drawn:?}"
            );
        }
        assert!(loss(&r.lost).is_some());
    }

    /// A mesh or a set of sprites larger than the device's largest buffer is an error, and the
    /// renderer still draws after it
    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn scene_image_with_too_large_a_buffer_is_an_error() {
        let small = wgpu::Limits {
            max_buffer_size: 64 * 1024,
            ..wgpu::Limits::default()
        };
        let mut r = SceneImageRenderer::with_limits(8, 8, small).expect("renderer");
        let image = r.add_image(1, 1, &[255; 4]).expect("image");
        // 6 vertices of 9 floats each: 216 bytes a sprite, so 303 fit in 64 KiB
        let sprite = Sprite3D::new(Vec3::ZERO, 1.0, image);
        // 3 vertices of 9 floats each: 108 bytes a triangle, so 606 fit in 64 KiB
        for (triangles, sprites, fits) in [
            (1, 303, true),
            (1, 304, false),
            (606, 0, true),
            (607, 0, false),
            (1, 1, true),
        ] {
            let got = draw_white(&mut r, triangles, &vec![sprite.clone(); sprites]);
            match got {
                Ok(i) if fits => assert_eq!(i.rgba, [255; 8 * 8 * 4], "{triangles} {sprites}"),
                Err(SceneImageError::Device(_)) if !fits => {}
                got => panic!("{triangles} triangles, {sprites} sprites: {got:?}"),
            }
        }
    }
}
