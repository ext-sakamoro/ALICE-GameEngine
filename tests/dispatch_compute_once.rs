//! The one-shot compute helper, on a device made without a window.
//!
//! oracle (closed form): a shader writes `out[i] = 3 i + 1` for i in 0..64 with one workgroup of
//! 64; the helper returns exactly those 64 u32 little-endian words. A dispatch of zero workgroups
//! leaves the buffer as it was created (zeros), so the readback has to come from the dispatch, not
//! from the copy. A run without a readback returns no bytes.

#[cfg(feature = "gpu")]
mod gpu {
    use alice_game_engine::gpu::dispatch_compute_once;

    const N: u32 = 64;
    const SHADER: &str = "
        @group(0) @binding(0) var<storage, read_write> out: array<u32>;
        @compute @workgroup_size(64)
        fn main(@builtin(global_invocation_id) id: vec3<u32>) {
            out[id.x] = 3u * id.x + 1u;
        }
    ";

    struct Setup {
        device: wgpu::Device,
        queue: wgpu::Queue,
        pipeline: wgpu::ComputePipeline,
        bind_group: wgpu::BindGroup,
        out: wgpu::Buffer,
    }

    fn setup() -> Setup {
        let instance = wgpu::Instance::default();
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .expect("adapter");
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .expect("device");
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("compute-once-test"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("compute-once-test"),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        let out = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("compute-once-out"),
            size: u64::from(N) * 4,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("compute-once-test"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: out.as_entire_binding(),
            }],
        });
        Setup {
            device,
            queue,
            pipeline,
            bind_group,
            out,
        }
    }

    fn words(bytes: &[u8]) -> Vec<u32> {
        bytes
            .chunks_exact(4)
            .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
            .collect()
    }

    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn the_readback_is_what_the_shader_wrote() {
        let s = setup();
        let size = u64::from(N) * 4;
        let empty = dispatch_compute_once(
            &s.device,
            &s.queue,
            &s.pipeline,
            &s.bind_group,
            (0, 1, 1),
            Some((&s.out, size)),
        )
        .expect("no dispatch");
        assert_eq!(words(&empty), vec![0; N as usize]);
        let got = dispatch_compute_once(
            &s.device,
            &s.queue,
            &s.pipeline,
            &s.bind_group,
            (1, 1, 1),
            Some((&s.out, size)),
        )
        .expect("dispatch");
        let want: Vec<u32> = (0..N).map(|i| 3 * i + 1).collect();
        assert_eq!(words(&got), want);
    }

    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn without_a_readback_it_returns_no_bytes() {
        let s = setup();
        let got = dispatch_compute_once(
            &s.device,
            &s.queue,
            &s.pipeline,
            &s.bind_group,
            (1, 1, 1),
            None,
        )
        .expect("dispatch");
        assert!(got.is_empty());
    }
}

/// `GpuContext::dispatch_compute_once` needs a window surface to build, so it cannot run here. It
/// stays the free function by construction: its body is one call that passes its own device,
/// queue and every argument through unchanged
#[test]
fn the_method_only_calls_the_free_function() {
    // a Windows checkout may give the file CRLF line ends; the shape below is written with LF
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/gpu.rs"))
        .expect("src/gpu.rs")
        .replace("\r\n", "\n");
    let head = "    pub fn dispatch_compute_once(\n        &self,";
    assert_eq!(src.matches(head).count(), 1, "one method");
    let start = src.find(head).expect("method");
    let open = start
        + src[start..]
            .find(") -> Result<Vec<u8>, String> {")
            .expect("signature");
    let close = open + src[open..].find("\n    }\n").expect("end of method");
    let body: String = src[open..close]
        .trim_start_matches(") -> Result<Vec<u8>, String> {")
        .split_whitespace()
        .collect();
    assert_eq!(
        body,
        "dispatch_compute_once(&self.device,&self.queue,pipeline,bind_group,workgroups,readback_target,)"
    );
}
