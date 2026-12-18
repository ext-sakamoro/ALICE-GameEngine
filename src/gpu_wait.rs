//! Waiting for the GPU, and reading a buffer it filled
//!
//! Every wait of this crate goes through [`wait_for_gpu`], and every read of a mapped buffer
//! through [`read_buffer`]: a device that is lost or out of memory ends in an `Err`, never in a
//! panic or in a wait without an end.
//!
//! Limits: the panic is caught by unwinding, so a program built with `panic = "abort"` still
//! ends there, and the panic hook runs in any case. Dropping a `wgpu::Queue` ends the process
//! when the driver reports anything but a loss while it waits for the queue; nothing here can
//! prevent that.

use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::time::Duration;

/// The longest wait for the GPU
pub const LONGEST_WAIT: Duration = Duration::from_secs(60);

/// How the text of the panic starts that `wgpu::Device::poll` raises for an error of the device.
/// <https://github.com/gfx-rs/wgpu/pull/11169> makes `poll` return instead; the catch goes then
const DEVICE_PANIC: &str = "Error in Device::poll";

/// Waits until the GPU has finished what was submitted, at most [`LONGEST_WAIT`]. The callbacks
/// that are due run meanwhile, on this thread; a panic of theirs goes on to the caller
///
/// # Errors
///
/// What the device reported (a loss, no memory left), or that the time was up. `Ok` does not say
/// that a mapping succeeded: its own callback does
pub fn wait_for_gpu(device: &wgpu::Device) -> Result<(), String> {
    let wait = wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(LONGEST_WAIT),
    };
    poll(device, wait)
}

fn poll(device: &wgpu::Device, kind: wgpu::PollType) -> Result<(), String> {
    match catch_unwind(AssertUnwindSafe(|| device.poll(kind))) {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(e)) => Err(e.to_string()),
        Err(panic) => match panic.downcast::<String>() {
            Ok(text) if text.starts_with(DEVICE_PANIC) => Err(*text),
            Ok(text) => resume_unwind(text),
            Err(other) => resume_unwind(other),
        },
    }
}

/// Runs, without waiting, the callbacks that are due, the device-lost one among them. On wgpu 31
/// `Device::destroy` only marks the device invalid; the lost callback (reason `Destroyed`) runs
/// at the next poll once the queue is empty (wgpu-core 31.0.1, `Device::maintain` in
/// device/resource.rs), and creating resources on it reports no error to the error scopes
///
/// # Errors
///
/// What the device reported, as [`wait_for_gpu`]
pub fn poll_due(device: &wgpu::Device) -> Result<(), String> {
    poll(device, wgpu::PollType::Poll)
}

/// Records, after the copies into `buffer` already in `encoder`, the move of `buffer` to
/// `MAP_READ`, so that the CPU sees what they wrote once the buffer is mapped. Call it before
/// `encoder` is finished, for every buffer that [`read_buffer`] reads afterwards
///
/// wgpu turns the move into a barrier from the copies' writes to the host's read (on Vulkan:
/// `HOST` stage and `HOST_READ` access). Mapping does not record it: see the `TODO(#9306)` in
/// wgpu-core's `Buffer::map_async` (resource.rs, 31.0.1). Once wgpu records the move when the
/// buffer is mapped, this call can go
pub fn before_host_read(encoder: &mut wgpu::CommandEncoder, buffer: &wgpu::Buffer) {
    encoder.transition_resources(
        std::iter::once(wgpu::BufferTransition {
            buffer,
            state: wgpu::BufferUses::MAP_READ,
        }),
        std::iter::empty(),
    );
}

/// Maps `buffer`, waits, and returns what `read` makes of its bytes. The buffer is unmapped
/// afterwards, and needs `wgpu::BufferUsages::MAP_READ`
///
/// # Errors
///
/// Those of [`wait_for_gpu`], and a mapping that failed or was never answered
pub fn read_buffer<T>(
    device: &wgpu::Device,
    buffer: &wgpu::Buffer,
    read: impl FnOnce(&[u8]) -> T,
) -> Result<T, String> {
    let (answer, mapped) = std::sync::mpsc::channel();
    buffer.map_async(wgpu::MapMode::Read, .., move |result| {
        // nobody listens any more only when the wait below has failed, which is returned
        let _ = answer.send(result);
    });
    if let Err(e) = wait_for_gpu(device) {
        // takes the request back, so the buffer can be used if the device still can
        buffer.unmap();
        return Err(e);
    }
    mapped
        .try_recv()
        .map_err(|_| "the mapping of a buffer was not answered".to_string())?
        .map_err(|e| e.to_string())?;
    let out = {
        let bytes = buffer.get_mapped_range(..).map_err(|e| e.to_string())?;
        read(&bytes)
    };
    buffer.unmap();
    Ok(out)
}
