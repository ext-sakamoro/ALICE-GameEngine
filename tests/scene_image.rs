//! `SceneImageRenderer`: parts, standing sprites, their images and a camera in, RGBA rows out.
//!
//! oracle: a ray caster in f64 that shares nothing with the renderer. It builds a ray through a
//! pixel from the eye, the target and the field of view alone (no matrix), intersects it with
//! the squares, boxes and standing sprites the scene is made of (a sprite stands upright at its
//! position and turns around y towards the eye), takes the nearest opaque hit (a sprite texel
//! with alpha 0 is none) and reads the colour the scene was given there. A pixel is compared
//! only when its centre and its 4 samples (the standard positions of Vulkan, Metal and D3D, each
//! tried 1/64 pixel away on both diagonals: rasterizers snap vertices to 1/256) see the same
//! surface in the same colour, so edges are left out. Colours match within 2 per channel, alpha
//! is 255.
//!
//! The board is 5 x 8 squares seen from 45 degrees above, on a 1280 x 720 image. 423 images are
//! drawn one after another on one device while the numbers of parts (3..=7), sprites (0..=12)
//! and uploaded images (0 at first) change; the counts of what was compared are asserted, so a
//! comparison of nothing fails. A 130 x 70 image has rows that need padding when read back.

#[cfg(feature = "gpu")]
mod gpu {
    use alice_game_engine::hd2d_postfx::Sprite3D;
    use alice_game_engine::math::Vec3;
    use alice_game_engine::scene_image::{
        SceneAdapterKind, SceneCamera, SceneImage, SceneImageError, SceneImageRenderer,
    };
    use alice_game_engine::vrm_render::{ToonParams, ToonPart};
    use std::collections::BTreeSet;

    const CLEAR: [u8; 3] = [24, 28, 36];
    const GROUND: [[u8; 3]; 3] = [[112, 152, 88], [112, 72, 144], [176, 72, 48]];
    const RING: [[u8; 3]; 3] = [[48, 52, 60], [64, 144, 240], [240, 176, 48]];
    const BOX: [u8; 3] = [184, 184, 192];
    const EYE: [f64; 3] = [0.0, 9.899_495, 6.399_495];
    const TARGET: [f64; 3] = [0.0, 0.0, -3.5];
    const FOV: f64 = 32.0;
    const SIZE: f64 = 0.9;
    /// Taller than it is wide, so it hides part of a sprite on the square behind it
    const BOX_HEIGHT: f64 = 1.4;
    const FRAMES: usize = 423;
    /// The standard 4 sample positions, from the pixel's centre
    const SAMPLES: [(f64, f64); 4] = [
        (-0.125, -0.375),
        (0.375, -0.125),
        (-0.375, 0.125),
        (0.125, 0.375),
    ];
    /// What a sample may be off by
    const SNAP: f64 = 1.0 / 64.0;
    /// Where the sprites stand, as (column, row): the first behind the box, and two pairs one
    /// behind the other
    const CELLS: [(i32, i32); 6] = [(2, 3), (0, 0), (4, 7), (2, 4), (4, 6), (3, 1)];
    const BOX_CELL: (i32, i32) = (2, 2);

    fn centre((c, r): (i32, i32)) -> [f64; 3] {
        [f64::from(c - 2), 0.0, f64::from(-r)]
    }

    fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
        [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
    }
    fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }
    fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    }
    fn unit(a: [f64; 3]) -> [f64; 3] {
        let l = dot(a, a).sqrt();
        [a[0] / l, a[1] / l, a[2] / l]
    }

    /// The direction through the image point (`x` right, `y` down, in pixels)
    fn ray(x: f64, y: f64, w: f64, h: f64) -> [f64; 3] {
        let f = unit(sub(TARGET, EYE));
        let r = unit(cross(f, [0.0, 1.0, 0.0]));
        let u = cross(r, f);
        let t = (FOV.to_radians() / 2.0).tan();
        let sx = (2.0 * x / w - 1.0) * t * w / h;
        let sy = (1.0 - 2.0 * y / h) * t;
        [0, 1, 2].map(|k| f[k] + sx * r[k] + sy * u[k])
    }

    /// The image point of a world point, from the same basis
    fn point(p: [f64; 3], w: f64, h: f64) -> (f64, f64) {
        let f = unit(sub(TARGET, EYE));
        let r = unit(cross(f, [0.0, 1.0, 0.0]));
        let u = cross(r, f);
        let d = sub(p, EYE);
        let t = (FOV.to_radians() / 2.0).tan() * dot(d, f);
        (
            (dot(d, r) / (t * w / h) + 1.0) * w / 2.0,
            (1.0 - dot(d, u) / t) * h / 2.0,
        )
    }

    /// A 32 x 32 image: rows top first. A figure has a different colour in every texel (so a
    /// flipped or shifted image is seen) and transparent corners; a bar is opaque only in rows
    /// 14..=17, columns 1..=30
    fn figure(n: usize) -> Vec<[u8; 4]> {
        let mut out = Vec::with_capacity(1024);
        for row in 0..32_i32 {
            for col in 0..32_i32 {
                let (dx, dy) = (2 * col - 31, 2 * row - 31);
                let a = if dx * dx + dy * dy <= 1000 { 255 } else { 0 };
                out.push([
                    u8::try_from(6 * col + 30).unwrap(),
                    u8::try_from(6 * row + 30).unwrap(),
                    u8::try_from(40 * (n % 6)).unwrap(),
                    a,
                ]);
            }
        }
        out
    }
    fn bar(filled: usize) -> Vec<[u8; 4]> {
        let mut out = vec![[0, 0, 0, 0]; 1024];
        for row in 14..=17 {
            for col in 1..=30 {
                let fill = (15..=16).contains(&row) && col >= 2 && col < 2 + filled;
                out[row * 32 + col] = if fill {
                    [88, 208, 96, 255]
                } else {
                    [16, 16, 16, 255]
                };
            }
        }
        out
    }

    /// One image's worth of scene: which squares carry which colour, the box and the sprites
    struct Board {
        ground: [[usize; 5]; 8],
        ring: [[usize; 5]; 8],
        /// (position of the centre, texels)
        sprites: Vec<([f64; 3], Vec<[u8; 4]>)>,
    }

    fn board(k: usize) -> Board {
        let pieces = k % 7;
        let mut ground = [[0; 5]; 8];
        let mut ring = [[0; 5]; 8];
        if k % 5 != 0 {
            for (r, row) in ground.iter_mut().enumerate() {
                for (c, g) in row.iter_mut().enumerate() {
                    *g = (r * 2 + c + k) % 3;
                }
            }
        }
        let mut sprites = Vec::new();
        for (i, &cell) in CELLS.iter().enumerate().take(pieces) {
            ring[usize::try_from(cell.1).unwrap()][usize::try_from(cell.0).unwrap()] = 1 + i % 2;
            let [x, _, z] = centre(cell);
            sprites.push(([x, 0.45, z], figure(i + k / 60)));
            sprites.push(([x, 1.0, z], bar((i * 5 + k) % 29)));
        }
        Board {
            ground,
            ring,
            sprites,
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
    enum Seen {
        Clear,
        Ground(i32, i32),
        Ring(i32, i32),
        /// the face: 0 top, 1 the z side, 2 the x side
        Box(u8),
        Sprite(usize),
    }

    /// What the image point shows: the nearest opaque surface, its colour, and whether a sprite
    /// lies behind it
    fn cast(b: &Board, x: f64, y: f64, w: f64, h: f64) -> (Seen, [u8; 3], bool) {
        let d = ray(x, y, w, h);
        let mut hits: Vec<(f64, Seen, [u8; 3])> = Vec::new();
        let at = |t: f64| [0, 1, 2].map(|k| EYE[k] + t * d[k]);
        let t = -EYE[1] / d[1];
        if t > 0.0 {
            let p = at(t);
            let (c, r) = ((p[0] + 2.5).floor(), (0.5 - p[2]).floor());
            if (0.0..5.0).contains(&c) && (0.0..8.0).contains(&r) {
                #[allow(clippy::cast_possible_truncation)]
                let (c, r) = (c as i32, r as i32);
                let m = centre((c, r));
                let inner = (p[0] - m[0]).abs().max((p[2] - m[2]).abs()) < 0.4;
                let (uc, ur) = (usize::try_from(c).unwrap(), usize::try_from(r).unwrap());
                hits.push(if inner {
                    (t, Seen::Ground(c, r), GROUND[b.ground[ur][uc]])
                } else {
                    (t, Seen::Ring(c, r), RING[b.ring[ur][uc]])
                });
            }
        }
        let m = centre(BOX_CELL);
        let t = (BOX_HEIGHT - EYE[1]) / d[1];
        let p = at(t);
        if t > 0.0 && (p[0] - m[0]).abs() < 0.4 && (p[2] - m[2]).abs() < 0.4 {
            hits.push((t, Seen::Box(0), BOX));
        }
        for (face, axis, other) in [(1_u8, 2_usize, 0_usize), (2, 0, 2)] {
            for side in [-0.4, 0.4] {
                let t = (m[axis] + side - EYE[axis]) / d[axis];
                let p = at(t);
                if t > 0.0 && (0.0..BOX_HEIGHT).contains(&p[1]) && (p[other] - m[other]).abs() < 0.4
                {
                    hits.push((t, Seen::Box(face), BOX));
                }
            }
        }
        for (i, (c, texels)) in b.sprites.iter().enumerate() {
            let n = unit([EYE[0] - c[0], 0.0, EYE[2] - c[2]]);
            let right = [n[2], 0.0, -n[0]];
            let t = dot(sub(*c, EYE), n) / dot(d, n);
            let p = sub(at(t), *c);
            let (u, v) = (dot(p, right) / SIZE + 0.5, 0.5 - p[1] / SIZE);
            if t > 0.0 && (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v) {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let texel = (v * 32.0) as usize * 32 + (u * 32.0) as usize;
                let [r, g, b, a] = texels[texel];
                if a == 255 {
                    hits.push((t, Seen::Sprite(i), [r, g, b]));
                }
            }
        }
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        let behind = hits.iter().skip(1).any(|h| matches!(h.1, Seen::Sprite(..)));
        hits.first()
            .map_or((Seen::Clear, CLEAR, false), |h| (h.1, h.2, behind))
    }

    /// How many pixels were compared, by what they show
    #[derive(Default, Debug)]
    struct Counts {
        compared: usize,
        clear: usize,
        ground: usize,
        ring: usize,
        box_faces: BTreeSet<u8>,
        figure: usize,
        bar: usize,
        /// the box or another sprite is in front of a sprite
        box_over_sprite: usize,
        sprite_over_sprite: usize,
    }

    /// Compares every `step`-th pixel both ways (offset by `k` so the images differ in which)
    fn compare(img: &SceneImage, b: &Board, k: usize, step: usize, n: &mut Counts) {
        let (w, h) = (img.width as usize, img.height as usize);
        assert_eq!(img.rgba.len(), w * h * 4, "image {k}: bytes");
        let (fw, fh) = (f64::from(img.width), f64::from(img.height));
        for row in ((k * 7) % step..h).step_by(step) {
            for col in ((k * 5) % step..w).step_by(step) {
                #[allow(clippy::cast_precision_loss)]
                let (x, y) = (col as f64 + 0.5, row as f64 + 0.5);
                let (seen, want, behind) = cast(b, x, y, fw, fh);
                let same = SAMPLES.iter().all(|(dx, dy)| {
                    [(-SNAP, -SNAP), (SNAP, -SNAP), (-SNAP, SNAP), (SNAP, SNAP)]
                        .iter()
                        .all(|(ex, ey)| {
                            let at = cast(b, x + dx + ex, y + dy + ey, fw, fh);
                            (at.0, at.1) == (seen, want)
                        })
                });
                if !same {
                    continue;
                }
                let i = (row * w + col) * 4;
                let got = &img.rgba[i..i + 4];
                assert!(
                    (0..3).all(|c| got[c].abs_diff(want[c]) <= 2) && got[3] == 255,
                    "image {k} pixel ({col}, {row}): got {got:?}, want {want:?} ({seen:?})"
                );
                n.compared += 1;
                match seen {
                    Seen::Clear => n.clear += 1,
                    Seen::Ground(..) => n.ground += 1,
                    Seen::Ring(..) => n.ring += 1,
                    Seen::Box(f) => {
                        n.box_faces.insert(f);
                        n.box_over_sprite += usize::from(behind);
                    }
                    Seen::Sprite(s) => {
                        if s % 2 == 0 {
                            n.figure += 1;
                        } else {
                            n.bar += 1;
                        }
                        n.sprite_over_sprite += usize::from(behind);
                    }
                }
            }
        }
    }

    /// Triangles of one colour
    #[derive(Default)]
    struct Mesh {
        positions: Vec<[f32; 3]>,
        normals: Vec<[f32; 3]>,
        indices: Vec<u32>,
    }

    impl Mesh {
        #[allow(clippy::cast_possible_truncation)]
        fn quad(&mut self, c: [[f64; 3]; 4], normal: [f32; 3]) {
            let base = u32::try_from(self.positions.len()).unwrap();
            for p in c {
                self.positions.push(p.map(|x| x as f32));
                self.normals.push(normal);
            }
            self.indices
                .extend([0, 1, 2, 2, 1, 3].map(|i: u32| base + i));
        }
        fn floor(&mut self, x: [f64; 2], z: [f64; 2], y: f64) {
            self.quad(
                [
                    [x[0], y, z[1]],
                    [x[1], y, z[1]],
                    [x[0], y, z[0]],
                    [x[1], y, z[0]],
                ],
                [0.0, 1.0, 0.0],
            );
        }
    }

    /// The meshes of a board, one per colour in use
    fn meshes(b: &Board) -> Vec<([u8; 3], Mesh)> {
        let mut ground: [Mesh; 3] = Default::default();
        let mut ring: [Mesh; 3] = Default::default();
        for r in 0..8_i32 {
            for c in 0..5_i32 {
                let [x, _, z] = centre((c, r));
                let (ur, uc) = (usize::try_from(r).unwrap(), usize::try_from(c).unwrap());
                ground[b.ground[ur][uc]].floor([x - 0.4, x + 0.4], [z - 0.4, z + 0.4], 0.0);
                let m = &mut ring[b.ring[ur][uc]];
                m.floor([x - 0.5, x + 0.5], [z + 0.4, z + 0.5], 0.0);
                m.floor([x - 0.5, x + 0.5], [z - 0.5, z - 0.4], 0.0);
                m.floor([x - 0.5, x - 0.4], [z - 0.4, z + 0.4], 0.0);
                m.floor([x + 0.4, x + 0.5], [z - 0.4, z + 0.4], 0.0);
            }
        }
        let mut cube = Mesh::default();
        let [x, _, z] = centre(BOX_CELL);
        cube.floor([x - 0.4, x + 0.4], [z - 0.4, z + 0.4], BOX_HEIGHT);
        for s in [-0.4, 0.4] {
            #[allow(clippy::cast_possible_truncation)]
            let n = (s / 0.4) as f32;
            cube.quad(
                [
                    [x - 0.4, 0.0, z + s],
                    [x + 0.4, 0.0, z + s],
                    [x - 0.4, BOX_HEIGHT, z + s],
                    [x + 0.4, BOX_HEIGHT, z + s],
                ],
                [0.0, 0.0, n],
            );
            cube.quad(
                [
                    [x + s, 0.0, z - 0.4],
                    [x + s, 0.0, z + 0.4],
                    [x + s, BOX_HEIGHT, z - 0.4],
                    [x + s, BOX_HEIGHT, z + 0.4],
                ],
                [n, 0.0, 0.0],
            );
        }
        GROUND
            .into_iter()
            .zip(ground)
            .chain(RING.into_iter().zip(ring))
            .chain([(BOX, cube)])
            .filter(|(_, m)| !m.indices.is_empty())
            .collect()
    }

    fn rgba([r, g, b]: [u8; 3]) -> [f32; 4] {
        [
            f32::from(r) / 255.0,
            f32::from(g) / 255.0,
            f32::from(b) / 255.0,
            1.0,
        ]
    }

    /// The parts of the meshes. The shade colour is the base colour, and the light comes from
    /// the side, so faces that are lit and faces that are not must show the same colour
    fn parts(meshes: &[([u8; 3], Mesh)]) -> Vec<ToonPart<'_>> {
        meshes
            .iter()
            .map(|(c, m)| ToonPart {
                positions: &m.positions,
                normals: &m.normals,
                indices: &m.indices,
                params: ToonParams {
                    // not used: the camera's matrix is
                    view_proj: [0.0; 16],
                    base_color: rgba(*c),
                    shade_color: rgba(*c),
                    light_dir: [1.0, 0.0, -1.0],
                    shading_shift: 0.0,
                    shading_toony: 1.0,
                    clear: [1.0; 4],
                },
                paint: None,
                outline: None,
                surface: None,
            })
            .collect()
    }

    #[allow(clippy::cast_possible_truncation)]
    fn vec3(p: [f64; 3]) -> Vec3 {
        Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32)
    }

    #[allow(clippy::cast_possible_truncation)]
    fn camera() -> SceneCamera {
        SceneCamera {
            eye: vec3(EYE),
            target: vec3(TARGET),
            fov_y: FOV.to_radians() as f32,
            near: 1.0,
            far: 40.0,
        }
    }

    /// Uploads what is new, keeps what was uploaded, and draws the board
    struct Screen {
        renderer: SceneImageRenderer,
        uploaded: Vec<(Vec<[u8; 4]>, u32)>,
    }

    impl Screen {
        fn new(w: u32, h: u32) -> Self {
            Self {
                renderer: SceneImageRenderer::new(w, h).expect("a renderer"),
                uploaded: Vec::new(),
            }
        }

        /// The image, and the numbers of parts and sprites it has
        fn draw(&mut self, b: &Board) -> (SceneImage, usize, usize) {
            let mut sprites = Vec::new();
            for (c, texels) in &b.sprites {
                let known = self.uploaded.iter().find(|(t, _)| t == texels);
                let id = if let Some((_, id)) = known {
                    *id
                } else {
                    let id = self
                        .renderer
                        .add_image(32, 32, &texels.concat())
                        .expect("an image");
                    self.uploaded.push((texels.clone(), id));
                    id
                };
                #[allow(clippy::cast_possible_truncation)]
                sprites.push(Sprite3D::new(vec3(*c), SIZE as f32, id));
            }
            let meshes = meshes(b);
            let parts = parts(&meshes);
            let img = self
                .renderer
                .draw(&camera(), rgba(CLEAR), &parts, &sprites)
                .expect("an image, and no device error");
            (img, parts.len(), sprites.len())
        }
    }

    /// The ray caster's own camera, against image points worked out by hand from the basis
    /// (eye 14 from the target at 45 degrees, half height tan 16 degrees)
    #[test]
    fn the_expected_camera() {
        for (p, x, y) in [
            ([0.0, 0.0, 0.0], 640.0, 629.6),
            ([-2.5, 0.0, 0.5], 359.0, 677.9),
            ([2.5, 0.0, -7.5], 826.5, 149.0),
        ] {
            let got = point(p, 1280.0, 720.0);
            assert!(
                (got.0 - x).abs() < 0.06 && (got.1 - y).abs() < 0.06,
                "{p:?}: {got:?}"
            );
            let d = ray(got.0, got.1, 1280.0, 720.0);
            let t = -EYE[1] / d[1];
            for k in [0, 2] {
                assert!((EYE[k] + t * d[k] - p[k]).abs() < 1e-9, "{p:?} back");
            }
        }
    }

    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn images_one_after_another_on_one_device() {
        let mut screen = Screen::new(1280, 720);
        let mut n = Counts::default();
        let (mut part_counts, mut sprite_counts) = (BTreeSet::new(), BTreeSet::new());
        for k in 0..FRAMES {
            let b = board(k);
            if k == 0 {
                assert!(b.sprites.is_empty(), "the first image has no sprite image");
            }
            let (img, p, s) = screen.draw(&b);
            assert_eq!((img.width, img.height), (1280, 720));
            part_counts.insert(p);
            sprite_counts.insert(s);
            // every pixel of 3 images that have all the sprites, a sparse grid of the others
            compare(&img, &b, k, if k % 140 == 6 { 1 } else { 16 }, &mut n);
        }
        println!(
            "scene_image: {FRAMES} images, 0 device errors, {} uploaded, parts {part_counts:?}, sprites \
             {sprite_counts:?}, {n:?}",
            screen.uploaded.len()
        );
        assert_eq!(part_counts, BTreeSet::from([3, 4, 5, 6, 7]));
        assert_eq!(sprite_counts, BTreeSet::from([0, 2, 4, 6, 8, 10, 12]));
        assert_eq!(n.box_faces, BTreeSet::from([0, 1]), "the faces seen");
        for (what, count) in [
            ("clear", n.clear),
            ("ground", n.ground),
            ("ring", n.ring),
            ("figure", n.figure),
            ("bar", n.bar),
            ("box in front of a sprite", n.box_over_sprite),
            ("sprite in front of a sprite", n.sprite_over_sprite),
        ] {
            assert!(count > 1000, "{what}: {count} pixels compared");
        }
    }

    /// The software drivers are known by name: Mesa's gives "llvmpipe", Google's "SwiftShader",
    /// Windows' "Microsoft Basic Render Driver"
    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn the_adapter_says_if_it_is_software() {
        let screen = Screen::new(130, 70);
        let adapter = screen.renderer.adapter();
        println!("scene_image: adapter {adapter:?}");
        assert!(!adapter.name.is_empty());
        let known = ["llvmpipe", "SwiftShader", "Microsoft Basic Render"];
        let software = known.iter().any(|n| adapter.name.contains(n));
        assert_eq!(
            adapter.kind == SceneAdapterKind::Software,
            software,
            "{adapter:?}"
        );
    }

    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn rows_that_need_padding() {
        let mut screen = Screen::new(130, 70);
        let mut n = Counts::default();
        let b = board(4);
        let (img, _, _) = screen.draw(&b);
        compare(&img, &b, 0, 1, &mut n);
        assert!(n.compared > 4000 && n.ground > 100, "{n:?}");
    }

    /// With 4 samples a pixel on an edge mixes the colours on both sides of it, so it has none of
    /// the colours of the scene; with 1 sample no pixel would
    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn edges_mix_two_colours() {
        let (img, _, sprites) = Screen::new(1280, 720).draw(&board(0));
        assert_eq!(sprites, 0);
        let scene: Vec<[u8; 3]> = GROUND.into_iter().chain(RING).chain([BOX, CLEAR]).collect();
        let mixed = img
            .rgba
            .chunks_exact(4)
            .filter(|p| {
                !scene
                    .iter()
                    .any(|c| (0..3).all(|k| p[k].abs_diff(c[k]) <= 2))
            })
            .count();
        println!("scene_image: {mixed} mixed pixels");
        assert!(mixed > 1000, "{mixed} mixed pixels");
    }

    /// The comparison itself refuses an image of another board
    #[test]
    #[ignore = "needs a working GPU adapter"]
    #[should_panic(expected = "want")]
    fn another_board_is_refused() {
        let (img, _, _) = Screen::new(1280, 720).draw(&board(4));
        compare(&img, &board(5), 0, 1, &mut Counts::default());
    }

    #[test]
    #[ignore = "needs a working GPU adapter"]
    fn refused_input_leaves_the_renderer_usable() {
        assert!(matches!(
            SceneImageRenderer::new(0, 70),
            Err(SceneImageError::Render(_))
        ));
        let mut screen = Screen::new(130, 70);
        let r = &mut screen.renderer;
        assert!(matches!(
            r.add_image(32, 32, &[0; 4]),
            Err(SceneImageError::Sprite(_))
        ));
        let b = board(0);
        let m = meshes(&b);
        let p = parts(&m);
        let good = camera();
        let bad = [
            SceneCamera {
                eye: Vec3::new(f32::NAN, 1.0, 1.0),
                ..good
            },
            SceneCamera {
                target: good.eye,
                ..good
            },
            // straight down: no up direction
            SceneCamera {
                target: Vec3::new(0.0, 0.0, 6.399_495),
                ..good
            },
            SceneCamera { fov_y: 0.0, ..good },
            SceneCamera {
                fov_y: std::f32::consts::PI,
                ..good
            },
            SceneCamera { near: 0.0, ..good },
            SceneCamera { far: 1.0, ..good },
            SceneCamera {
                far: f32::INFINITY,
                ..good
            },
        ];
        for (i, c) in bad.iter().enumerate() {
            let got = r.draw(c, [0.0; 4], &p, &[]);
            assert!(
                matches!(got, Err(SceneImageError::BadCamera(_))),
                "camera {i}: {got:?}"
            );
        }
        assert!(matches!(
            r.draw(&good, [0.0; 4], &[], &[]),
            Err(SceneImageError::Render(_))
        ));
        // an image that was never added: the 3D pass has run by then, and the next draw is whole
        assert!(matches!(
            r.draw(
                &good,
                [0.0; 4],
                &p,
                &[Sprite3D::new(Vec3::new(0.0, 0.5, 0.0), 0.9, 0)]
            ),
            Err(SceneImageError::Sprite(_))
        ));
        let mut n = Counts::default();
        let (img, _, _) = screen.draw(&board(4));
        compare(&img, &board(4), 0, 1, &mut n);
        assert!(n.compared > 4000, "{n:?}");
    }
}
