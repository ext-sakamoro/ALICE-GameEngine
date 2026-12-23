//! The window that shows a finished picture, without a window.
//!
//! oracles:
//! - the copy pass: the expected image is laid out here pixel by pixel, with no shader and no
//!   [`Placement`]: the multiple is found by counting up while it still fits, a window pixel's
//!   picture pixel by integer division. Every byte of every image is compared, for 4 formats and
//!   7 window sizes. The picture holds every value 0..=255 in each colour and alpha 0, 128, 255.
//! - the mouse: the window's pixels that show a picture pixel, from the same layout, have to lead
//!   back to that pixel; every pixel beside the picture has to lead outside.
//! - input: what a frame gets is counted against the list of events sent.
//!
//! Each comparison asserts how much was compared, so comparing nothing fails.

use alice_game_engine::input::{InputState, Key, MouseButton};
use alice_game_engine::picture_window::{start_size, InputQueue, Picture, Placement, WHEEL_STEP};

/// Not square, and enough pixels for every value in every colour
const W: u32 = 32;
const H: u32 = 20;

/// Windows not smaller than the picture: 1, 2 and 3 times, with a rest on both axes, tall, wide,
/// and one pixel short of 2 times
const LARGE: [(u32, u32); 7] = [
    (W, H),
    (2 * W, 2 * H),
    (3 * W, 3 * H),
    (77, 59),
    (40, 200),
    (301, 21),
    (2 * W - 1, 2 * H),
];

/// Windows smaller than the picture on at least one axis
const SMALL: [(u32, u32); 5] = [(16, 10), (31, 20), (W, 7), (9, 300), (20, 20)];

/// The multiple and the corner, found without [`Placement`]
fn layout(window: (u32, u32)) -> (u32, u32, u32) {
    let mut k = 1;
    while (k + 1) * W <= window.0 && (k + 1) * H <= window.1 {
        k += 1;
    }
    assert!(k * W <= window.0 && k * H <= window.1);
    (k, (window.0 - k * W) / 2, (window.1 - k * H) / 2)
}

/// The picture pixel that the window's pixel shows, `None` beside the picture
fn shown(window: (u32, u32), x: u32, y: u32) -> Option<(u32, u32)> {
    let (k, left, top) = layout(window);
    let (px, py) = (x.checked_sub(left)? / k, y.checked_sub(top)? / k);
    (px < W && py < H).then_some((px, py))
}

#[test]
fn the_picture_lies_at_the_largest_multiple_in_the_middle() {
    for window in LARGE {
        let (k, x, y) = layout(window);
        let p = Placement::new((W, H), window);
        assert_eq!(
            (p.x, p.y, p.width, p.height),
            (x, y, k * W, k * H),
            "{window:?}"
        );
    }
    let known = Placement::new((1280, 720), (3840, 2160));
    assert_eq!(
        (known.x, known.y, known.width, known.height),
        (0, 0, 3840, 2160)
    );
}

#[test]
fn a_small_window_shows_all_of_it_in_proportion() {
    for (ww, wh) in SMALL {
        let p = Placement::new((W, H), (ww, wh));
        assert!(p.x + p.width <= ww && p.y + p.height <= wh);
        // one axis is full, the other is the exact proportion rounded down
        let exact_h = f64::from(H) * f64::from(ww) / f64::from(W);
        let exact_w = f64::from(W) * f64::from(wh) / f64::from(H);
        let wanted = if exact_h <= f64::from(wh) {
            (ww, exact_h.floor() as u32)
        } else {
            (exact_w.floor() as u32, wh)
        };
        assert_eq!((p.width, p.height), wanted, "{ww}x{wh}");
        assert_eq!((p.x, p.y), ((ww - wanted.0) / 2, (wh - wanted.1) / 2));
    }
    // nothing to divide by zero
    let least = Placement::new((1280, 720), (1, 1));
    assert_eq!((least.width, least.height), (1, 1));
    let none = Placement::new((1280, 720), (0, 0));
    assert_eq!((none.width, none.height), (1, 1));
}

#[test]
fn the_mouse_finds_the_picture_pixel_it_is_over() {
    let (mut over, mut beside) = (0_u32, 0_u32);
    for window in LARGE {
        let p = Placement::new((W, H), window);
        for y in 0..window.1 {
            for x in 0..window.0 {
                let (px, py) = p.to_picture(f64::from(x) + 0.5, f64::from(y) + 0.5);
                let inside = px >= 0.0 && py >= 0.0 && px < W as f32 && py < H as f32;
                if let Some(pixel) = shown(window, x, y) {
                    assert!(inside, "{window:?} {x},{y}");
                    assert_eq!((px as u32, py as u32), pixel, "{window:?} {x},{y}");
                    over += 1;
                } else {
                    assert!(!inside, "{window:?} {x},{y} gives {px},{py}");
                    beside += 1;
                }
            }
        }
    }
    assert!(
        over > 10_000 && beside > 5_000,
        "{over} over, {beside} beside"
    );
}

#[test]
fn the_mouse_finds_every_pixel_centre_of_a_shrunk_picture() {
    let mut compared = 0;
    for window in SMALL {
        let p = Placement::new((W, H), window);
        for y in 0..H {
            for x in 0..W {
                let along = |i: u32, n: u32, from: u32, long: u32| {
                    f64::from(from) + (f64::from(i) + 0.5) * f64::from(long) / f64::from(n)
                };
                let at = p.to_picture(along(x, W, p.x, p.width), along(y, H, p.y, p.height));
                assert_eq!((at.0 as u32, at.1 as u32), (x, y), "{window:?}");
                compared += 1;
            }
        }
    }
    assert_eq!(compared, 5 * W * H);
}

#[test]
fn a_window_starts_as_large_as_the_screen_has_room_for() {
    let p = (1280, 720);
    assert_eq!(start_size(p, Some((3840, 2160)), (0, 28)), (2560, 1440));
    assert_eq!(start_size(p, Some((3840, 2160)), (0, 0)), (3840, 2160));
    // the title bar is what does not fit
    assert_eq!(start_size(p, Some((2560, 1440)), (0, 0)), (2560, 1440));
    assert_eq!(start_size(p, Some((2560, 1440)), (0, 28)), (1280, 720));
    assert_eq!(start_size(p, Some((800, 600)), (0, 28)), (1280, 720));
    assert_eq!(start_size(p, None, (0, 28)), (1280, 720));
}

#[test]
fn a_picture_that_cannot_be_shown_says_why() {
    let size = (W, H);
    let right = vec![0; (W * H * 4) as usize];
    assert_eq!(Picture::New(&right).check(size, false), Ok(()));
    assert_eq!(Picture::Same.check(size, true), Ok(()));
    for (picture, held) in [
        (Picture::New(&right[4..]), true),
        (Picture::New(&[]), true),
        (Picture::Same, false),
        (Picture::Failed("out of ink".into()), true),
    ] {
        let why = picture.check(size, held).expect_err("not shown");
        assert!(why.starts_with("picture: "), "{why}");
    }
    let why = Picture::Failed("out of ink".into()).check(size, true);
    assert!(why.unwrap_err().contains("out of ink"));
}

// ---------------------------------------------------------------------------
// Input
// ---------------------------------------------------------------------------

/// What one frame sees
#[derive(Debug, Default, PartialEq)]
struct Seen {
    keys: Vec<Key>,
    click: Option<(f32, f32)>,
    steps: f32,
}

/// Runs frames until nothing waits, and one more
fn frames(queue: &mut InputQueue, input: &mut InputState) -> Vec<Seen> {
    let mut all = Vec::new();
    loop {
        let last = queue.is_empty();
        queue.feed(input);
        let at = input.mouse_position();
        all.push(Seen {
            keys: [Key::Down, Key::Enter, Key::A]
                .into_iter()
                .filter(|k| input.is_key_just_pressed(*k))
                .collect(),
            click: input
                .is_mouse_just_pressed(MouseButton::Left)
                .then_some((at.x(), at.y())),
            steps: input.mouse_scroll(),
        });
        input.begin_frame();
        if last {
            return all;
        }
        assert!(all.len() < 10_000, "the queue never empties");
    }
}

fn key(k: Key) -> Seen {
    Seen {
        keys: vec![k],
        ..Seen::default()
    }
}

#[test]
fn presses_of_one_frame_arrive_one_by_one_in_order() {
    let (mut q, mut input) = (InputQueue::new(), InputState::new());
    // two keys, the same key twice, and a key with a click, all before the next frame
    q.key(Key::Down, true, false);
    q.key(Key::Enter, true, false);
    q.key(Key::Enter, false, false);
    q.key(Key::Enter, true, false);
    q.pointer(3.0, 4.0);
    q.button(MouseButton::Left, true);
    let seen = frames(&mut q, &mut input);
    let click = Seen {
        click: Some((3.0, 4.0)),
        ..Seen::default()
    };
    assert_eq!(
        seen,
        [
            key(Key::Down),
            key(Key::Enter),
            key(Key::Enter),
            click,
            Seen::default()
        ]
    );
}

#[test]
fn a_press_hits_where_the_pointer_was() {
    let (mut q, mut input) = (InputQueue::new(), InputState::new());
    q.pointer(10.0, 10.0);
    q.pointer(20.0, 21.0);
    q.button(MouseButton::Left, true);
    q.pointer(90.0, 91.0);
    q.button(MouseButton::Left, false);
    q.feed(&mut input);
    assert!(input.is_mouse_just_pressed(MouseButton::Left));
    let (at, by) = (input.mouse_position(), input.mouse_delta());
    assert_eq!((at.x(), at.y()), (20.0, 21.0));
    assert_eq!((by.x(), by.y()), (20.0, 21.0), "the frame's whole movement");
    input.begin_frame();
    q.feed(&mut input);
    let at = input.mouse_position();
    assert_eq!((at.x(), at.y()), (90.0, 91.0));
    assert!(!input.is_mouse_down(MouseButton::Left));
    assert!(q.is_empty());
}

#[test]
fn a_held_key_does_not_delay_another() {
    let (mut q, mut input) = (InputQueue::new(), InputState::new());
    q.key(Key::Down, true, false);
    for _ in 0..50 {
        q.key(Key::Down, true, true);
    }
    q.key(Key::Enter, true, false);
    q.feed(&mut input);
    assert!(input.is_key_just_pressed(Key::Down));
    input.begin_frame();
    q.feed(&mut input);
    assert!(input.is_key_just_pressed(Key::Enter), "in the next frame");
    assert!(input.is_key_down(Key::Down), "still held");
    assert!(q.is_empty());
}

#[test]
fn small_wheel_movements_sum_to_steps() {
    for (each, count) in [(1.0, 600), (7.5, 80), (-7.5, 80), (59.0, 11), (250.0, 4)] {
        let (mut q, mut input) = (InputQueue::new(), InputState::new());
        for _ in 0..count {
            q.wheel_pixels(each);
        }
        let seen = frames(&mut q, &mut input);
        assert!(seen.iter().all(|s| s.steps.abs() <= 1.0), "one a frame");
        let steps: f64 = seen.iter().map(|s| f64::from(s.steps)).sum();
        let wanted = (each * f64::from(count) / WHEEL_STEP).trunc();
        assert!(wanted != 0.0);
        assert_eq!(steps, wanted, "{count} times {each}");
    }
}

#[test]
fn a_wheel_that_turns_back_starts_anew() {
    let (mut q, mut input) = (InputQueue::new(), InputState::new());
    q.wheel_pixels(59.0);
    q.wheel_pixels(-59.0);
    assert!(q.is_empty());
    q.wheel_pixels(-1.0);
    let steps: Vec<f32> = frames(&mut q, &mut input).iter().map(|s| s.steps).collect();
    assert_eq!(steps, [-1.0, 0.0]);
}

#[test]
fn a_wheel_event_in_lines_is_one_step_and_sideways_is_none() {
    let (mut q, mut input) = (InputQueue::new(), InputState::new());
    for lines in [1.0, 0.1, 3.0, -0.5] {
        q.wheel_lines(lines);
    }
    q.wheel_lines(0.0);
    for _ in 0..100 {
        q.wheel_pixels(0.0);
    }
    let steps: Vec<f32> = frames(&mut q, &mut input).iter().map(|s| s.steps).collect();
    assert_eq!(steps, [1.0, 1.0, 1.0, -1.0, 0.0]);
    // a step in lines drops the pixels summed before it
    q.wheel_pixels(59.0);
    q.wheel_lines(1.0);
    q.wheel_pixels(1.0);
    let steps: Vec<f32> = frames(&mut q, &mut input).iter().map(|s| s.steps).collect();
    assert_eq!(steps, [1.0, 0.0]);
}

#[test]
fn losing_the_focus_lets_everything_go() {
    let (mut q, mut input) = (InputQueue::new(), InputState::new());
    q.key(Key::Down, true, false);
    q.key(Key::A, true, false);
    q.button(MouseButton::Left, true);
    q.wheel_pixels(59.0);
    q.release_all();
    let seen = frames(&mut q, &mut input);
    assert_eq!(seen.len(), 5, "three presses, the releases, nothing");
    assert!(!input.is_key_down(Key::Down) && !input.is_key_down(Key::A));
    assert!(!input.is_mouse_down(MouseButton::Left));
    q.wheel_pixels(1.0);
    assert!(q.is_empty(), "the wheel's sum is gone too");
}

// ---------------------------------------------------------------------------
// Formats and the copy pass
// ---------------------------------------------------------------------------

#[cfg(feature = "gpu")]
mod gpu {
    use super::{layout, shown, H, LARGE, SMALL, W};
    use alice_game_engine::picture_window::{choose_formats, Picture, PictureCopy, Placement};
    use wgpu::TextureFormat::{
        self, Bgra8Unorm, Bgra8UnormSrgb, Rgb10a2Unorm, Rgba16Float, Rgba8Unorm, Rgba8UnormSrgb,
    };

    #[test]
    fn a_program_without_a_picture_keeps_its_format() {
        // the surface's format as version 0.9.0 took it: the first with sRGB, else the first
        for (offered, taken) in [
            (vec![Bgra8UnormSrgb, Bgra8Unorm], Bgra8UnormSrgb),
            (
                vec![Bgra8Unorm, Bgra8UnormSrgb, Rgba16Float],
                Bgra8UnormSrgb,
            ),
            (
                vec![Rgba16Float, Rgba8Unorm, Rgba8UnormSrgb],
                Rgba8UnormSrgb,
            ),
            (vec![Rgba8Unorm, Bgra8Unorm], Rgba8Unorm),
            (vec![Rgba16Float], Rgba16Float),
        ] {
            for can_view in [false, true] {
                assert_eq!(
                    choose_formats(&offered, can_view, false),
                    Ok((taken, taken)),
                    "{offered:?}"
                );
            }
        }
        assert!(choose_formats(&[], true, false).is_err());
    }

    #[test]
    fn a_picture_is_never_written_through_an_encoding() {
        for (offered, can_view, chosen) in [
            // written through the twin where the device can
            (
                vec![Bgra8Unorm, Bgra8UnormSrgb],
                true,
                (Bgra8UnormSrgb, Bgra8Unorm),
            ),
            (vec![Rgba8UnormSrgb], true, (Rgba8UnormSrgb, Rgba8Unorm)),
            // elsewhere the surface itself is without it
            (
                vec![Bgra8UnormSrgb, Bgra8Unorm],
                false,
                (Bgra8Unorm, Bgra8Unorm),
            ),
            (
                vec![Rgba16Float, Rgba8Unorm],
                true,
                (Rgba8Unorm, Rgba8Unorm),
            ),
            (
                vec![Rgb10a2Unorm, Bgra8Unorm],
                false,
                (Bgra8Unorm, Bgra8Unorm),
            ),
        ] {
            assert_eq!(
                choose_formats(&offered, can_view, true),
                Ok(chosen),
                "{offered:?} {can_view}"
            );
        }
        for offered in [vec![Bgra8UnormSrgb], vec![Rgba16Float], vec![]] {
            assert!(choose_formats(&offered, false, true).is_err());
        }
    }

    /// Every value in each colour, three alphas
    fn picture(turn: u32) -> Vec<u8> {
        let mut rgba = Vec::new();
        for i in 0..W * H {
            let i = i + turn;
            rgba.push((i % 256) as u8);
            rgba.push((i * 7 % 256) as u8);
            rgba.push(255 - (i % 256) as u8);
            rgba.push([0, 128, 255][(i % 3) as usize]);
        }
        rgba
    }

    struct Gpu {
        device: wgpu::Device,
        queue: wgpu::Queue,
    }

    impl Gpu {
        fn new() -> Self {
            let instance = wgpu::Instance::default();
            let adapter = pollster::block_on(
                instance.request_adapter(&wgpu::RequestAdapterOptions::default()),
            )
            .expect("adapter");
            let (device, queue) =
                pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                    .expect("device");
            Self { device, queue }
        }

        /// The image of a window of `format`, in the bytes of its memory
        fn show(&self, copy: &PictureCopy, format: TextureFormat, window: (u32, u32)) -> Vec<u8> {
            let (_, through) = choose_formats(&[format], true, true).expect("a format");
            let size = wgpu::Extent3d {
                width: window.0,
                height: window.1,
                depth_or_array_layers: 1,
            };
            let image = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("window"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[through],
                texture_binding_view_dimension: None,
            });
            let view = image.create_view(&wgpu::TextureViewDescriptor {
                format: Some(through),
                ..wgpu::TextureViewDescriptor::default()
            });
            let row = (window.0 * 4).next_multiple_of(256);
            let bytes = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("window bytes"),
                size: u64::from(row * window.1),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            copy.draw(&self.queue, &mut encoder, &view, window);
            encoder.copy_texture_to_buffer(
                image.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &bytes,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(row),
                        rows_per_image: None,
                    },
                },
                size,
            );
            alice_game_engine::gpu_wait::before_host_read(&mut encoder, &bytes);
            self.queue.submit(Some(encoder.finish()));
            let all =
                alice_game_engine::gpu_wait::read_buffer(&self.device, &bytes, <[u8]>::to_vec)
                    .expect("read back");
            all.chunks(row as usize)
                .flat_map(|r| &r[..window.0 as usize * 4])
                .copied()
                .collect()
        }

        fn copy(&self, format: TextureFormat) -> PictureCopy {
            let (_, through) = choose_formats(&[format], true, true).expect("a format");
            PictureCopy::new(&self.device, through, (W, H)).expect("the copy pass")
        }
    }

    /// The bytes of the window's image, laid out without a shader
    fn expected(rgba: &[u8], format: TextureFormat, window: (u32, u32)) -> Vec<u8> {
        let blue_first = matches!(format, Bgra8Unorm | Bgra8UnormSrgb);
        let mut out = Vec::new();
        for y in 0..window.1 {
            for x in 0..window.0 {
                let [r, g, b] = shown(window, x, y).map_or([0; 3], |(px, py)| {
                    let i = ((py * W + px) * 4) as usize;
                    [rgba[i], rgba[i + 1], rgba[i + 2]]
                });
                out.extend(if blue_first {
                    [b, g, r, 255]
                } else {
                    [r, g, b, 255]
                });
            }
        }
        out
    }

    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn every_byte_of_the_picture_reaches_the_window() {
        let gpu = Gpu::new();
        let rgba = picture(0);
        for colour in 0..4 {
            let mut values: Vec<u8> = rgba.iter().skip(colour).step_by(4).copied().collect();
            values.sort_unstable();
            values.dedup();
            assert_eq!(values.len(), if colour == 3 { 3 } else { 256 });
        }
        let (mut compared, mut black) = (0, 0);
        for format in [Rgba8Unorm, Bgra8Unorm, Rgba8UnormSrgb, Bgra8UnormSrgb] {
            let copy = gpu.copy(format);
            copy.upload(&gpu.queue, &rgba).expect("upload");
            for window in LARGE {
                let got = gpu.show(&copy, format, window);
                let wanted = expected(&rgba, format, window);
                assert_eq!(got.len(), wanted.len());
                let differ = got.iter().zip(&wanted).filter(|(a, b)| a != b).count();
                assert_eq!(differ, 0, "{format:?} {window:?} k={:?}", layout(window));
                compared += got.len();
                black += wanted.chunks(4).filter(|p| p[..3] == [0; 3]).count();
            }
        }
        println!("{compared} bytes compared, {black} pixels black");
        assert!(compared > 400_000 && black > 20_000);
    }

    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn one_colour_stays_that_colour_when_shrunk() {
        let gpu = Gpu::new();
        let copy = gpu.copy(Bgra8UnormSrgb);
        let mut inside = 0;
        for colour in [[200, 100, 50, 0], [1, 254, 127, 128]] {
            let rgba = colour.repeat((W * H) as usize);
            copy.upload(&gpu.queue, &rgba).expect("upload");
            for window in SMALL {
                // where the picture lies is held against its formula by a test of its own
                let p = Placement::new((W, H), window);
                let got = gpu.show(&copy, Bgra8UnormSrgb, window);
                for (i, pixel) in got.chunks(4).enumerate() {
                    let (x, y) = (i as u32 % window.0, i as u32 / window.0);
                    let over =
                        (p.x..p.x + p.width).contains(&x) && (p.y..p.y + p.height).contains(&y);
                    let wanted = if over {
                        inside += 1;
                        [colour[2], colour[1], colour[0], 255]
                    } else {
                        [0, 0, 0, 255]
                    };
                    assert_eq!(pixel, wanted, "{window:?} {x},{y}");
                }
            }
        }
        assert!(inside > 1_000, "{inside}");
    }

    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn a_picture_kept_without_an_image_is_shown_later() {
        let gpu = Gpu::new();
        let copy = gpu.copy(Rgba8Unorm);
        let (first, second) = (picture(0), picture(5));
        copy.upload(&gpu.queue, &first).expect("upload");
        let window = LARGE[3];
        let at_first = gpu.show(&copy, Rgba8Unorm, window);
        assert_eq!(at_first, expected(&first, Rgba8Unorm, window));
        // no image for this one, and nothing new for the two frames after it
        copy.upload(&gpu.queue, &second).expect("upload");
        for _ in 0..2 {
            let later = gpu.show(&copy, Rgba8Unorm, window);
            assert_eq!(later, expected(&second, Rgba8Unorm, window));
        }
        assert_ne!(first, second);
    }

    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn what_cannot_be_copied_is_refused() {
        let gpu = Gpu::new();
        for size in [(0, 4), (4, 0), (u32::MAX, 4)] {
            assert!(PictureCopy::new(&gpu.device, Rgba8Unorm, size).is_err());
        }
        assert!(PictureCopy::new(&gpu.device, Rgba8UnormSrgb, (W, H)).is_err());
        let short = &picture(0)[4..];
        assert!(gpu.copy(Rgba8Unorm).upload(&gpu.queue, short).is_err());
        assert!(Picture::New(short).check((W, H), true).is_err());
    }
}
