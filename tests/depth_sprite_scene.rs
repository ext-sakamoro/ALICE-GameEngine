//! Sprites drawn into a kept 3D scene, against a CPU rasteriser of the same scene.
//!
//! oracle: each scene is a few textured triangles (an opaque wall or floor drawn by
//! `ToonRenderer`, sprites drawn by `DepthSpriteRenderer` from `billboard_corners`) seen by a
//! perspective camera on a 64 x 64 image. The CPU projects every triangle with the same
//! `view_proj`, finds the nearest opaque surface at each sample point (a cutout sprite texel
//! with alpha below 0.5 is no surface), then lays the blend sprites over it in the renderer's
//! order (`depth_sprite_order`), each only where it is nearer than that opaque surface. A pixel
//! is compared only when 5 points of it (the centre and 4 offsets of 0.3 pixel) agree on what
//! is seen, so the edges, where rasterisation rules decide, are left out; each scene requires a
//! number of compared pixels of every kind it is about (the sprite, the part the 3D scene hides,
//! the clear colour), so an empty comparison fails. Colours match within 2 per channel.
//!
//! Scenes: a sprite in front of a wall, one behind it with its top above the wall, one cut by
//! the floor, the first scene at 4 samples, a decal (bias 0) and a billboard (bias 1) seen from
//! an oblique camera, a decal seen from behind its plane with a 2 x 1 texture (left texel red
//! and opaque, right blue with alpha 64, which the cutout drops), two blend sprites that cross,
//! and a sprite renderer of 1 sample given a 4-sample scene (refused).

#[cfg(feature = "gpu")]
mod gpu {
    use alice_game_engine::hd2d_postfx::{Sprite3D, SpriteMode};
    use alice_game_engine::math::{Color, Vec3};
    use alice_game_engine::sprite_render::{
        billboard_corners, depth_sprite_order, DepthSpriteError, DepthSpriteRenderer, SpriteAtlas,
    };
    use alice_game_engine::vrm_render::{
        AlphaMode, Surface, ToonParams, ToonPart, ToonRenderer, ToonTexture, UvTransform,
    };

    const W: usize = 64;
    const CLEAR: [f32; 4] = [0.0, 1.0, 0.0, 1.0];
    const WALL: [u8; 4] = [255, 0, 128, 255];
    const FLOOR: [u8; 4] = [0, 128, 255, 255];
    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE_LOW: [u8; 4] = [0, 0, 255, 64];

    type M = [f32; 16];

    fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
        [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
    }
    fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    }
    fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }
    fn norm(a: [f32; 3]) -> [f32; 3] {
        let l = dot(a, a).sqrt();
        [a[0] / l, a[1] / l, a[2] / l]
    }

    /// Column-major `perspective (fov 60 degrees, aspect 1, depth 0..1) * look_at`
    fn view_proj(eye: [f32; 3], at: [f32; 3]) -> M {
        let f = norm(sub(at, eye));
        let s = norm(cross(f, [0.0, 1.0, 0.0]));
        let u = cross(s, f);
        // view: rows s, u, -f
        let view = [
            s[0],
            u[0],
            -f[0],
            0.0,
            s[1],
            u[1],
            -f[1],
            0.0,
            s[2],
            u[2],
            -f[2],
            0.0,
            -dot(s, eye),
            -dot(u, eye),
            dot(f, eye),
            1.0,
        ];
        let (near, far) = (0.1f32, 100.0f32);
        let t = 1.0 / (30.0f32.to_radians()).tan();
        let r = far / (near - far);
        let proj = [
            t,
            0.0,
            0.0,
            0.0,
            0.0,
            t,
            0.0,
            0.0,
            0.0,
            0.0,
            r,
            -1.0,
            0.0,
            0.0,
            r * near,
            0.0,
        ];
        let mut out = [0.0f32; 16];
        for c in 0..4 {
            for row in 0..4 {
                out[c * 4 + row] = (0..4).map(|k| proj[k * 4 + row] * view[c * 4 + k]).sum();
            }
        }
        out
    }

    /// (screen x, screen y, ndc z, 1 / w) of a world point
    fn project(m: &M, p: [f32; 3]) -> [f32; 4] {
        let clip: Vec<f32> = (0..4)
            .map(|row| m[row] * p[0] + m[4 + row] * p[1] + m[8 + row] * p[2] + m[12 + row])
            .collect();
        let iw = 1.0 / clip[3];
        let (x, y) = (clip[0] * iw, clip[1] * iw);
        [
            (x + 1.0) * 0.5 * W as f32,
            (1.0 - y) * 0.5 * W as f32,
            clip[2] * iw,
            iw,
        ]
    }

    /// A textured triangle of the scene
    #[derive(Clone)]
    struct Tri {
        p: [[f32; 3]; 3],
        uv: [[f32; 2]; 3],
        /// texture width x height and its texels (rows top first)
        tex: (usize, usize, Vec<[u8; 4]>),
        tint: [f32; 4],
        /// 0: opaque 3D, 1: cutout sprite, 2: blend sprite
        kind: u8,
        /// the sprite's draw position among the blend sprites
        order: usize,
        id: usize,
    }

    /// (depth, texel colour, texel index) where `t` covers the screen point, if it does
    fn hit(m: &M, t: &Tri, x: f32, y: f32) -> Option<(f32, [f32; 4], usize)> {
        let s: Vec<[f32; 4]> = t.p.iter().map(|&p| project(m, p)).collect();
        let area =
            (s[1][0] - s[0][0]) * (s[2][1] - s[0][1]) - (s[2][0] - s[0][0]) * (s[1][1] - s[0][1]);
        if area.abs() < 1e-9 {
            return None;
        }
        let e =
            |a: &[f32; 4], b: &[f32; 4]| (b[0] - a[0]) * (y - a[1]) - (x - a[0]) * (b[1] - a[1]);
        let w0 = e(&s[1], &s[2]) / area;
        let w1 = e(&s[2], &s[0]) / area;
        let w2 = e(&s[0], &s[1]) / area;
        if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
            return None;
        }
        let z = w0 * s[0][2] + w1 * s[1][2] + w2 * s[2][2];
        let iw = w0 * s[0][3] + w1 * s[1][3] + w2 * s[2][3];
        let u = (w0 * t.uv[0][0] * s[0][3] + w1 * t.uv[1][0] * s[1][3] + w2 * t.uv[2][0] * s[2][3])
            / iw;
        let v = (w0 * t.uv[0][1] * s[0][3] + w1 * t.uv[1][1] * s[1][3] + w2 * t.uv[2][1] * s[2][3])
            / iw;
        let (tw, th, texels) = &t.tex;
        let tx = ((u * *tw as f32).floor() as usize).min(tw - 1);
        let ty = ((v * *th as f32).floor() as usize).min(th - 1);
        let i = ty * tw + tx;
        let c = texels[i];
        let col = [
            f32::from(c[0]) / 255.0 * t.tint[0],
            f32::from(c[1]) / 255.0 * t.tint[1],
            f32::from(c[2]) / 255.0 * t.tint[2],
            f32::from(c[3]) / 255.0 * t.tint[3],
        ];
        Some((z, col, i))
    }

    /// The expected colour at a screen point and a key of what was seen there
    fn shade(m: &M, tris: &[Tri], x: f32, y: f32) -> ([f32; 4], Vec<(usize, usize)>) {
        let mut best: Option<(f32, [f32; 4], usize, usize)> = None;
        for t in tris.iter().filter(|t| t.kind < 2) {
            if let Some((z, c, i)) = hit(m, t, x, y) {
                if t.kind == 1 && c[3] < 0.5 {
                    continue;
                }
                if best.is_none_or(|b| z < b.0) {
                    best = Some((z, c, t.id, i));
                }
            }
        }
        let (depth, mut col, mut key) = match best {
            Some((z, c, id, i)) => {
                // cutout sprites blend with alpha too (alpha >= 0.5 over the clear colour)
                let a = c[3];
                (
                    z,
                    [
                        c[0] * a + CLEAR[0] * (1.0 - a),
                        c[1] * a + CLEAR[1] * (1.0 - a),
                        c[2] * a + CLEAR[2] * (1.0 - a),
                        1.0,
                    ],
                    vec![(id, i)],
                )
            }
            None => (1.0, CLEAR, vec![(usize::MAX, 0)]),
        };
        let mut blends: Vec<&Tri> = tris.iter().filter(|t| t.kind == 2).collect();
        blends.sort_by_key(|t| t.order);
        for t in blends {
            if let Some((z, c, i)) = hit(m, t, x, y) {
                if z < depth {
                    let a = c[3];
                    for k in 0..3 {
                        col[k] = c[k] * a + col[k] * (1.0 - a);
                    }
                    key.push((t.id, i));
                }
            }
        }
        (col, key)
    }

    fn quad(
        c: [[f32; 3]; 4],
        tex: (usize, usize, Vec<[u8; 4]>),
        tint: [f32; 4],
        kind: u8,
        id: usize,
        order: usize,
    ) -> [Tri; 2] {
        // corner order (-,-), (+,-), (-,+), (+,+); u 0 at -x, v 0 at +y
        let uv = [[0.0, 1.0], [1.0, 1.0], [0.0, 0.0], [1.0, 0.0]];
        let t = |a: usize, b: usize, d: usize| Tri {
            p: [c[a], c[b], c[d]],
            uv: [uv[a], uv[b], uv[d]],
            tex: tex.clone(),
            tint,
            kind,
            order,
            id,
        };
        [t(0, 1, 2), t(2, 1, 3)]
    }

    fn device() -> (wgpu::Device, wgpu::Queue) {
        let instance = wgpu::Instance::default();
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .expect("a GPU");
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .expect("a device")
    }

    /// An opaque, one-colour 3D surface of `positions` (two triangles 0 1 2 / 2 1 3)
    struct Plane {
        positions: [[f32; 3]; 4],
        normal: [f32; 3],
        color: [u8; 4],
    }

    const WALL_PLANE: Plane = Plane {
        positions: [
            [-1.5, 0.0, 0.0],
            [1.5, 0.0, 0.0],
            [-1.5, 1.2, 0.0],
            [1.5, 1.2, 0.0],
        ],
        normal: [0.0, 0.0, 1.0],
        color: WALL,
    };
    const FLOOR_PLANE: Plane = Plane {
        positions: [
            [-3.0, 0.0, 3.0],
            [3.0, 0.0, 3.0],
            [-3.0, 0.0, -3.0],
            [3.0, 0.0, -3.0],
        ],
        normal: [0.0, 1.0, 0.0],
        color: FLOOR,
    };
    const IDX: [u32; 6] = [0, 1, 2, 2, 1, 3];
    const UVS: [[f32; 2]; 4] = [[0.5, 0.5]; 4];

    struct Scene {
        eye: [f32; 3],
        at: [f32; 3],
        planes: Vec<&'static Plane>,
        sprites: Vec<Sprite3D>,
        /// texture per sprite texture_id: (w, h, texels)
        atlases: Vec<(usize, usize, Vec<[u8; 4]>)>,
    }

    fn sprite(
        pos: [f32; 3],
        size: f32,
        tex: u32,
        bias: f32,
        mode: SpriteMode,
        alpha: f32,
    ) -> Sprite3D {
        let mut s = Sprite3D::new(Vec3::new(pos[0], pos[1], pos[2]), size, tex).with_mode(mode);
        s.billboard_bias = bias;
        s.tint = Color::new(1.0, 1.0, 1.0, alpha);
        s
    }

    fn cpu_tris(sc: &Scene) -> Vec<Tri> {
        let mut out = Vec::new();
        for (k, p) in sc.planes.iter().enumerate() {
            out.extend(quad(
                p.positions,
                (1, 1, vec![p.color]),
                [1.0; 4],
                0,
                1000 + k,
                0,
            ));
        }
        let order = depth_sprite_order(&sc.sprites, sc.eye);
        for (pos, &(i, blend)) in order.iter().enumerate() {
            let s = &sc.sprites[i];
            let c = billboard_corners(s, sc.eye).expect("corners");
            let t = s.tint;
            out.extend(quad(
                c,
                sc.atlases[s.texture_id as usize].clone(),
                [t.r, t.g, t.b, t.a],
                if blend { 2 } else { 1 },
                i,
                pos,
            ));
        }
        out
    }

    /// Renders the scene on the GPU with `samples`, reads it back (rows top first)
    fn gpu_image(dev: &(wgpu::Device, wgpu::Queue), sc: &Scene, samples: u32) -> Vec<u8> {
        let (device, queue) = dev;
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let mut r = ToonRenderer::with_device(device.clone(), queue.clone(), format, 64, 64)
            .expect("renderer");
        r.set_samples(samples).expect("samples");
        let sr = DepthSpriteRenderer::new(device.clone(), queue.clone(), format, samples)
            .expect("sprites");
        let vp = view_proj(sc.eye, sc.at);
        let colors: Vec<[u8; 4]> = sc.planes.iter().map(|p| p.color).collect();
        let normals: Vec<[[f32; 3]; 4]> = sc.planes.iter().map(|p| [p.normal; 4]).collect();
        let parts: Vec<ToonPart<'_>> = sc
            .planes
            .iter()
            .enumerate()
            .map(|(k, p)| ToonPart {
                positions: &p.positions,
                normals: &normals[k],
                indices: &IDX,
                params: ToonParams {
                    view_proj: vp,
                    base_color: [1.0; 4],
                    shade_color: [1.0; 4],
                    light_dir: p.normal,
                    shading_shift: 0.0,
                    shading_toony: 1.0,
                    clear: CLEAR,
                },
                paint: None,
                outline: None,
                surface: Some(Surface {
                    uvs: &UVS,
                    base: Some(ToonTexture {
                        width: 1,
                        height: 1,
                        rgba: &colors[k],
                        key: None,
                    }),
                    shade: None,
                    transform: UvTransform::IDENTITY,
                    alpha: AlphaMode::Opaque,
                }),
            })
            .collect();
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 64,
                height: 64,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[], texture_binding_view_dimension: None,});
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let kept = r
            .draw_parts_terms_keep_depth_into(&parts, &[], CLEAR, &view)
            .expect("3D pass");
        let bytes: Vec<Vec<u8>> = sc.atlases.iter().map(|(_, _, t)| t.concat()).collect();
        let atlases: Vec<SpriteAtlas> = sc
            .atlases
            .iter()
            .zip(&bytes)
            .map(|((w, h, _), b)| sr.atlas(*w as u32, *h as u32, b).expect("atlas"))
            .collect();
        let refs: Vec<&SpriteAtlas> = atlases.iter().collect();
        sr.draw(&kept, vp, sc.eye, &sc.sprites, &refs, &view)
            .expect("sprite pass");
        read_back(device, queue, &target)
    }

    fn read_back(device: &wgpu::Device, queue: &wgpu::Queue, target: &wgpu::Texture) -> Vec<u8> {
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 256 * 64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: target,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(64),
                },
            },
            wgpu::Extent3d {
                width: 64,
                height: 64,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(enc.finish()));
        let slice = buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| tx.send(r).expect("send"));
        device.poll(wgpu::PollType::Wait).expect("poll");
        rx.recv().expect("map callback").expect("map");
        let data = slice.get_mapped_range().to_vec();
        data
    }

    /// Compares the GPU image with the CPU scene; returns the number of compared pixels whose
    /// key holds each of `ids` (in order), after asserting every compared pixel matches
    fn compare(img: &[u8], sc: &Scene, ids: &[usize]) -> Vec<usize> {
        let m = view_proj(sc.eye, sc.at);
        let tris = cpu_tris(sc);
        let mut counts = vec![0usize; ids.len()];
        let mut compared = 0;
        for row in 0..W {
            for col in 0..W {
                let (cx, cy) = (col as f32 + 0.5, row as f32 + 0.5);
                let (want, key) = shade(&m, &tris, cx, cy);
                let agree = [(-0.3, -0.3), (0.3, -0.3), (-0.3, 0.3), (0.3, 0.3)]
                    .iter()
                    .all(|(dx, dy)| shade(&m, &tris, cx + dx, cy + dy).1 == key);
                if !agree {
                    continue;
                }
                compared += 1;
                let i = (row * W + col) * 4;
                let got = &img[i..i + 4];
                for k in 0..3 {
                    let w = (want[k] * 255.0).round() as i32;
                    assert!(
                        (i32::from(got[k]) - w).abs() <= 2,
                        "pixel ({col}, {row}) channel {k}: got {got:?}, want {want:?} (seen {key:?})"
                    );
                }
                for (n, id) in ids.iter().enumerate() {
                    if key.iter().any(|(k, _)| k == id) {
                        counts[n] += 1;
                    }
                }
            }
        }
        assert!(compared > 1000, "only {compared} pixels compared");
        counts
    }

    fn solid(c: [u8; 4]) -> (usize, usize, Vec<[u8; 4]>) {
        (1, 1, vec![c])
    }

    const CLEAR_ID: usize = usize::MAX;

    fn front_scene() -> Scene {
        Scene {
            eye: [0.0, 1.0, 5.0],
            at: [0.0, 0.8, 0.0],
            planes: vec![&WALL_PLANE],
            sprites: vec![sprite([0.0, 0.6, 1.0], 0.8, 0, 1.0, SpriteMode::Unlit, 1.0)],
            atlases: vec![solid(RED)],
        }
    }

    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn sprite_in_front_of_the_wall() {
        let d = device();
        let sc = front_scene();
        let n = compare(&gpu_image(&d, &sc, 1), &sc, &[0, 1000, CLEAR_ID]);
        assert!(
            n.iter().all(|&c| c > 50),
            "sprite / wall / clear pixels {n:?}"
        );
    }

    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn sprite_in_front_of_the_wall_at_4_samples() {
        let d = device();
        let sc = front_scene();
        let n = compare(&gpu_image(&d, &sc, 4), &sc, &[0, 1000, CLEAR_ID]);
        assert!(
            n.iter().all(|&c| c > 50),
            "sprite / wall / clear pixels {n:?}"
        );
    }

    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn sprite_behind_the_wall_shows_only_above_it() {
        let d = device();
        let sc = Scene {
            eye: [0.0, 1.0, 5.0],
            at: [0.0, 0.8, 0.0],
            planes: vec![&WALL_PLANE],
            sprites: vec![sprite(
                [0.0, 1.2, -1.0],
                1.6,
                0,
                1.0,
                SpriteMode::Unlit,
                1.0,
            )],
            atlases: vec![solid(RED)],
        };
        let img = gpu_image(&d, &sc, 1);
        let n = compare(&img, &sc, &[0, 1000]);
        assert!(n[0] > 30 && n[1] > 200, "sprite / wall pixels {n:?}");
        // the part of the sprite the wall hides: covered by the sprite on screen, wall seen
        let m = view_proj(sc.eye, sc.at);
        let quad_only = cpu_tris(&sc)
            .into_iter()
            .filter(|t| t.id == 0)
            .collect::<Vec<_>>();
        let hidden = (0..W * W)
            .filter(|i| {
                let (x, y) = ((i % W) as f32 + 0.5, (i / W) as f32 + 0.5);
                quad_only.iter().any(|t| hit(&m, t, x, y).is_some())
                    && img[i * 4..i * 4 + 4] == WALL
            })
            .count();
        assert!(hidden > 30, "hidden sprite pixels {hidden}");
    }

    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn sprite_cut_by_the_floor() {
        let d = device();
        let sc = Scene {
            eye: [0.0, 1.5, 4.0],
            at: [0.0, 0.0, 0.0],
            planes: vec![&FLOOR_PLANE],
            sprites: vec![sprite([0.0, 0.0, 0.0], 1.2, 0, 1.0, SpriteMode::Unlit, 1.0)],
            atlases: vec![solid(RED)],
        };
        let n = compare(&gpu_image(&d, &sc, 1), &sc, &[0, 1000, CLEAR_ID]);
        assert!(
            n[0] > 30 && n[1] > 200 && n[2] > 50,
            "sprite / floor / clear pixels {n:?}"
        );
    }

    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn bias_turns_the_quad() {
        let d = device();
        for bias in [0.0, 0.25, 1.0] {
            let sc = Scene {
                eye: [3.0, 1.0, 3.0],
                at: [0.0, 1.0, 0.0],
                planes: vec![],
                sprites: vec![sprite(
                    [0.0, 1.0, 0.0],
                    1.2,
                    0,
                    bias,
                    SpriteMode::Unlit,
                    1.0,
                )],
                atlases: vec![solid(RED)],
            };
            let n = compare(&gpu_image_or_clear(&d, &sc), &sc, &[0, CLEAR_ID]);
            assert!(
                n[0] > 30 && n[1] > 500,
                "bias {bias}: sprite / clear pixels {n:?}"
            );
        }
    }

    /// Like `gpu_image`, but with no 3D part (the 3D pass needs one): a tiny wall far behind
    fn gpu_image_or_clear(d: &(wgpu::Device, wgpu::Queue), sc: &Scene) -> Vec<u8> {
        gpu_image(
            d,
            &Scene {
                planes: vec![&SPECK],
                ..clone_scene(sc)
            },
            1,
        )
    }

    const SPECK: Plane = Plane {
        positions: [
            [50.0, 50.0, -60.0],
            [50.001, 50.0, -60.0],
            [50.0, 50.001, -60.0],
            [50.001, 50.001, -60.0],
        ],
        normal: [0.0, 0.0, 1.0],
        color: WALL,
    };

    fn clone_scene(sc: &Scene) -> Scene {
        Scene {
            eye: sc.eye,
            at: sc.at,
            planes: sc.planes.clone(),
            sprites: sc.sprites.clone(),
            atlases: sc.atlases.clone(),
        }
    }

    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn decal_seen_from_behind_keeps_texture_sides_and_cuts_low_alpha() {
        let d = device();
        let sc = Scene {
            eye: [0.3, 1.0, -4.0],
            at: [0.0, 1.0, 0.0],
            planes: vec![],
            sprites: vec![sprite([0.0, 1.0, 0.0], 1.6, 0, 0.0, SpriteMode::Unlit, 1.0)],
            atlases: vec![(2, 1, vec![RED, BLUE_LOW])],
        };
        let img = gpu_image_or_clear(&d, &sc);
        let n = compare(&img, &sc, &[0, CLEAR_ID]);
        assert!(n[0] > 100 && n[1] > 500, "sprite / clear pixels {n:?}");
        // the right texel (alpha 64) is dropped: no pixel shows blue
        assert!(
            img.chunks_exact(4).all(|p| p[2] < 8),
            "a blue pixel came through the cutout"
        );
    }

    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn crossing_blend_sprites_both_show_where_they_overlap() {
        let d = device();
        let sc = Scene {
            eye: [2.0, 1.0, 4.0],
            at: [0.0, 1.0, 0.0],
            planes: vec![&WALL_PLANE],
            sprites: vec![
                sprite([0.0, 1.5, 1.0], 1.2, 0, 0.0, SpriteMode::Unlit, 0.5),
                sprite([0.0, 1.5, 1.0], 1.2, 1, 1.0, SpriteMode::Unlit, 0.5),
            ],
            atlases: vec![solid(RED), solid([0, 0, 255, 255])],
        };
        let img = gpu_image(&d, &sc, 1);
        let m = view_proj(sc.eye, sc.at);
        let tris = cpu_tris(&sc);
        let n = compare(&img, &sc, &[0, 1]);
        assert!(n[0] > 50 && n[1] > 50, "sprite pixels {n:?}");
        // pixels where both sprites are laid and the later one is behind the earlier one: a
        // depth-writing blend pipeline would drop the later sprite there
        let order = depth_sprite_order(&sc.sprites, sc.eye);
        let (first, second) = (order[0].0, order[1].0);
        let behind = (0..W * W)
            .filter(|i| {
                let (x, y) = ((i % W) as f32 + 0.5, (i / W) as f32 + 0.5);
                let z = |id: usize| {
                    tris.iter()
                        .filter(|t| t.id == id)
                        .find_map(|t| hit(&m, t, x, y))
                        .map(|h| h.0)
                };
                matches!((z(first), z(second)), (Some(a), Some(b)) if b > a + 1e-4)
                    && shade(&m, &tris, x, y).1.len() == 3
            })
            .count();
        assert!(
            behind > 20,
            "overlap pixels with the later sprite behind: {behind}"
        );
    }

    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn faded_sprite_behind_a_cutout_sprite_stays_hidden_by_it() {
        // the blend pass runs after every cutout: only the cutout's depth keeps the faded
        // sprite out of the pixels the nearer opaque sprite covers
        let d = device();
        let sc = Scene {
            eye: [0.0, 1.0, 5.0],
            at: [0.0, 0.8, 0.0],
            planes: vec![&WALL_PLANE],
            sprites: vec![
                sprite([0.0, 0.6, 1.5], 0.8, 0, 1.0, SpriteMode::Unlit, 1.0),
                sprite([0.2, 0.6, 0.5], 1.2, 1, 1.0, SpriteMode::Unlit, 0.5),
            ],
            atlases: vec![solid(RED), solid([0, 0, 255, 255])],
        };
        let img = gpu_image(&d, &sc, 1);
        let n = compare(&img, &sc, &[0, 1]);
        assert!(n[0] > 50 && n[1] > 50, "cutout / faded pixels {n:?}");
        // pixels both sprites cover, the cutout nearer: compare() requires them pure red
        let m = view_proj(sc.eye, sc.at);
        let tris = cpu_tris(&sc);
        let covered = (0..W * W)
            .filter(|i| {
                let (x, y) = ((i % W) as f32 + 0.5, (i / W) as f32 + 0.5);
                let z = |id: usize| {
                    tris.iter()
                        .filter(|t| t.id == id)
                        .find_map(|t| hit(&m, t, x, y))
                        .map(|h| h.0)
                };
                matches!((z(0), z(1)), (Some(a), Some(b)) if b > a + 1e-4)
            })
            .count();
        assert!(
            covered > 100,
            "pixels with the faded sprite behind the cutout: {covered}"
        );
    }

    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn sample_count_mismatch_is_refused() {
        let (device, queue) = device();
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let mut r = ToonRenderer::with_device(device.clone(), queue.clone(), format, 64, 64)
            .expect("renderer");
        r.set_samples(4).expect("samples");
        let sr =
            DepthSpriteRenderer::new(device.clone(), queue.clone(), format, 1).expect("sprites");
        let normals = [WALL_PLANE.normal; 4];
        let color = WALL;
        let part = ToonPart {
            positions: &WALL_PLANE.positions,
            normals: &normals,
            indices: &IDX,
            params: ToonParams {
                view_proj: view_proj([0.0, 1.0, 5.0], [0.0, 0.8, 0.0]),
                base_color: [1.0; 4],
                shade_color: [1.0; 4],
                light_dir: [0.0, 0.0, 1.0],
                shading_shift: 0.0,
                shading_toony: 1.0,
                clear: CLEAR,
            },
            paint: None,
            outline: None,
            surface: Some(Surface {
                uvs: &UVS,
                base: Some(ToonTexture {
                    width: 1,
                    height: 1,
                    rgba: &color,
                    key: None,
                }),
                shade: None,
                transform: UvTransform::IDENTITY,
                alpha: AlphaMode::Opaque,
            }),
        };
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 64,
                height: 64,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[], texture_binding_view_dimension: None,});
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let kept = r
            .draw_parts_terms_keep_depth_into(&[part], &[], CLEAR, &view)
            .expect("3D pass");
        let atlas = sr.atlas(1, 1, &RED).expect("atlas");
        let s = [sprite([0.0, 0.6, 1.0], 0.8, 0, 1.0, SpriteMode::Unlit, 1.0)];
        let got = sr.draw(
            &kept,
            part.params.view_proj,
            [0.0, 1.0, 5.0],
            &s,
            &[&atlas],
            &view,
        );
        assert!(matches!(
            got,
            Err(DepthSpriteError::SampleCountMismatch {
                renderer: 1,
                scene: 4
            })
        ));
    }
}
