//! The images of a window, one per frame, and what to do when there is none
//!
//! [`wgpu::Surface::get_current_texture`] answers in seven ways. [`WindowSurface::next_frame`]
//! is for a program with an event loop: it skips a frame, configures the surface again or makes
//! it anew, and returns an error when the program cannot go on. [`frame_now`] is for a caller
//! that draws one image: everything without an image is an error that names the reason.

use crate::gpu::GpuContext;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

/// How often in a row a lost surface is made anew before [`WindowSurface::next_frame`] gives up
pub const MOST_REMAKES: u32 = 8;

/// How often each answer came
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameCounts {
    /// An image that fits the window
    pub good: u64,
    /// An image to draw, after which the surface is configured again
    pub suboptimal: u64,
    /// No image in time, the frame is skipped
    pub timeout: u64,
    /// The window cannot be seen, the frame is skipped
    pub occluded: u64,
    /// The window has changed, the surface is configured again
    pub outdated: u64,
    /// The surface was lost and made anew
    pub lost: u64,
}

impl fmt::Display for FrameCounts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} good, {} suboptimal; none: {} timeout, {} occluded, {} outdated, {} lost",
            self.good, self.suboptimal, self.timeout, self.occluded, self.outdated, self.lost
        )
    }
}

/// Asks for the next image, with the validation error text if there was one
fn ask(
    device: &wgpu::Device,
    surface: &wgpu::Surface<'_>,
) -> (wgpu::CurrentSurfaceTexture, Option<String>) {
    // without a scope the error would go to the uncaptured-error handler, which panics
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let answer = surface.get_current_texture();
    let error = pollster::block_on(scope.pop()).map(|e| e.to_string());
    (answer, error)
}

fn invalid(error: Option<String>) -> String {
    format!(
        "surface: validation error: {}",
        error.as_deref().unwrap_or("no text")
    )
}

/// The next image of `surface`, for a caller without an event loop. After an image that fits the
/// window no longer (`Suboptimal`) the next call is better preceded by a `configure`
///
/// # Errors
///
/// The reason there is no image
pub fn frame_now(
    device: &wgpu::Device,
    surface: &wgpu::Surface<'_>,
) -> Result<wgpu::SurfaceTexture, String> {
    use wgpu::CurrentSurfaceTexture as Answer;
    let (answer, error) = ask(device, surface);
    Err(match answer {
        Answer::Success(t) | Answer::Suboptimal(t) => return Ok(t),
        Answer::Timeout => "surface: timeout".into(),
        Answer::Occluded => "surface: the window is occluded".into(),
        Answer::Outdated => "surface: outdated, configure it again".into(),
        Answer::Lost => "surface: lost".into(),
        Answer::Validation => invalid(error),
    })
}

/// Makes the surface of the same window anew
pub type Remake = Box<dyn Fn() -> Result<wgpu::Surface<'static>, String>>;

/// The surface of a window, kept usable from frame to frame
pub struct WindowSurface {
    surface: wgpu::Surface<'static>,
    remake: Remake,
    /// To be configured again before the next image is asked for
    stale: bool,
    remakes_in_a_row: u32,
    device_lost: Arc<Mutex<Option<String>>>,
    counts: FrameCounts,
}

impl WindowSurface {
    /// Takes over `surface`, configured for `device`, and the device's lost callback
    #[must_use]
    pub fn new(device: &wgpu::Device, surface: wgpu::Surface<'static>, remake: Remake) -> Self {
        let device_lost = Arc::new(Mutex::new(None));
        let report = Arc::clone(&device_lost);
        device.set_device_lost_callback(move |reason, message| {
            *report.lock().unwrap_or_else(PoisonError::into_inner) =
                Some(format!("device lost ({reason:?}): {message}"));
        });
        Self {
            surface,
            remake,
            stale: false,
            remakes_in_a_row: 0,
            device_lost,
            counts: FrameCounts::default(),
        }
    }

    /// The answers so far
    #[must_use]
    pub const fn counts(&self) -> FrameCounts {
        self.counts
    }

    /// Fits the surface to a window of another size
    pub fn resize(&mut self, gpu: &mut GpuContext, width: u32, height: u32) {
        gpu.resize(&self.surface, width, height);
        self.stale = false;
    }

    /// The image to draw this frame on, or `None` when there is none this time: ask again next
    /// frame. Present it with `wgpu::Queue::present`
    ///
    /// # Errors
    ///
    /// The device is lost, the surface is used wrongly, or it stays lost ([`MOST_REMAKES`])
    pub fn next_frame(&mut self, gpu: &GpuContext) -> Result<Option<wgpu::SurfaceTexture>, String> {
        use wgpu::CurrentSurfaceTexture as Answer;
        self.device_alive()?;
        if self.stale {
            self.surface.configure(&gpu.device, &gpu.surface_config);
            self.stale = false;
        }
        let (answer, error) = ask(&gpu.device, &self.surface);
        if !matches!(answer, Answer::Lost) {
            self.remakes_in_a_row = 0;
        }
        let count = match answer {
            Answer::Success(t) => {
                self.counts.good += 1;
                return Ok(Some(t));
            }
            Answer::Suboptimal(t) => {
                self.counts.suboptimal += 1;
                self.stale = true;
                return Ok(Some(t));
            }
            Answer::Timeout => &mut self.counts.timeout,
            Answer::Occluded => &mut self.counts.occluded,
            Answer::Outdated => {
                self.stale = true;
                &mut self.counts.outdated
            }
            Answer::Lost => {
                self.counts.lost += 1;
                self.device_alive()?;
                self.remakes_in_a_row += 1;
                if self.remakes_in_a_row > MOST_REMAKES {
                    return Err(format!("surface: lost again after {MOST_REMAKES} remakes"));
                }
                self.surface = (self.remake)()?;
                self.stale = true;
                return Ok(None);
            }
            Answer::Validation => {
                self.device_alive()?;
                return Err(invalid(error));
            }
        };
        *count += 1;
        Ok(None)
    }

    fn device_alive(&self) -> Result<(), String> {
        let lost = self
            .device_lost
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        lost.clone().map_or(Ok(()), Err)
    }
}

impl Drop for WindowSurface {
    fn drop(&mut self) {
        log::info!("window images: {}", self.counts);
    }
}
