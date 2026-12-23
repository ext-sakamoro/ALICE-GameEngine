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

/// The seven answers of `wgpu::Surface::get_current_texture`, over any image type, so the choice of
/// what to do with each is one function that runs without a GPU
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Got<T> {
    Success(T),
    Suboptimal(T),
    Timeout,
    Occluded,
    Outdated,
    Lost,
    /// with the text of the validation error, if one was caught
    Validation(Option<String>),
}

impl Got<wgpu::SurfaceTexture> {
    fn of(answer: wgpu::CurrentSurfaceTexture, error: Option<String>) -> Self {
        use wgpu::CurrentSurfaceTexture as Answer;
        match answer {
            Answer::Success(t) => Self::Success(t),
            Answer::Suboptimal(t) => Self::Suboptimal(t),
            Answer::Timeout => Self::Timeout,
            Answer::Occluded => Self::Occluded,
            Answer::Outdated => Self::Outdated,
            Answer::Lost => Self::Lost,
            Answer::Validation => Self::Validation(error),
        }
    }
}

/// What [`WindowSurface::next_frame`] does with an answer
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step<T> {
    /// draw on this image
    Draw(T),
    /// no image this frame; ask again next frame
    Skip,
    /// make the surface anew, then ask again next frame
    Remake,
    /// the program cannot go on
    Fail(String),
}

/// The choices of [`WindowSurface::next_frame`], without the surface: counts, whether the surface
/// is to be configured again, and the lost surfaces in a row
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Chooser {
    counts: FrameCounts,
    stale: bool,
    remakes_in_a_row: u32,
}

impl Chooser {
    /// The step for `got`; `device_lost` is the reason the device was lost, if it was
    pub(crate) fn choose<T>(&mut self, got: Got<T>, device_lost: Option<&str>) -> Step<T> {
        if !matches!(got, Got::Lost) {
            self.remakes_in_a_row = 0;
        }
        match got {
            Got::Success(t) => {
                self.counts.good += 1;
                Step::Draw(t)
            }
            Got::Suboptimal(t) => {
                self.counts.suboptimal += 1;
                self.stale = true;
                Step::Draw(t)
            }
            Got::Timeout => {
                self.counts.timeout += 1;
                Step::Skip
            }
            Got::Occluded => {
                self.counts.occluded += 1;
                Step::Skip
            }
            Got::Outdated => {
                self.counts.outdated += 1;
                self.stale = true;
                Step::Skip
            }
            Got::Lost => {
                self.counts.lost += 1;
                if let Some(reason) = device_lost {
                    return Step::Fail(reason.to_string());
                }
                self.remakes_in_a_row += 1;
                if self.remakes_in_a_row > MOST_REMAKES {
                    return Step::Fail(format!("surface: lost again after {MOST_REMAKES} remakes"));
                }
                self.stale = true;
                Step::Remake
            }
            Got::Validation(error) => {
                Step::Fail(device_lost.map_or_else(|| invalid(error.as_deref()), str::to_string))
            }
        }
    }
}

/// The answer of [`frame_now`] for `got`
fn once<T>(got: Got<T>) -> Result<T, String> {
    Err(match got {
        Got::Success(t) | Got::Suboptimal(t) => return Ok(t),
        Got::Timeout => "surface: timeout".into(),
        Got::Occluded => "surface: the window is occluded".into(),
        Got::Outdated => "surface: outdated, configure it again".into(),
        Got::Lost => "surface: lost".into(),
        Got::Validation(error) => invalid(error.as_deref()),
    })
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

fn invalid(error: Option<&str>) -> String {
    format!("surface: validation error: {}", error.unwrap_or("no text"))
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
    let (answer, error) = ask(device, surface);
    once(Got::of(answer, error))
}

/// Makes the surface of the same window anew
pub type Remake = Box<dyn Fn() -> Result<wgpu::Surface<'static>, String>>;

/// The surface of a window, kept usable from frame to frame
pub struct WindowSurface {
    surface: wgpu::Surface<'static>,
    remake: Remake,
    device_lost: Arc<Mutex<Option<String>>>,
    chooser: Chooser,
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
            device_lost,
            chooser: Chooser::default(),
        }
    }

    /// The answers so far
    #[must_use]
    pub const fn counts(&self) -> FrameCounts {
        self.chooser.counts
    }

    /// Fits the surface to a window of another size
    pub fn resize(&mut self, gpu: &mut GpuContext, width: u32, height: u32) {
        gpu.resize(&self.surface, width, height);
        self.chooser.stale = false;
    }

    /// The image to draw this frame on, or `None` when there is none this time: ask again next
    /// frame. Present it with `wgpu::Queue::present`
    ///
    /// # Errors
    ///
    /// The device is lost, the surface is used wrongly, or it stays lost ([`MOST_REMAKES`])
    pub fn next_frame(&mut self, gpu: &GpuContext) -> Result<Option<wgpu::SurfaceTexture>, String> {
        self.device_alive()?;
        if self.chooser.stale {
            self.surface.configure(&gpu.device, &gpu.surface_config);
            self.chooser.stale = false;
        }
        let (answer, error) = ask(&gpu.device, &self.surface);
        let lost = self.device_alive().err();
        match self.chooser.choose(Got::of(answer, error), lost.as_deref()) {
            Step::Draw(t) => Ok(Some(t)),
            Step::Skip => Ok(None),
            Step::Remake => {
                self.surface = (self.remake)()?;
                Ok(None)
            }
            Step::Fail(why) => Err(why),
        }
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
        log::info!("window images: {}", self.chooser.counts);
    }
}

#[cfg(test)]
mod tests {
    //! Each of the seven answers, as the table of the upgrade's design note gives it: what a
    //! program with an event loop does ([`Chooser`]) and what a one-image caller gets ([`once`]).
    //! The image type is a number here; the mapping from wgpu's own enum ([`Got::of`]) needs a
    //! surface and is not reached.
    use super::*;

    const LOST: &str = "device lost (Unknown): gone";

    fn fresh() -> Chooser {
        Chooser::default()
    }

    #[test]
    fn each_answer_leads_to_its_step() {
        let cases: [(Got<u32>, Step<u32>, bool); 7] = [
            (Got::Success(7), Step::Draw(7), false),
            (Got::Suboptimal(8), Step::Draw(8), true),
            (Got::Timeout, Step::Skip, false),
            (Got::Occluded, Step::Skip, false),
            (Got::Outdated, Step::Skip, true),
            (Got::Lost, Step::Remake, true),
            (
                Got::Validation(Some("bad view".into())),
                Step::Fail("surface: validation error: bad view".into()),
                false,
            ),
        ];
        let mut compared = 0;
        for (got, step, stale) in cases {
            let mut c = fresh();
            let label = format!("{got:?}");
            assert_eq!(c.choose(got, None), step, "{label}");
            assert_eq!(c.stale, stale, "{label}: configure again");
            compared += 1;
        }
        assert_eq!(compared, 7);
    }

    #[test]
    fn each_answer_is_counted_once_in_its_own_place() {
        let mut c = fresh();
        let _ = c.choose(Got::Success(0), None);
        let _ = c.choose(Got::Suboptimal(0), None);
        for _ in 0..2 {
            let _ = c.choose(Got::<u32>::Timeout, None);
        }
        for _ in 0..3 {
            let _ = c.choose(Got::<u32>::Occluded, None);
        }
        for _ in 0..4 {
            let _ = c.choose(Got::<u32>::Outdated, None);
        }
        for _ in 0..5 {
            let _ = c.choose(Got::<u32>::Lost, None);
        }
        let _ = c.choose(Got::<u32>::Validation(None), None);
        assert_eq!(
            c.counts,
            FrameCounts {
                good: 1,
                suboptimal: 1,
                timeout: 2,
                occluded: 3,
                outdated: 4,
                lost: 5,
            }
        );
    }

    #[test]
    fn a_lost_surface_is_remade_at_most_so_often_in_a_row() {
        let mut c = fresh();
        for i in 1..=MOST_REMAKES {
            assert_eq!(c.choose(Got::<u32>::Lost, None), Step::Remake, "remake {i}");
        }
        assert_eq!(
            c.choose(Got::<u32>::Lost, None),
            Step::Fail(format!("surface: lost again after {MOST_REMAKES} remakes"))
        );
        // any other answer starts the count again
        let mut c = fresh();
        for _ in 0..MOST_REMAKES {
            let _ = c.choose(Got::<u32>::Lost, None);
        }
        assert_eq!(c.choose(Got::<u32>::Timeout, None), Step::Skip);
        assert_eq!(c.choose(Got::<u32>::Lost, None), Step::Remake);
    }

    #[test]
    fn a_lost_device_ends_the_program_rather_than_remaking() {
        let mut c = fresh();
        assert_eq!(
            c.choose(Got::<u32>::Lost, Some(LOST)),
            Step::Fail(LOST.into())
        );
        assert_eq!(c.remakes_in_a_row, 0);
        // a validation error on a lost device names the loss, its cause
        assert_eq!(
            fresh().choose(Got::<u32>::Validation(Some("x".into())), Some(LOST)),
            Step::Fail(LOST.into())
        );
        // the device's state does not change what an image is
        assert_eq!(fresh().choose(Got::Success(3), Some(LOST)), Step::Draw(3));
    }

    #[test]
    fn a_one_image_caller_gets_the_image_or_the_reason() {
        assert_eq!(once(Got::Success(1)), Ok(1));
        assert_eq!(once(Got::Suboptimal(2)), Ok(2));
        let reasons = [
            (Got::<u32>::Timeout, "surface: timeout"),
            (Got::Occluded, "surface: the window is occluded"),
            (Got::Outdated, "surface: outdated, configure it again"),
            (Got::Lost, "surface: lost"),
            (Got::Validation(None), "surface: validation error: no text"),
        ];
        for (got, why) in reasons {
            assert_eq!(once(got), Err(why.to_string()));
        }
    }
}
