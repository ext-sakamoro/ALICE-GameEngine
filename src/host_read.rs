//! The dependency between what the GPU wrote and the CPU's read of a mapped buffer

/// Records, at the end of `encoder`, the dependency from everything the GPU wrote to the CPU's
/// reads of a mapped buffer. Call it on an encoder whose copy the CPU maps and reads.
///
/// wgpu records none when a buffer is mapped for reading
/// (<https://github.com/gfx-rs/wgpu/issues/9306>), and Vulkan requires one: without it a mapped
/// read may return old contents. On another backend the device gives no Vulkan handle and nothing
/// is recorded; those synchronise mapping themselves. Remove this once wgpu records it.
// wgpu builds its Vulkan backend only for the targets of this predicate
#[cfg(any(
    windows,
    all(unix, not(target_os = "emscripten"), not(target_vendor = "apple"))
))]
pub fn before_host_read(device: &wgpu::Device, encoder: &mut wgpu::CommandEncoder) {
    use ash::vk;
    // SAFETY: the handle is only cloned to record into an encoder of the same device, which
    // outlives the call; it is never used to destroy anything
    let raw = unsafe {
        device
            .as_hal::<wgpu::hal::api::Vulkan>()
            .map(|d| d.raw_device().clone())
    };
    let Some(raw) = raw else {
        return;
    };
    let barrier = [vk::MemoryBarrier::default()
        .src_access_mask(vk::AccessFlags::MEMORY_WRITE)
        .dst_access_mask(vk::AccessFlags::HOST_READ)];
    // SAFETY: the command buffer is the one wgpu is recording for `encoder`, still open; a
    // pipeline barrier changes no state wgpu tracks, and the handle is not kept
    unsafe {
        encoder.as_hal_mut::<wgpu::hal::api::Vulkan, _, _>(|e| {
            if let Some(e) = e {
                raw.cmd_pipeline_barrier(
                    e.raw_handle(),
                    vk::PipelineStageFlags::ALL_COMMANDS,
                    vk::PipelineStageFlags::HOST,
                    vk::DependencyFlags::empty(),
                    &barrier,
                    &[],
                    &[],
                );
            }
        });
    }
}

/// Records nothing: there is no Vulkan backend on this target
#[cfg(not(any(
    windows,
    all(unix, not(target_os = "emscripten"), not(target_vendor = "apple"))
)))]
pub const fn before_host_read(_device: &wgpu::Device, _encoder: &mut wgpu::CommandEncoder) {}
