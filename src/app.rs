//! Application runner: winit event loop integration.
//!
//! Ties together winit window, wgpu GPU context, and the engine loop
//! into a single `App::run()` entry point.

use crate::engine::{Engine, EngineConfig, EngineContext, System};
use crate::input::{Key, MouseButton as EngineMouseButton};
#[cfg(any(test, feature = "window"))]
use crate::picture_window::InputQueue;
use crate::picture_window::Picture;
use crate::window::FrameTimer;

// ---------------------------------------------------------------------------
// AppState — tracks window lifecycle
// ---------------------------------------------------------------------------

/// Application lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppState {
    WaitingForWindow,
    Running,
    Suspended,
    Exiting,
}

// ---------------------------------------------------------------------------
// AppCallbacks — user-defined game logic
// ---------------------------------------------------------------------------

/// User-defined callbacks for the application.
pub trait AppCallbacks {
    /// Called once after window + GPU are ready.
    fn init(&mut self, ctx: &mut EngineContext);

    /// Called every frame at variable rate.
    fn update(&mut self, ctx: &mut EngineContext, dt: f32);

    /// Called at fixed timestep for physics.
    fn fixed_update(&mut self, _ctx: &mut EngineContext, _fixed_dt: f32) {}

    /// The size of the picture this program draws itself, or `None` (the default) for a program
    /// that does not. Asked once, before the window opens.
    ///
    /// With a size, `run_windowed` shows [`Self::picture`] instead of the built-in mesh, starts at
    /// the largest whole multiple of the picture that fits the screen (`WindowConfig`'s size is
    /// not used), and puts the mouse into `EngineContext::input`, in the picture's pixels. See
    /// [`picture_window`](crate::picture_window).
    fn picture_size(&self) -> Option<(u32, u32)> {
        None
    }

    /// The picture to show, asked after every [`Self::update`] when [`Self::picture_size`] gave a
    /// size.
    fn picture(&mut self) -> Picture<'_> {
        Picture::Same
    }

    /// Whether the Escape key closes the window. A program that uses the key itself says no.
    fn escape_closes(&self) -> bool {
        true
    }

    /// Called once when the program ends, whatever ended it: the window was closed, the system asked
    /// the program to quit, or it failed. Not called when [`Self::init`] was not. Work that has to be
    /// finished belongs here and not after `run_windowed`: on macOS a program that is told to quit
    /// ends without coming back from it.
    fn exiting(&mut self) {}
}

// ---------------------------------------------------------------------------
// BridgeSystem — adapts AppCallbacks to engine::System
// ---------------------------------------------------------------------------

struct BridgeSystem<'a> {
    callbacks: &'a mut dyn AppCallbacks,
}

impl System for BridgeSystem<'_> {
    fn init(&mut self, ctx: &mut EngineContext) {
        self.callbacks.init(ctx);
    }

    fn fixed_update(&mut self, ctx: &mut EngineContext, fixed_dt: f32) {
        self.callbacks.fixed_update(ctx, fixed_dt);
    }

    fn update(&mut self, ctx: &mut EngineContext, dt: f32) {
        self.callbacks.update(ctx, dt);
    }
}

// ---------------------------------------------------------------------------
// AppRunner — headless runner (no actual winit, for testing)
// ---------------------------------------------------------------------------

/// Headless application runner for testing or server environments.
pub struct HeadlessRunner {
    pub engine: Engine,
    pub timer: FrameTimer,
    pub state: AppState,
    pub input: crate::input::InputState,
}

impl HeadlessRunner {
    #[must_use]
    pub fn new(engine_config: EngineConfig) -> Self {
        Self {
            engine: Engine::new(engine_config),
            timer: FrameTimer::new(),
            state: AppState::WaitingForWindow,
            input: crate::input::InputState::new(),
        }
    }

    /// Initializes the engine with the given callbacks.
    pub fn init(&mut self, callbacks: &mut dyn AppCallbacks) {
        let mut bridge = BridgeSystem { callbacks };
        self.engine.init(&mut bridge);
        self.state = AppState::Running;
    }

    /// Runs a single frame. Returns false if should exit.
    pub fn frame(&mut self, dt: f32, callbacks: &mut dyn AppCallbacks) -> bool {
        if self.state != AppState::Running {
            return false;
        }
        self.input.begin_frame();
        self.timer
            .update((f64::from(self.timer.delta_seconds) + f64::from(dt)) * 1000.0);
        let mut bridge = BridgeSystem { callbacks };
        self.engine.frame(dt, &mut bridge)
    }

    /// Runs N frames at the given FPS.
    pub fn run_frames(&mut self, count: u32, fps: f32, callbacks: &mut dyn AppCallbacks) {
        let dt = 1.0 / fps;
        for _ in 0..count {
            if !self.frame(dt, callbacks) {
                break;
            }
        }
    }

    pub const fn stop(&mut self) {
        self.engine.stop();
        self.state = AppState::Exiting;
    }
}

// ---------------------------------------------------------------------------
// winit key mapping
// ---------------------------------------------------------------------------

/// Maps winit `KeyCode` string name to engine `Key`.
#[must_use]
pub fn map_winit_key(key_name: &str) -> Option<Key> {
    crate::window::map_key(key_name)
}

/// Maps winit mouse button index to engine `MouseButton`.
#[must_use]
pub const fn map_winit_mouse(index: u32) -> Option<EngineMouseButton> {
    crate::window::map_mouse_button(index)
}

// ---------------------------------------------------------------------------
// Windowed runner — real winit event loop + wgpu rendering
// ---------------------------------------------------------------------------

/// Runs the application with a real window and GPU rendering.
///
/// This creates a winit event loop, opens a window, initializes wgpu,
/// and drives the engine loop until the window is closed.
///
/// # Errors
///
/// Returns an error string if window or GPU creation fails (no `update` runs then), if the window
/// gives no more images, if the engine stops with an error ([`Engine::error`]), or if
/// [`AppCallbacks::picture`] fails. The loop ends at the first of these.
#[cfg(feature = "window")]
pub fn run_windowed(
    config: crate::window::WindowConfig,
    engine_config: EngineConfig,
    callbacks: Box<dyn AppCallbacks>,
) -> Result<(), String> {
    use winit::event_loop::EventLoop;

    let event_loop = EventLoop::new().map_err(|e| format!("Failed to create event loop: {e}"))?;
    event_loop.set_control_flow(winit::event_loop::ControlFlow::Poll);

    let mut app = WindowedApp {
        config,
        run: Run::new(engine_config, callbacks),
        window: None,
        gpu: None,
        surface: None,
        copy: None,
        timer: FrameTimer::new(),
        hidden: false,
        resting: false,
        pipeline: None,
        vertex_buffer: None,
        index_buffer: None,
        uniform_buffer: None,
        bind_group: None,
        index_count: 0,
    };

    let ended = event_loop
        .run_app(&mut app)
        .map_err(|e| format!("Event loop error: {e}"));
    app.run.result(ended)
}

/// How long a window that shows nothing waits for an event before its next frame
#[cfg(any(test, feature = "window"))]
const REST: std::time::Duration = std::time::Duration::from_millis(100);

/// What a windowed program does apart from the window: its engine, its picture, the order of its
/// input, and the first failure, which ends it
#[cfg(any(test, feature = "window"))]
struct Run {
    engine_config: EngineConfig,
    callbacks: Box<dyn AppCallbacks>,
    state: AppState,
    engine: Option<Engine>,
    failure: Option<String>,
    picture_size: Option<(u32, u32)>,
    has_picture: bool,
    queue: InputQueue,
}

#[cfg(any(test, feature = "window"))]
impl Run {
    fn new(engine_config: EngineConfig, callbacks: Box<dyn AppCallbacks>) -> Self {
        Self {
            engine_config,
            picture_size: callbacks.picture_size(),
            callbacks,
            state: AppState::WaitingForWindow,
            engine: None,
            failure: None,
            has_picture: false,
            queue: InputQueue::new(),
        }
    }

    /// Ends the program; the first reason stays
    fn fail(&mut self, reason: String) {
        log::error!("window: {reason}");
        self.state = AppState::Exiting;
        self.failure.get_or_insert(reason);
    }

    /// Starts the engine once the window is `opened`
    fn start<T>(&mut self, opened: Result<T, String>) -> Option<T> {
        match opened {
            Ok(window) => {
                let mut engine = Engine::new(self.engine_config.clone());
                engine.init(&mut BridgeSystem {
                    callbacks: &mut *self.callbacks,
                });
                self.engine = Some(engine);
                self.state = AppState::Running;
                Some(window)
            }
            Err(reason) => {
                self.fail(reason);
                None
            }
        }
    }

    /// A key event of the window. A program with a picture gets it in its turn
    fn key(&mut self, key: Key, down: bool, repeat: bool) {
        if self.picture_size.is_some() {
            self.queue.key(key, down, repeat);
        } else if let Some(engine) = &mut self.engine {
            if down {
                engine.context.input.key_press(key);
            } else {
                engine.context.input.key_release(key);
            }
        }
    }

    /// One frame of the program. A new picture goes to `keep` at once, whether or not the window
    /// has an image to show it on. `false` when there is no next frame
    fn frame(&mut self, dt: f32, keep: impl FnOnce(&[u8]) -> Result<(), String>) -> bool {
        if self.state != AppState::Running {
            return false;
        }
        let Some(engine) = &mut self.engine else {
            return false;
        };
        if self.picture_size.is_some() {
            self.queue.feed(&mut engine.context.input);
        }
        engine.frame(
            dt,
            &mut BridgeSystem {
                callbacks: &mut *self.callbacks,
            },
        );
        // begin_frame は engine.frame の**後**に呼ぶ。
        // こうすると KeyboardInput で蓄積された just_pressed を
        // callbacks.update() が正しく読める。
        engine.context.input.begin_frame();
        if let Some(error) = engine.error() {
            let reason = format!("engine: {error}");
            self.fail(reason);
            return false;
        }
        if let Some(size) = self.picture_size {
            let picture = self.callbacks.picture();
            let kept = picture
                .check(size, self.has_picture)
                .and_then(|()| match picture {
                    Picture::New(rgba) => keep(rgba),
                    _ => Ok(()),
                });
            if let Err(reason) = kept {
                self.fail(reason);
                return false;
            }
            self.has_picture = true;
        }
        true
    }

    /// The window's answer to the question for an image
    fn image<T>(&mut self, answer: Result<Option<T>, String>) -> Option<T> {
        answer.unwrap_or_else(|reason| {
            self.fail(format!("no more images: {reason}"));
            None
        })
    }

    /// How long to wait for an event after a frame that was `shown` or not. A program without a
    /// picture never waits
    const fn rest(&self, shown: bool) -> Option<std::time::Duration> {
        if self.picture_size.is_some() && !shown {
            Some(REST)
        } else {
            None
        }
    }

    /// The program ends now. There is no frame after this, and a second call does nothing
    fn exiting(&mut self) {
        self.state = AppState::Exiting;
        if self.engine.take().is_some() {
            self.callbacks.exiting();
        }
    }

    /// What `run_windowed` returns once the event loop `ended`
    fn result(self, ended: Result<(), String>) -> Result<(), String> {
        self.failure.map_or(ended, Err)
    }
}

#[cfg(feature = "window")]
struct WindowedApp {
    config: crate::window::WindowConfig,
    run: Run,
    window: Option<std::sync::Arc<winit::window::Window>>,
    gpu: Option<crate::gpu::GpuContext>,
    surface: Option<crate::window_surface::WindowSurface>,
    copy: Option<crate::picture_window::PictureCopy>,
    timer: FrameTimer,
    /// the system says that nothing of the window can be seen
    hidden: bool,
    /// the last frame was not shown and the loop waits
    resting: bool,
    pipeline: Option<wgpu::RenderPipeline>,
    vertex_buffer: Option<wgpu::Buffer>,
    index_buffer: Option<wgpu::Buffer>,
    uniform_buffer: Option<wgpu::Buffer>,
    bind_group: Option<wgpu::BindGroup>,
    index_count: u32,
}

#[cfg(feature = "window")]
impl WindowedApp {
    #[allow(clippy::too_many_lines)]
    fn init_gpu_resources(&mut self) {
        let gpu = self.gpu.as_ref().unwrap();

        // MeshAsset があればそれを使う、なければデフォルトキューブ
        let (vb_data, ib_data) = if let Some(engine) = &self.run.engine {
            if let Some(asset) = engine.context.mesh_assets.first() {
                mesh_asset_to_gpu_data(asset)
            } else {
                default_cube_data()
            }
        } else {
            default_cube_data()
        };

        self.index_count = (ib_data.len() / 2) as u32; // u16 = 2 bytes each

        let (vb, ib) = gpu.create_mesh_buffers(&vb_data, &ib_data);
        self.vertex_buffer = Some(vb);
        self.index_buffer = Some(ib);

        // MVP uniform: identity for now, updated each frame
        let mvp_data = [0.0_f32; 48]; // 3 × mat4x4
        let ub = gpu.create_uniform_buffer(bytemuck::cast_slice(&mvp_data));

        let bind_group_layout =
            gpu.device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("mvp_layout"),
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

        let bind_group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mvp_bind_group"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: ub.as_entire_binding(),
            }],
        });

        let pipeline_layout = gpu
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("pipeline_layout"),
                bind_group_layouts: &[Some(&bind_group_layout)],
                immediate_size: 0,
            });

        let shader_src = r"
struct Uniforms {
    mvp: mat4x4<f32>,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec3<f32>,
};

@vertex
fn vs_main(@location(0) position: vec3<f32>, @location(1) color: vec3<f32>) -> VsOut {
    var out: VsOut;
    out.pos = u.mvp * vec4<f32>(position, 1.0);
    out.color = color;
    return out;
}

@fragment
fn fs_main(@location(0) color: vec3<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(color, 1.0);
}
";
        let shader = gpu.create_shader("cube_shader", shader_src);

        let pipeline = gpu
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("cube_pipeline"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: 24,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &[
                            wgpu::VertexAttribute {
                                offset: 0,
                                shader_location: 0,
                                format: wgpu::VertexFormat::Float32x3,
                            },
                            wgpu::VertexAttribute {
                                offset: 12,
                                shader_location: 1,
                                format: wgpu::VertexFormat::Float32x3,
                            },
                        ],
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: gpu.surface_format(),
                        blend: Some(wgpu::BlendState::REPLACE),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: Some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            });

        self.pipeline = Some(pipeline);
        self.uniform_buffer = Some(ub);
        self.bind_group = Some(bind_group);
    }
}

/// Default cube vertex/index data (position + color, u16 indices).
#[cfg(feature = "window")]
fn default_cube_data() -> (Vec<u8>, Vec<u8>) {
    #[rustfmt::skip]
    let vertices: &[f32] = &[
        -0.5, -0.5, -0.5,  1.0, 0.0, 0.0,
         0.5, -0.5, -0.5,  0.0, 1.0, 0.0,
         0.5,  0.5, -0.5,  0.0, 0.0, 1.0,
        -0.5,  0.5, -0.5,  1.0, 1.0, 0.0,
        -0.5, -0.5,  0.5,  1.0, 0.0, 1.0,
         0.5, -0.5,  0.5,  0.0, 1.0, 1.0,
         0.5,  0.5,  0.5,  1.0, 1.0, 1.0,
        -0.5,  0.5,  0.5,  0.5, 0.5, 0.5,
    ];
    #[rustfmt::skip]
    let indices: &[u16] = &[
        0, 1, 2,  2, 3, 0,
        1, 5, 6,  6, 2, 1,
        5, 4, 7,  7, 6, 5,
        4, 0, 3,  3, 7, 4,
        3, 2, 6,  6, 7, 3,
        4, 5, 1,  1, 0, 4,
    ];
    (
        bytemuck::cast_slice(vertices).to_vec(),
        bytemuck::cast_slice(indices).to_vec(),
    )
}

/// `MeshAsset` → GPU vertex (position+color) + index (u16) data.
/// normal の絶対値を色として使う (デバッグ可視化)。
#[cfg(feature = "window")]
fn mesh_asset_to_gpu_data(asset: &crate::asset::MeshAsset) -> (Vec<u8>, Vec<u8>) {
    // position(3f) + color(3f) = 6 floats per vertex
    let mut verts: Vec<f32> = Vec::with_capacity(asset.vertices.len() * 6);
    for v in &asset.vertices {
        verts.push(v.position[0]);
        verts.push(v.position[1]);
        verts.push(v.position[2]);
        // abs(normal) as color
        verts.push(v.normal[0].abs().max(0.1));
        verts.push(v.normal[1].abs().max(0.1));
        verts.push(v.normal[2].abs().max(0.1));
    }

    // u32 → u16 indices
    let indices: Vec<u16> = asset.indices.iter().map(|&i| i as u16).collect();

    (
        bytemuck::cast_slice(&verts).to_vec(),
        bytemuck::cast_slice(&indices).to_vec(),
    )
}

/// A window that is open, and what draws on it
#[cfg(feature = "window")]
struct Opened {
    window: std::sync::Arc<winit::window::Window>,
    gpu: crate::gpu::GpuContext,
    surface: crate::window_surface::WindowSurface,
    copy: Option<crate::picture_window::PictureCopy>,
}

#[cfg(feature = "window")]
impl WindowedApp {
    fn open(&self, event_loop: &winit::event_loop::ActiveEventLoop) -> Result<Opened, String> {
        let picture = self.run.picture_size;
        let attrs = window_attributes(&self.config, picture);
        let window = std::sync::Arc::new(
            event_loop
                .create_window(attrs)
                .map_err(|e| format!("Failed to create window: {e}"))?,
        );
        if let Some(size) = picture {
            fit_to_screen(&window, size);
        }

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let surface = instance
            .create_surface(window.clone())
            .map_err(|e| format!("Failed to create surface: {e}"))?;

        let size = window.inner_size();
        let gpu = pollster::block_on(crate::gpu::GpuContext::open(
            &instance,
            &surface,
            size.width.max(1),
            size.height.max(1),
            &crate::gpu::GpuConfig::default(),
            picture.is_some(),
        ))
        .map_err(|e| format!("Failed to init GPU: {e}"))?;

        // the window is shared, so the surface owns its handle and needs no borrowed lifetime;
        // a lost surface is made anew from the same window
        let (again_instance, again_window) = (instance.clone(), window.clone());
        let remake: crate::window_surface::Remake = Box::new(move || {
            again_instance
                .create_surface(again_window.clone())
                .map_err(|e| format!("surface: cannot make it anew: {e}"))
        });
        let surface = crate::window_surface::WindowSurface::new(&gpu.device, surface, remake);
        let copy = picture
            .map(|size| {
                crate::picture_window::PictureCopy::new(&gpu.device, gpu.picture_format(), size)
            })
            .transpose()?;
        if picture.is_some() {
            window.set_visible(true);
        }
        Ok(Opened {
            window,
            gpu,
            surface,
            copy,
        })
    }

    /// Where the picture lies in the window as it is now
    fn placement(&self) -> Option<crate::picture_window::Placement> {
        let config = &self.gpu.as_ref()?.surface_config;
        Some(crate::picture_window::Placement::new(
            self.run.picture_size?,
            (config.width, config.height),
        ))
    }

    /// The events only a program with a picture gets
    fn picture_event(&mut self, event: &winit::event::WindowEvent) {
        use winit::event::{ElementState, MouseScrollDelta, WindowEvent};
        let Some(place) = self.placement() else {
            return;
        };
        let queue = &mut self.run.queue;
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                let (x, y) = place.to_picture(position.x, position.y);
                queue.pointer(x, y);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let index = match button {
                    winit::event::MouseButton::Left => 0,
                    winit::event::MouseButton::Right => 1,
                    winit::event::MouseButton::Middle => 2,
                    _ => return,
                };
                if let Some(button) = map_winit_mouse(index) {
                    queue.button(button, *state == ElementState::Pressed);
                }
            }
            WindowEvent::MouseWheel { delta, .. } => match delta {
                MouseScrollDelta::LineDelta(_, lines) => queue.wheel_lines(f64::from(*lines)),
                MouseScrollDelta::PixelDelta(by) => {
                    queue.wheel_pixels(place.to_picture_distance(by.y));
                }
            },
            WindowEvent::Focused(false) => queue.release_all(),
            WindowEvent::Occluded(hidden) => self.hidden = *hidden,
            _ => {}
        }
    }

    /// Draws the frame on the window's next image. `false` when there was none
    fn draw(&mut self) -> bool {
        if self.hidden {
            return false;
        }
        let (Some(gpu), Some(surface)) = (&self.gpu, &mut self.surface) else {
            return false;
        };
        let asked = std::time::Instant::now();
        let Some(output) = self.run.image(surface.next_frame(gpu)) else {
            return false;
        };
        let got = std::time::Instant::now();
        let view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame_encoder"),
            });

        // Pass 1: the program's picture, or the 3D scene
        if let Some(copy) = &self.copy {
            let bytes = output.texture.create_view(&wgpu::TextureViewDescriptor {
                format: Some(gpu.picture_format()),
                ..wgpu::TextureViewDescriptor::default()
            });
            let window = (output.texture.width(), output.texture.height());
            copy.draw(&gpu.queue, &mut encoder, &bytes, window);
        } else {
            self.scene_pass(&mut encoder, &view);
        }

        // Pass 2: UI overlay
        #[cfg(feature = "ui")]
        if let Some(engine) = &self.run.engine {
            crate::ui_renderer::render_ui_overlay(
                &gpu.device,
                &gpu.queue,
                &mut encoder,
                &view,
                gpu.surface_format(),
                &engine.context.ui,
            );
        }

        gpu.queue.submit(std::iter::once(encoder.finish()));
        gpu.queue.present(output);
        if self.copy.is_some() {
            log::debug!(
                target: FRAME_LOG,
                "wait_us={} copy_us={}",
                (got - asked).as_micros(),
                got.elapsed().as_micros()
            );
        }
        true
    }

    fn scene_pass(&self, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView) {
        let (Some(pipeline), Some(vb), Some(ib), Some(bg)) = (
            &self.pipeline,
            &self.vertex_buffer,
            &self.index_buffer,
            &self.bind_group,
        ) else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scene_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.05,
                        g: 0.05,
                        b: 0.08,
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
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bg, &[]);
        pass.set_vertex_buffer(0, vb.slice(..));
        pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint16);
        pass.draw_indexed(0..self.index_count, 0, 0..1);
    }

    fn update_mvp(&self) {
        // Update MVP uniform: compute rotation from engine time
        if let (Some(gpu), Some(ub), Some(engine)) =
            (&self.gpu, &self.uniform_buffer, &self.run.engine)
        {
            let t = engine.context.time.total_seconds as f32;
            let aspect = gpu.surface_config.width as f32 / gpu.surface_config.height.max(1) as f32;
            let proj = glam::Mat4::perspective_rh(std::f32::consts::FRAC_PI_4, aspect, 0.1, 100.0);
            let view = glam::Mat4::look_at_rh(
                glam::Vec3::new(0.0, 1.5, 3.0),
                glam::Vec3::ZERO,
                glam::Vec3::Y,
            );
            let model = glam::Mat4::from_rotation_y(t);
            let mvp = proj * view * model;
            let mvp_array = mvp.to_cols_array();
            let mvp_bytes: &[u8] = bytemuck::cast_slice(&mvp_array);
            gpu.write_buffer(ub, mvp_bytes);
        }
    }

    /// Asks for the next frame, now or after a rest
    fn go_on(&mut self, event_loop: &winit::event_loop::ActiveEventLoop, shown: bool) {
        use winit::event_loop::ControlFlow;
        if let Some(rest) = self.run.rest(shown) {
            self.resting = true;
            event_loop.set_control_flow(ControlFlow::WaitUntil(std::time::Instant::now() + rest));
            return;
        }
        self.resting = false;
        event_loop.set_control_flow(ControlFlow::Poll);
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }
}

/// The log target of the frame times of a program with a picture (level debug, one line a frame
/// shown): `wait_us` until the window gave an image, `copy_us` from there until the commands were
/// handed to the GPU
#[cfg(feature = "window")]
const FRAME_LOG: &str = "alice_game_engine::frame";

/// How the window is made, before its screen is known
#[cfg(feature = "window")]
fn window_attributes(
    config: &crate::window::WindowConfig,
    picture: Option<(u32, u32)>,
) -> winit::window::WindowAttributes {
    let attrs = winit::window::WindowAttributes::default()
        .with_title(&config.title)
        .with_resizable(config.resizable);
    match picture {
        // shown once it has its size
        Some((w, h)) => attrs
            .with_inner_size(winit::dpi::PhysicalSize::new(w, h))
            .with_visible(false),
        None => attrs.with_inner_size(winit::dpi::LogicalSize::new(config.width, config.height)),
    }
}

/// Gives `window` the largest whole multiple of `picture` its screen has room for, in the middle
#[cfg(feature = "window")]
fn fit_to_screen(window: &winit::window::Window, picture: (u32, u32)) {
    let monitor = window
        .current_monitor()
        .or_else(|| window.primary_monitor())
        .filter(|m| m.size().width > 0 && m.size().height > 0);
    let (outer, inner) = (window.outer_size(), window.inner_size());
    let border = (
        outer.width.saturating_sub(inner.width),
        outer.height.saturating_sub(inner.height),
    );
    let screen = monitor.as_ref().map(|m| (m.size().width, m.size().height));
    let size = crate::picture_window::start_size(picture, screen, border);
    // the new size may come later, as a Resized event
    let _ = window.request_inner_size(winit::dpi::PhysicalSize::new(size.0, size.1));
    if let (Some(monitor), Some(screen)) = (monitor, screen) {
        let middle = |from: i32, room: u32, long: u32| {
            from.saturating_add_unsigned(room.saturating_sub(long) / 2)
        };
        window.set_outer_position(winit::dpi::PhysicalPosition::new(
            middle(monitor.position().x, screen.0, size.0 + border.0),
            middle(monitor.position().y, screen.1, size.1 + border.1),
        ));
    }
}

#[cfg(feature = "window")]
impl winit::application::ApplicationHandler for WindowedApp {
    fn new_events(
        &mut self,
        event_loop: &winit::event_loop::ActiveEventLoop,
        cause: winit::event::StartCause,
    ) {
        if self.resting && matches!(cause, winit::event::StartCause::ResumeTimeReached { .. }) {
            self.go_on(event_loop, true);
        }
    }

    // every end comes through here; a quit of the system's menu sends no CloseRequested
    fn exiting(&mut self, _event_loop: &winit::event_loop::ActiveEventLoop) {
        self.run.exiting();
    }

    fn resumed(&mut self, event_loop: &winit::event_loop::ActiveEventLoop) {
        if self.window.is_some() || self.run.state != AppState::WaitingForWindow {
            return;
        }
        let opened = self.open(event_loop);
        let Some(opened) = self.run.start(opened) else {
            event_loop.exit();
            return;
        };
        self.gpu = Some(opened.gpu);
        self.surface = Some(opened.surface);
        self.copy = opened.copy;
        if self.copy.is_none() {
            self.init_gpu_resources();
        }
        // showing the window draws nothing while this handler runs, so the first frame is asked for
        opened.window.request_redraw();
        self.window = Some(opened.window);
    }

    fn window_event(
        &mut self,
        event_loop: &winit::event_loop::ActiveEventLoop,
        _window_id: winit::window::WindowId,
        event: winit::event::WindowEvent,
    ) {
        use winit::event::{ElementState, WindowEvent};

        if self.run.picture_size.is_some() {
            self.picture_event(&event);
            if self.resting && !matches!(event, WindowEvent::RedrawRequested) {
                self.go_on(event_loop, true);
            }
        }
        match event {
            WindowEvent::CloseRequested => {
                self.run.state = AppState::Exiting;
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                if let (Some(gpu), Some(surface)) = (&mut self.gpu, &mut self.surface) {
                    surface.resize(gpu, size.width.max(1), size.height.max(1));
                }
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } => {
                let key_str = format!("{:?}", event.physical_key);
                let key_name = key_str
                    .strip_prefix("Code(")
                    .and_then(|s| s.strip_suffix(')'))
                    .unwrap_or(&key_str);
                if let Some(key) = crate::window::map_key(key_name) {
                    let down = event.state == ElementState::Pressed;
                    self.run.key(key, down, event.repeat || is_synthetic);
                    if key == Key::Escape && self.run.callbacks.escape_closes() {
                        event_loop.exit();
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                if self.run.state != AppState::Running {
                    return;
                }

                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs_f64()
                    * 1000.0;
                self.timer.update(now);
                let dt = self.timer.delta_seconds;

                let (copy, gpu) = (&self.copy, &self.gpu);
                self.run.frame(dt, |rgba| match (copy, gpu) {
                    (Some(copy), Some(gpu)) => copy.upload(&gpu.queue, rgba),
                    _ => Err("picture: there is no window".into()),
                });
                if self.run.failure.is_none() {
                    self.update_mvp();
                }
                let shown = self.run.failure.is_none() && self.draw();
                if self.run.failure.is_some() {
                    event_loop.exit();
                    return;
                }
                self.go_on(event_loop, shown);
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------
// Audio WAV export
// ---------------------------------------------------------------------------

/// Exports a `SampleBuffer` to WAV format bytes (16-bit PCM).
#[must_use]
#[cfg(feature = "audio")]
pub fn export_wav(buf: &crate::audio::SampleBuffer) -> Vec<u8> {
    let num_samples = buf.samples.len();
    let byte_rate = u32::from(buf.channels) * buf.sample_rate * 2;
    let block_align = buf.channels * 2;
    let data_size = (num_samples * 2) as u32;
    let file_size = 36 + data_size;

    let mut out = Vec::with_capacity(44 + num_samples * 2);
    // RIFF header
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&file_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    // fmt chunk
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // chunk size
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&buf.channels.to_le_bytes());
    out.extend_from_slice(&buf.sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
                                                 // data chunk
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_size.to_le_bytes());
    for &s in &buf.samples {
        let clamped = s.clamp(-1.0, 1.0);
        let i16_val = (clamped * 32767.0) as i16;
        out.extend_from_slice(&i16_val.to_le_bytes());
    }
    out
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    struct TestCallbacks {
        init_called: bool,
        update_count: u32,
        fixed_count: u32,
    }

    impl TestCallbacks {
        fn new() -> Self {
            Self {
                init_called: false,
                update_count: 0,
                fixed_count: 0,
            }
        }
    }

    impl AppCallbacks for TestCallbacks {
        fn init(&mut self, _ctx: &mut EngineContext) {
            self.init_called = true;
        }
        fn update(&mut self, _ctx: &mut EngineContext, _dt: f32) {
            self.update_count += 1;
        }
        fn fixed_update(&mut self, _ctx: &mut EngineContext, _fixed_dt: f32) {
            self.fixed_count += 1;
        }
    }

    #[test]
    fn headless_runner_init() {
        let mut runner = HeadlessRunner::new(EngineConfig::default());
        let mut cb = TestCallbacks::new();
        runner.init(&mut cb);
        assert!(cb.init_called);
        assert_eq!(runner.state, AppState::Running);
    }

    #[test]
    fn headless_runner_frame() {
        let mut runner = HeadlessRunner::new(EngineConfig::default());
        let mut cb = TestCallbacks::new();
        runner.init(&mut cb);
        let ok = runner.frame(1.0 / 60.0, &mut cb);
        assert!(ok);
        assert_eq!(cb.update_count, 1);
    }

    #[test]
    fn headless_runner_run_frames() {
        let mut runner = HeadlessRunner::new(EngineConfig::default());
        let mut cb = TestCallbacks::new();
        runner.init(&mut cb);
        runner.run_frames(10, 60.0, &mut cb);
        assert_eq!(cb.update_count, 10);
    }

    #[test]
    fn headless_runner_stop() {
        let mut runner = HeadlessRunner::new(EngineConfig::default());
        let mut cb = TestCallbacks::new();
        runner.init(&mut cb);
        runner.stop();
        let ok = runner.frame(1.0 / 60.0, &mut cb);
        assert!(!ok);
        assert_eq!(runner.state, AppState::Exiting);
    }

    #[test]
    fn headless_runner_fixed_update() {
        let mut runner = HeadlessRunner::new(EngineConfig::default());
        let mut cb = TestCallbacks::new();
        runner.init(&mut cb);
        // 1/30 = 2 fixed steps at 1/60
        runner.frame(1.0 / 30.0, &mut cb);
        assert_eq!(cb.fixed_count, 2);
    }

    #[test]
    fn app_state_variants() {
        assert_ne!(AppState::Running, AppState::Exiting);
        assert_ne!(AppState::WaitingForWindow, AppState::Suspended);
    }

    #[test]
    fn headless_not_running_before_init() {
        let runner = HeadlessRunner::new(EngineConfig::default());
        assert_eq!(runner.state, AppState::WaitingForWindow);
    }

    #[test]
    fn map_winit_key_works() {
        assert_eq!(map_winit_key("Space"), Some(Key::Space));
        assert_eq!(map_winit_key("???"), None);
    }

    #[test]
    fn map_winit_mouse_works() {
        assert_eq!(map_winit_mouse(0), Some(EngineMouseButton::Left));
        assert_eq!(map_winit_mouse(99), None);
    }

    struct SceneCallbacks;
    impl AppCallbacks for SceneCallbacks {
        fn init(&mut self, ctx: &mut EngineContext) {
            ctx.scene.add(crate::scene_graph::Node::new(
                "test",
                crate::scene_graph::NodeKind::Empty,
            ));
        }
        fn update(&mut self, _ctx: &mut EngineContext, _dt: f32) {}
    }

    #[test]
    fn headless_scene_access() {
        let mut runner = HeadlessRunner::new(EngineConfig::default());
        let mut cb = SceneCallbacks;
        runner.init(&mut cb);
        assert_eq!(runner.engine.context.scene.node_count(), 1);
    }

    #[test]
    fn headless_300_frames() {
        let mut runner = HeadlessRunner::new(EngineConfig::default());
        let mut cb = TestCallbacks::new();
        runner.init(&mut cb);
        runner.run_frames(300, 60.0, &mut cb);
        assert_eq!(cb.update_count, 300);
        assert_eq!(runner.engine.frame_count(), 300);
    }

    #[cfg(feature = "audio")]
    #[test]
    fn wav_export_header() {
        let buf = crate::audio::SampleBuffer::zeroed(44100, 2, 100);
        let wav = export_wav(&buf);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[36..40], b"data");
    }

    #[cfg(feature = "audio")]
    #[test]
    fn wav_export_size() {
        let buf = crate::audio::SampleBuffer::zeroed(44100, 1, 10);
        let wav = export_wav(&buf);
        // 44 header + 10 samples * 2 bytes = 64
        assert_eq!(wav.len(), 44 + 10 * 2);
    }
}

#[cfg(test)]
mod run_tests {
    //! [`Run`] with a program that notes what reaches it. The window's answers are made here.
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Default)]
    struct Notes {
        inits: u32,
        updates: u32,
        ends: u32,
        /// the keys of each update that were just pressed
        pressed: Vec<Vec<Key>>,
        /// what the next frames show, first to last; `Same` when empty
        next: Vec<Result<Vec<u8>, String>>,
    }

    struct Program {
        notes: Rc<RefCell<Notes>>,
        size: Option<(u32, u32)>,
        shown: Vec<u8>,
    }

    impl AppCallbacks for Program {
        fn init(&mut self, _ctx: &mut EngineContext) {
            self.notes.borrow_mut().inits += 1;
        }
        fn update(&mut self, ctx: &mut EngineContext, _dt: f32) {
            let mut notes = self.notes.borrow_mut();
            notes.updates += 1;
            let keys = [Key::A, Key::B]
                .into_iter()
                .filter(|k| ctx.input.is_key_just_pressed(*k))
                .collect();
            notes.pressed.push(keys);
        }
        fn exiting(&mut self) {
            self.notes.borrow_mut().ends += 1;
        }
        fn picture_size(&self) -> Option<(u32, u32)> {
            self.size
        }
        fn picture(&mut self) -> Picture<'_> {
            let mut notes = self.notes.borrow_mut();
            if notes.next.is_empty() {
                return Picture::Same;
            }
            match notes.next.remove(0) {
                Ok(rgba) => {
                    self.shown = rgba;
                    Picture::New(&self.shown)
                }
                Err(why) => Picture::Failed(why),
            }
        }
    }

    const SIZE: (u32, u32) = (2, 1);
    const DT: f32 = 1.0 / 60.0;

    fn run(size: Option<(u32, u32)>) -> (Run, Rc<RefCell<Notes>>) {
        let notes = Rc::new(RefCell::new(Notes::default()));
        let program = Program {
            notes: notes.clone(),
            size,
            shown: Vec::new(),
        };
        (Run::new(EngineConfig::default(), Box::new(program)), notes)
    }

    #[test]
    fn a_failed_start_runs_nothing_and_is_returned() {
        for size in [None, Some(SIZE)] {
            let (mut run, notes) = run(size);
            assert!(run.start::<()>(Err("no window".into())).is_none());
            assert!(!run.frame(DT, |_| Ok(())));
            assert_eq!((notes.borrow().inits, notes.borrow().updates), (0, 0));
            assert_eq!(run.result(Ok(())), Err("no window".into()));
        }
    }

    #[test]
    fn a_started_program_is_told_once_that_it_ends() {
        for size in [None, Some(SIZE)] {
            // running, and after a failure
            for failure in [None, Some("lost")] {
                let (mut run, notes) = run(size);
                run.start(Ok(()));
                if let Some(why) = failure {
                    assert_eq!(run.image::<u8>(Err(why.into())), None);
                }
                assert_eq!(notes.borrow().ends, 0);
                run.exiting();
                assert_eq!(notes.borrow().ends, 1);
                run.exiting();
                assert!(!run.frame(DT, |_| Ok(())));
                assert_eq!((notes.borrow().ends, notes.borrow().updates), (1, 0));
                assert_eq!(run.result(Ok(())).is_err(), failure.is_some());
            }
            // one that never started has nothing to finish
            let (mut run, notes) = run(size);
            assert!(run.start::<()>(Err("no window".into())).is_none());
            run.exiting();
            assert_eq!(notes.borrow().ends, 0);
        }
    }

    #[test]
    fn the_end_of_the_images_is_returned() {
        for size in [None, Some(SIZE)] {
            let (mut run, notes) = run(size);
            assert_eq!(run.start(Ok(7)), Some(7));
            assert_eq!(run.image(Ok(Some(1))), Some(1));
            assert_eq!(run.image::<u8>(Err("lost".into())), None);
            assert!(!run.frame(DT, |_| Ok(())));
            assert_eq!(notes.borrow().updates, 0);
            assert!(run.result(Ok(())).unwrap_err().contains("lost"));
        }
    }

    #[test]
    fn a_failed_picture_is_returned() {
        let right = vec![1; 8];
        for next in [
            Err("no ink".to_string()),
            Ok(vec![1; 7]), // another number of bytes
        ] {
            let (mut run, notes) = run(Some(SIZE));
            run.start(Ok(()));
            notes.borrow_mut().next = vec![Ok(right.clone()), next];
            assert!(run.frame(DT, |_| Ok(())));
            assert!(!run.frame(DT, |_| panic!("nothing to keep")));
            assert!(!run.frame(DT, |_| Ok(())));
            assert_eq!(notes.borrow().updates, 2);
            assert!(run.result(Ok(())).unwrap_err().starts_with("picture: "));
        }
        // no picture at all, and one the window could not keep
        let (mut none, _) = run(Some(SIZE));
        none.start(Ok(()));
        assert!(!none.frame(DT, |_| Ok(())));
        assert!(none.result(Ok(())).is_err());
        let (mut full, notes) = run(Some(SIZE));
        full.start(Ok(()));
        notes.borrow_mut().next = vec![Ok(right)];
        assert!(!full.frame(DT, |_| Err("no room".into())));
        assert_eq!(full.result(Ok(())), Err("no room".into()));
    }

    #[cfg(feature = "physics")]
    #[test]
    fn an_engine_that_stopped_is_returned() {
        use crate::physics3d::{BodyDesc, Broadphase, PhysicsConfig, PhysicsWorld};
        // the step that leaves the number range, as in tests/physics_step_refused.rs
        let (mut run, _) = run(None);
        run.start(Ok(()));
        let engine = run.engine.as_mut().expect("started");
        engine.context.physics = PhysicsWorld::new(PhysicsConfig {
            gravity: glam::Vec3::new(0.0, -1_073_741_824.0, 0.0),
            fixed_dt: 1_048_576.0,
            max_steps_per_update: 1,
            substeps: 1,
            broadphase: Broadphase::DynamicTree,
        });
        let body = BodyDesc::dynamic(glam::Vec3::ZERO, 1.0, 1.0);
        engine.context.physics.add_body(body);
        assert!(!run.frame(1_048_576.0, |_| Ok(())));
        assert!(run.result(Ok(())).unwrap_err().starts_with("engine: "));
    }

    #[test]
    fn the_first_failure_stays_and_the_loop_s_own_is_returned_too() {
        let (mut one, _) = run(None);
        one.fail("first".into());
        one.fail("second".into());
        assert_eq!(one.result(Err("loop".into())), Err("first".into()));
        let (two, _) = run(None);
        assert_eq!(two.result(Err("loop".into())), Err("loop".into()));
        let (three, _) = run(None);
        assert_eq!(three.result(Ok(())), Ok(()));
    }

    #[cfg(feature = "gpu")]
    #[test]
    fn a_new_picture_is_kept_when_the_window_has_no_image() {
        use crate::window_surface::{Chooser, Got, Step};
        for missed in [Got::Timeout, Got::Occluded, Got::Outdated] {
            let (mut run, notes) = run(Some(SIZE));
            run.start(Ok(()));
            notes.borrow_mut().next = vec![Ok(vec![1; 8]), Ok(vec![2; 8])];
            let kept = RefCell::new(Vec::new());
            let mut chooser = Chooser::default();
            let mut on_screen = Vec::new();
            for answer in [Got::Success(()), missed.clone(), Got::Success(())] {
                assert!(run.frame(DT, |rgba| {
                    kept.borrow_mut().push(rgba.to_vec());
                    Ok(())
                }));
                let image = match chooser.choose(answer, None) {
                    Step::Draw(()) => Ok(Some(())),
                    Step::Skip => Ok(None),
                    other => panic!("{other:?}"),
                };
                if run.image(image).is_some() {
                    on_screen.push(kept.borrow().last().cloned());
                }
            }
            assert_eq!(on_screen, [Some(vec![1; 8]), Some(vec![2; 8])]);
            assert_eq!(kept.borrow().len(), 2, "the same is not sent again");
        }
    }

    #[test]
    fn presses_wait_their_turn_only_with_a_picture() {
        for (size, wanted) in [
            (None, vec![vec![Key::A, Key::B], vec![]]),
            (Some(SIZE), vec![vec![Key::A], vec![Key::B]]),
        ] {
            let (mut run, notes) = run(size);
            run.start(Ok(()));
            notes.borrow_mut().next = vec![Ok(vec![0; 8])];
            run.key(Key::A, true, false);
            run.key(Key::A, true, true);
            run.key(Key::B, true, false);
            assert!(run.frame(DT, |_| Ok(())));
            assert!(run.frame(DT, |_| Ok(())));
            assert_eq!(notes.borrow().pressed, wanted);
        }
    }

    #[test]
    fn only_a_picture_that_is_not_shown_rests() {
        let (without, _) = run(None);
        assert_eq!((without.rest(true), without.rest(false)), (None, None));
        let (with, _) = run(Some(SIZE));
        assert_eq!((with.rest(true), with.rest(false)), (None, Some(REST)));
    }

    struct Plain;
    impl AppCallbacks for Plain {
        fn init(&mut self, _ctx: &mut EngineContext) {}
        fn update(&mut self, _ctx: &mut EngineContext, _dt: f32) {}
    }

    #[test]
    fn a_program_that_says_nothing_is_as_before() {
        assert_eq!(Plain.picture_size(), None);
        assert!(Plain.escape_closes());
    }

    #[cfg(feature = "window")]
    #[test]
    fn a_window_without_a_picture_is_made_as_before() {
        use winit::dpi::{LogicalSize, PhysicalSize, Size};
        let config = crate::window::WindowConfig::default();
        let before = window_attributes(&config, None);
        // version 0.9.0: the config's size in logical pixels, visible from the start
        let size = Size::from(LogicalSize::new(1280_u32, 720_u32));
        assert_eq!((before.inner_size, before.visible), (Some(size), true));
        assert_eq!(
            (before.title.as_str(), before.resizable),
            ("ALICE Engine", true)
        );
        let with = window_attributes(&config, Some((640, 360)));
        let size = Size::from(PhysicalSize::new(640_u32, 360_u32));
        assert_eq!((with.inner_size, with.visible), (Some(size), false));
    }
}
