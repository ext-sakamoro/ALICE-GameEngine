//! `ui_canvas` against answers computed another way: the blend from the definition as an exact
//! inequality, the shapes from a test on every pixel, the stripes from the distance in f64.
#![cfg(feature = "ui")]

use alice_game_engine::ui_canvas::{
    CanvasError, ImageView, PixelRect, Rgba, UiCanvas, MAX_CANVAS_SIDE,
};

const W: u32 = 48;
const H: u32 = 36;
const BACK: Rgba = [18, 15, 24, 255];

/// Inside, across each edge, across a corner, outside on each side, empty, and at the limits.
const RECTS: [(i32, i32, u32, u32); 20] = [
    (5, 4, 20, 13),
    (0, 0, W, H),
    (-3, 6, 10, 8),
    (40, 6, 20, 8),
    (6, -5, 9, 12),
    (6, 30, 9, 12),
    (-4, -4, 12, 11),
    (41, 29, 30, 30),
    (-20, 3, 20, 9),
    (48, 3, 9, 9),
    (3, -9, 9, 9),
    (3, 36, 9, 9),
    (7, 7, 0, 5),
    (7, 7, 5, 0),
    (9, 8, 1, 1),
    (-10, -10, 200, 200),
    (i32::MIN, i32::MIN, u32::MAX, u32::MAX),
    (i32::MAX, i32::MAX, u32::MAX, u32::MAX),
    (i32::MIN, 5, u32::MAX, 3),
    (10, 5, u32::MAX, 3),
];

/// `c` is `s` over `d`: each channel is the nearest step to the exact fraction, a half up.
fn is_over(c: Rgba, s: Rgba, d: Rgba) -> bool {
    let v = |p: Rgba| p.map(i64::from);
    let (c, s, d) = (v(c), v(s), v(d));
    // alpha = s.a/255 + d.a/255 (1 - s.a/255), over 255²
    let through = 255 - s[3];
    let whole = s[3] * 255 + d[3] * through;
    if whole == 0 {
        return c == [0; 4];
    }
    let near =
        |step: i64, n: i64, one: i64| (2 * step - 1) * one <= 2 * n && 2 * n < (2 * step + 1) * one;
    near(c[3], whole, 255)
        && (0..3).all(|i| near(c[i], s[i] * s[3] * 255 + d[i] * d[3] * through, whole))
}

/// Every pixel of `canvas`: `colour(x, y)` over the background where it is `Some`, else untouched.
fn check(
    name: &str,
    canvas: &UiCanvas,
    back: Rgba,
    colour: impl Fn(i64, i64) -> Option<Rgba>,
) -> usize {
    let mut painted = 0;
    for y in 0..canvas.height() {
        for x in 0..canvas.width() {
            let got = canvas.pixel(x, y).unwrap();
            if let Some(s) = colour(i64::from(x), i64::from(y)) {
                painted += 1;
                assert!(
                    is_over(got, s, back),
                    "{name} ({x},{y}): {got:?} is not {s:?} over {back:?}"
                );
            } else {
                assert_eq!(got, back, "{name} ({x},{y}) is outside the shape");
            }
        }
    }
    painted
}

fn inside(r: PixelRect, x: i64, y: i64) -> Option<(i64, i64)> {
    let (c, k) = (x - i64::from(r.x), y - i64::from(r.y));
    (c >= 0 && k >= 0 && c < i64::from(r.width) && k < i64::from(r.height)).then_some((c, k))
}

#[test]
fn a_blend_is_the_nearest_step_to_the_over_operator() {
    let colours = [[0, 255, 7], [255, 0, 128], [90, 91, 92], [1, 254, 200]];
    let mut compared = 0u32;
    for s in colours {
        for d in colours {
            // the alpha of the image runs along x, that of the canvas along y: every pair once
            let bytes = |c: [u8; 3], along_x: bool| -> Vec<u8> {
                (0..=255u8)
                    .flat_map(|y| (0..=255u8).map(move |x| if along_x { x } else { y }))
                    .flat_map(|a| [c[0], c[1], c[2], a])
                    .collect()
            };
            let (top, under) = (bytes(s, true), bytes(d, false));
            let mut c = UiCanvas::from_rgba(256, 256, under).unwrap();
            c.image(ImageView::new(256, 256, &top).unwrap(), 0, 0, 1, false);
            for y in 0..256u32 {
                for x in 0..256u32 {
                    let (sa, da) = (u8::try_from(x).unwrap(), u8::try_from(y).unwrap());
                    let (s, d) = ([s[0], s[1], s[2], sa], [d[0], d[1], d[2], da]);
                    let got = c.pixel(x, y).unwrap();
                    assert!(is_over(got, s, d), "{s:?} over {d:?} gave {got:?}");
                    compared += 1;
                }
            }
        }
    }
    assert_eq!(compared, 16 * 65536);
}

#[test]
fn a_fill_covers_its_rectangle_and_nothing_else() {
    let mut painted = 0;
    for (x, y, w, h) in RECTS {
        for colour in [[200, 100, 50, 255], [26, 21, 34, 240], [255, 196, 92, 1]] {
            let r = PixelRect::new(x, y, w, h);
            let mut c = UiCanvas::new(W, H, BACK).unwrap();
            c.fill(r, colour);
            painted += check(&format!("{r:?}"), &c, BACK, |x, y| {
                inside(r, x, y).map(|_| colour)
            });
        }
    }
    assert!(painted > 3000, "{painted}");
}

#[test]
fn a_border_is_the_outer_pixels_each_blended_once() {
    let mut painted = 0;
    for (x, y, w, h) in RECTS {
        for t in [0, 1, 2, 3, 6, 7, 10, 40, u32::MAX] {
            for colour in [[109, 90, 67, 255], [255, 196, 92, 128]] {
                let r = PixelRect::new(x, y, w, h);
                let mut c = UiCanvas::new(W, H, BACK).unwrap();
                c.border(r, t, colour);
                painted += check(&format!("{r:?} t{t}"), &c, BACK, |x, y| {
                    let (c, k) = inside(r, x, y)?;
                    let to_edge = c
                        .min(k)
                        .min(i64::from(r.width) - 1 - c)
                        .min(i64::from(r.height) - 1 - k);
                    (to_edge < i64::from(t)).then_some(colour)
                });
            }
        }
    }
    assert!(painted > 10000, "{painted}");
}

#[test]
fn a_pixel_has_the_colour_of_the_stripe_its_centre_lies_in() {
    let (a, b) = ([141, 44, 34, 255], [74, 26, 28, 160]);
    let mut seen = [0usize; 2];
    for (x, y, w, h) in RECTS
        .into_iter()
        .filter(|r| r.0 > i32::MIN && r.1 > i32::MIN)
    {
        for stripe in [1u32, 2, 3, 4, 5, 9, 100] {
            let r = PixelRect::new(x, y, w, h);
            let mut c = UiCanvas::new(W, H, BACK).unwrap();
            c.stripes(r, stripe, a, b);
            let which = |c: i64, k: i64| {
                #[allow(clippy::cast_precision_loss)]
                let across =
                    ((c as f64 + 0.5) + (k as f64 + 0.5)) * std::f64::consts::FRAC_1_SQRT_2;
                let at = across / f64::from(stripe);
                assert!(
                    (at - at.round()).abs() > 1e-9 || at.round() == 0.0,
                    "too near an edge for f64"
                );
                usize::from(at.floor() % 2.0 != 0.0)
            };
            check(&format!("{r:?} stripe {stripe}"), &c, BACK, |x, y| {
                inside(r, x, y).map(|(c, k)| [a, b][which(c, k)])
            });
            for y in 0..i64::from(H) {
                for x in 0..i64::from(W) {
                    if let Some((c, k)) = inside(r, x, y) {
                        seen[which(c, k)] += 1;
                    }
                }
            }
        }
    }
    assert!(seen[0] > 1000 && seen[1] > 1000, "{seen:?}");
}

#[test]
fn stripes_far_from_their_corner_and_of_no_width() {
    let (a, b) = ([255, 0, 0, 255], [0, 0, 255, 255]);
    // the corner 2³¹ pixels away: the stripe index against its definition in whole numbers
    let r = PixelRect::new(i32::MIN, i32::MIN, u32::MAX, u32::MAX);
    let mut c = UiCanvas::new(W, H, BACK).unwrap();
    c.stripes(r, 4, a, b);
    for y in 0..H {
        for x in 0..W {
            let n = i128::from(x) + i128::from(y) + (1i128 << 32) + 1;
            // the only i with 32 i² <= n² < 32 (i + 1)²
            #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
            let guess = (n as f64 / 32f64.sqrt()) as i128;
            let i = (guess - 2..=guess + 2)
                .find(|i| 32 * i * i <= n * n && n * n < 32 * (i + 1) * (i + 1))
                .unwrap();
            assert_eq!(
                c.pixel(x, y),
                Some(if i % 2 == 0 { a } else { b }),
                "({x},{y})"
            );
        }
    }
    let mut c = UiCanvas::new(W, H, BACK).unwrap();
    c.stripes(PixelRect::new(0, 0, W, H), 0, a, b);
    assert_eq!(c, UiCanvas::new(W, H, BACK).unwrap());
}

#[test]
fn an_image_is_placed_scaled_mirrored_and_cut_at_the_edges() {
    // 5 x 3, every pixel its own colour, some see-through
    let pixel = |c: i64, k: i64| -> Rgba {
        let n = u8::try_from(k * 5 + c).unwrap();
        [n * 16, 255 - n * 7, n, if n % 4 == 1 { 90 } else { 255 }]
    };
    let bytes: Vec<u8> = (0..15).flat_map(|i| pixel(i % 5, i / 5)).collect();
    let view = ImageView::new(5, 3, &bytes).unwrap();
    assert_eq!((view.width(), view.height()), (5, 3));
    let mut painted = 0;
    for (x, y) in [
        (4, 5),
        (-2, 3),
        (45, 3),
        (3, -2),
        (3, 34),
        (-9, -5),
        (60, 60),
        (i32::MIN, 0),
        (i32::MAX, i32::MAX),
    ] {
        for scale in [0u32, 1, 2, 3, 7] {
            for mirrored in [false, true] {
                let mut c = UiCanvas::new(W, H, BACK).unwrap();
                c.image(view, x, y, scale, mirrored);
                painted += check(
                    &format!("({x},{y}) x{scale} {mirrored}"),
                    &c,
                    BACK,
                    |px, py| {
                        if scale == 0 {
                            return None;
                        }
                        let col = (px - i64::from(x)).div_euclid(i64::from(scale));
                        let row = (py - i64::from(y)).div_euclid(i64::from(scale));
                        ((0..5).contains(&col) && (0..3).contains(&row))
                            .then(|| pixel(if mirrored { 4 - col } else { col }, row))
                    },
                );
            }
        }
    }
    assert!(painted > 2000, "{painted}");
    // a scale past u32 covers the canvas with the first pixel
    let mut c = UiCanvas::new(W, H, BACK).unwrap();
    c.image(view, 0, 0, u32::MAX, false);
    assert_eq!(
        check("huge scale", &c, BACK, |_, _| Some(pixel(0, 0))),
        (W * H) as usize
    );
}

#[test]
fn a_layer_painted_apart_lies_over_a_scene() {
    let scene: Vec<u8> = (0..W * H)
        .flat_map(|i| [(i % 251) as u8, (i % 13) as u8 * 19, (i / W) as u8 * 7, 255])
        .collect();
    let mut layer = UiCanvas::new(W, H, [0; 4]).unwrap();
    let r = PixelRect::new(6, 6, 30, 20);
    layer.border(r, 3, [109, 90, 67, 200]);
    layer.fill(PixelRect::new(9, 9, 24, 14), [26, 21, 34, 240]);
    assert_eq!(layer.pixel(0, 0), Some([0; 4]));
    // one colour on a clear canvas keeps its own bytes
    assert_eq!(layer.pixel(6, 6), Some([109, 90, 67, 200]));
    let mut c = UiCanvas::from_rgba(W, H, scene.clone()).unwrap();
    c.image(layer.view(), 0, 0, 1, false);
    let mut direct = UiCanvas::from_rgba(W, H, scene).unwrap();
    direct.border(r, 3, [109, 90, 67, 200]);
    direct.fill(PixelRect::new(9, 9, 24, 14), [26, 21, 34, 240]);
    assert_eq!(c, direct);
    assert_eq!(c.rgba().len(), (W * H * 4) as usize);
}

#[test]
fn bad_sizes_are_refused() {
    let new = |w, h| UiCanvas::new(w, h, BACK).map(|c| (c.width(), c.height()));
    assert_eq!(new(0, 5), Err(CanvasError::Empty));
    assert_eq!(new(5, 0), Err(CanvasError::Empty));
    assert_eq!(new(MAX_CANVAS_SIDE, 1), Ok((MAX_CANVAS_SIDE, 1)));
    assert_eq!(new(MAX_CANVAS_SIDE + 1, 1), Err(CanvasError::TooLarge));
    assert_eq!(new(1, MAX_CANVAS_SIDE + 1), Err(CanvasError::TooLarge));
    assert_eq!(new(u32::MAX, u32::MAX), Err(CanvasError::TooLarge));
    let wrong = CanvasError::Length {
        expected: 24,
        found: 23,
    };
    assert_eq!(UiCanvas::from_rgba(3, 2, vec![0; 23]), Err(wrong));
    assert_eq!(ImageView::new(3, 2, &[0; 23]), Err(wrong));
    assert!(ImageView::new(3, 2, &[0; 25]).is_err());
    assert_eq!(ImageView::new(0, 2, &[]), Err(CanvasError::Empty));
    assert_eq!(ImageView::new(2, 0, &[]), Err(CanvasError::Empty));
    assert!(ImageView::new(u32::MAX, u32::MAX, &[]).is_err());
    let c = UiCanvas::new(3, 2, BACK).unwrap();
    assert_eq!(
        (c.pixel(2, 1), c.pixel(3, 1), c.pixel(2, 2)),
        (Some(BACK), None, None)
    );
}

#[test]
fn a_scaled_side_past_u32_still_covers_the_canvas() {
    // 3 * 0x8000_0000 = 2^32 + 2^31: cut to 32 bits it would still be wide, but 2 * 0x8000_0000 is 0
    let bytes = [[7, 9, 9, 255], [57, 9, 9, 255], [107, 9, 9, 255]].concat();
    let doubled = bytes[..8].to_vec();
    for (w, h, b) in [
        (3, 1, &bytes),
        (1, 3, &bytes),
        (2, 1, &doubled),
        (1, 2, &doubled),
    ] {
        let mut c = UiCanvas::new(W, H, BACK).unwrap();
        c.image(ImageView::new(w, h, b).unwrap(), -2, -2, 0x8000_0000, false);
        let covered = check(&format!("{w} x {h}"), &c, BACK, |_, _| Some([7, 9, 9, 255]));
        assert_eq!(covered, (W * H) as usize);
    }
}

#[cfg(feature = "font")]
#[test]
fn a_line_whose_bytes_do_not_match_its_size_is_refused() {
    use alice_game_engine::text_atlas::LineImage;
    let line = |width, height, len| LineImage {
        width,
        height,
        rgba: vec![0; len],
        origin: (0, 0),
    };
    let expected = 400;
    for found in [0u64, 399, 401] {
        let l = line(10, 10, usize::try_from(found).unwrap());
        assert_eq!(
            ImageView::try_from(&l),
            Err(CanvasError::Length { expected, found })
        );
    }
    assert_eq!(
        ImageView::try_from(&line(0, 10, 0)),
        Err(CanvasError::Empty)
    );
    assert!(ImageView::try_from(&line(10, 10, 400)).is_ok());
}

#[cfg(feature = "font")]
#[test]
fn a_line_of_text_is_an_image() {
    use alice_game_engine::text_atlas::GlyphAtlas;
    let line = GlyphAtlas::build("かい".chars())
        .unwrap()
        .line_image("かい", 20.0, [255, 246, 228, 255])
        .unwrap();
    let mut c = UiCanvas::new(line.width + 4, line.height + 4, BACK).unwrap();
    c.image(ImageView::try_from(&line).unwrap(), 2, 2, 1, false);
    let mut inked = 0;
    for y in 0..line.height {
        for x in 0..line.width {
            let ink = line.rgba[((y * line.width + x) * 4 + 3) as usize] == 255;
            inked += u32::from(ink);
            let want = if ink { [255, 246, 228, 255] } else { BACK };
            assert_eq!(c.pixel(x + 2, y + 2), Some(want));
        }
    }
    assert!(inked > 50, "{inked}");
}
