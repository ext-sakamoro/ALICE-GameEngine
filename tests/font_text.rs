//! Lines of text from a font file. The expected pixels are worked out here from the shapes the
//! test fonts were drawn from (tests/fonts/), not by calling ALICE-Font or the module.
#![cfg(all(feature = "font", feature = "ui"))]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::many_single_char_names
)]

use alice_game_engine::font_text::{TextError, TextPlan, TextSheet, TextStyle};
use alice_game_engine::ui_canvas::UiCanvas;

const QUAD: &[u8] = include_bytes!("fonts/quad.ttf");
const DOTS: &[u8] = include_bytes!("fonts/dots.ttf");
const BLACK: [u8; 4] = [0, 0, 0, 255];
const WHITE: [u8; 4] = [255; 4];
const W: u32 = 160;
const H: u32 = 80;

type P = [f64; 2];

/// A: a triangle, in em.
fn outline_a() -> Vec<P> {
    vec![[0.02, 0.0], [0.3, 0.7], [0.58, 0.0]]
}

/// O: four parabolas, each cut into 8 chords as ALICE-Font documents.
fn outline_o() -> Vec<P> {
    let arcs = [
        [[0.35, 0.0], [0.66, 0.0], [0.66, 0.35]],
        [[0.66, 0.35], [0.66, 0.7], [0.35, 0.7]],
        [[0.35, 0.7], [0.04, 0.7], [0.04, 0.35]],
        [[0.04, 0.35], [0.04, 0.0], [0.35, 0.0]],
    ];
    let mut out = Vec::new();
    for [a, b, c] in arcs {
        for i in 0..8 {
            let t = f64::from(i) / 8.0;
            let q = |k: usize| (1.0 - t).powi(2) * a[k] + 2.0 * t * (1.0 - t) * b[k] + t * t * c[k];
            out.push([q(0), q(1)]);
        }
    }
    out
}

/// Distance to a convex outline, negative inside.
fn distance(o: &[P], p: P) -> f64 {
    let mut best = f64::MAX;
    let (mut left, mut right) = (false, false);
    for i in 0..o.len() {
        let (a, b) = (o[i], o[(i + 1) % o.len()]);
        let (e, v) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
        let t = ((e[0] * v[0] + e[1] * v[1]) / (e[0] * e[0] + e[1] * e[1])).clamp(0.0, 1.0);
        best = best.min((v[0] - t * e[0]).hypot(v[1] - t * e[1]));
        if e[0] * v[1] - e[1] * v[0] > 0.0 {
            left = true;
        } else {
            right = true;
        }
    }
    if left && right {
        best
    } else {
        -best
    }
}

/// The unrounded value (0 to 255) of a pixel for a glyph whose origin is at column `x`.
fn value(o: &[P], size: f64, grow: f64, x: f64, baseline: f64, col: u32, row: u32) -> f64 {
    let p = [
        (f64::from(col) + 0.5 - x) / size,
        (baseline - f64::from(row) - 0.5) / size,
    ];
    (0.5 + grow - distance(o, p) * size).clamp(0.0, 1.0) * 255.0
}

fn canvas() -> UiCanvas {
    UiCanvas::new(W, H, BLACK).expect("a canvas")
}

fn red(c: &UiCanvas, col: u32, row: u32) -> u8 {
    c.rgba()[((row * W + col) * 4) as usize]
}

fn sheet(
    font: &[u8],
    style: TextStyle,
    text: &str,
) -> (TextSheet, alice_game_engine::font_text::StyleId) {
    let mut plan = TextPlan::new();
    let id = plan.style(style);
    plan.text(id, text);
    (plan.draw(&[font]).expect("drawn"), id)
}

#[test]
fn every_pixel_is_the_exact_coverage() {
    let (mut inked, mut partial) = (0, 0);
    for size in [11, 16, 24, 44, 61] {
        for grow in [0.0, 0.2, 0.4] {
            let style = TextStyle {
                grow,
                spacing: 1.75,
                ..TextStyle::new(0, size)
            };
            let (s, id) = sheet(QUAD, style, "AO ");
            let mut c = canvas();
            let (x, baseline) = (7.3, 60);
            s.paint(&mut c, id, "AO A", x, baseline, WHITE)
                .expect("painted");
            let em = f64::from(size);
            // each glyph starts on the pixel nearest to the pen, the pen itself is not rounded
            let pens = [0.0, 0.6 * em + 1.75, 1.3 * em + 3.5, 1.55 * em + 5.25];
            let at = |i: usize| (x + pens[i] + 0.5).floor();
            let glyphs = [
                (outline_a(), at(0)),
                (outline_o(), at(1)),
                (outline_a(), at(3)),
            ];
            for row in 0..H {
                for col in 0..W {
                    let want = glyphs
                        .iter()
                        .map(|(o, x)| value(o, em, grow, *x, f64::from(baseline), col, row))
                        .fold(0.0, f64::max);
                    let got = red(&c, col, row);
                    // half a step for the rounding, and what single precision outlines can move
                    assert!(
                        (f64::from(got) - want).abs() <= 0.51,
                        "size {size} grow {grow} pixel {col},{row}: {got} for {want}"
                    );
                    inked += u32::from(got > 0);
                    partial += u32::from(got > 0 && got < 255);
                }
            }
        }
    }
    assert!(inked > 5000 && partial > 1000, "{inked} {partial}");
}

/// Columns, rows (up) of the dots of the glyphs of dots.ttf, and their offset in units.
fn dots(ch: char) -> (f64, f64, Vec<(i32, i32)>) {
    let (x, y, rows): (_, _, &[&str]) = match ch {
        'a' => (10.0, 5.0, &["#..#", ".##.", "#..#"]),
        'b' => (31.0, -40.0, &["###", "#.#", "###", "#.."]),
        'c' => (47.0, 24.0, &[".#.", "#.#", ".#."]),
        _ => unreachable!(),
    };
    let mut out = Vec::new();
    for (r, row) in rows.iter().rev().enumerate() {
        for (c, d) in row.chars().enumerate() {
            if d == '#' {
                out.push((c as i32, r as i32));
            }
        }
    }
    (x, y, out)
}

#[test]
fn a_dot_font_puts_each_dot_on_one_pixel() {
    let style = TextStyle {
        grow: 0.2,
        dot_pitch: Some(0.062),
        ..TextStyle::new(0, 16)
    };
    let (s, id) = sheet(DOTS, style, "abc");
    let mut compared = 0;
    for ch in ['a', 'b', 'c'] {
        for x in [20.0, 20.4, 20.5, 20.97] {
            let mut c = canvas();
            s.paint(&mut c, id, &ch.to_string(), x, 40, WHITE)
                .expect("painted");
            let ink: Vec<(i32, i32)> = (0..H)
                .flat_map(|row| (0..W).map(move |col| (col, row)))
                .filter(|(col, row)| red(&c, *col, *row) >= 128)
                .map(|(col, row)| (col as i32, 39 - row as i32))
                .collect();
            let (ox, oy, shape) = dots(ch);
            assert_eq!(ink.len(), shape.len(), "{ch} at {x}: a dot is one pixel");
            let first = |v: &[(i32, i32)]| {
                (
                    v.iter().map(|d| d.0).min().unwrap(),
                    v.iter().map(|d| d.1).min().unwrap(),
                )
            };
            let (left, low) = first(&ink);
            let mut moved: Vec<_> = ink.iter().map(|d| (d.0 - left, d.1 - low)).collect();
            let mut shape = shape;
            moved.sort_unstable();
            shape.sort_unstable();
            assert_eq!(moved, shape, "{ch} at {x}");
            // the movement of the first dot; a dot is 0.008 pixels narrower than a pixel, so over
            // the 8 dots to the middle of the em the limits widen by 0.07
            let start = if x < 20.5 { 20.0 } else { 21.0 };
            let right = f64::from(left) + 0.5 - (start + (ox + 31.0) * 0.016);
            let up = f64::from(low) + 0.5 - (oy + 31.0) * 0.016;
            assert!(right > -0.82 && right <= 0.32, "{ch} moved {right} right");
            assert!(up > -0.32 && up <= 0.82, "{ch} moved {up} up");
            compared += ink.len();
        }
    }
    assert_eq!(compared, 4 * (6 + 9 + 4));
}

/// d: one dot, 0.15 em right of the origin and 0.1 em up. Its dots are 0.992 pixels apart, so
/// which dot is put exactly on a pixel (the one next to the middle of the em) shows in its values.
#[test]
fn a_dot_away_from_the_middle_has_the_exact_coverage() {
    let style = TextStyle {
        dot_pitch: Some(0.062),
        ..TextStyle::new(0, 16)
    };
    let (s, id) = sheet(DOTS, style, "d");
    let mut c = canvas();
    s.paint(&mut c, id, "d", 20.0, 40, WHITE).expect("painted");
    // the dot 5 to the right is centred at 0.491 em = 7.856 pixels, and goes to 7.5 (-0.356);
    // the dot 6 up is centred at 0.503 em = 8.048 pixels, and goes to 8.5 (+0.452)
    let (right, up) = (-0.356, 0.452);
    let (a, b, l, h) = (0.15, 0.212, 0.1, 0.162);
    let square = [[a, l], [b, l], [b, h], [a, h]];
    let mut inked = 0;
    for row in 0..H {
        for col in 0..W {
            let want = value(&square, 16.0, 0.0, 20.0 + right, 40.0 - up, col, row);
            let got = red(&c, col, row);
            assert!(
                (f64::from(got) - want).abs() <= 0.51,
                "{col},{row}: {got} for {want}"
            );
            inked += u32::from(got > 0);
        }
    }
    assert!(inked >= 1);
}

/// e: a triangle whose first point lies at 0 and the two others at 16 units within a pitch of 62,
/// on both axes. The outline ends on its first point again, so 0 and 16 count twice each and the
/// mean is halfway, 8. With the first point counted once it would be the angle of
/// (1 + 2 cos t, 2 sin t), t = 16/62 of a turn: 11.328.
#[test]
fn the_first_point_of_a_contour_counts_twice_for_the_place_of_the_dots() {
    let style = TextStyle {
        dot_pitch: Some(0.062),
        ..TextStyle::new(0, 16)
    };
    let (s, id) = sheet(DOTS, style, "e");
    let mut c = canvas();
    s.paint(&mut c, id, "e", 20.0, 40, WHITE).expect("painted");
    let triangle = [[0.09, 0.11], [0.106, 0.188], [0.168, 0.126]];
    // a dot's middle is half a pitch (31) from its edge; the one next to the middle of the em:
    // across 90 + 8 + 31 + 6 * 62 = 501 units = 8.016 pixels, goes to 7.5 (-0.516);
    // up 110 + 8 + 31 + 6 * 62 = 521 units = 8.336 pixels, goes to 8.5 (+0.164)
    let (right, up) = (-0.516, 0.164);
    // counted once: 504.328 units = 8.0692 pixels (-0.5692) and 524.328 = 8.3892 (+0.1108)
    let (right_once, up_once) = (-0.5692, 0.1108);
    let (mut inked, mut apart) = (0, 0.0_f64);
    for row in 0..H {
        for col in 0..W {
            let want = value(&triangle, 16.0, 0.0, 20.0 + right, 40.0 - up, col, row);
            let once = value(
                &triangle,
                16.0,
                0.0,
                20.0 + right_once,
                40.0 - up_once,
                col,
                row,
            );
            let got = red(&c, col, row);
            assert!(
                (f64::from(got) - want).abs() <= 0.51,
                "{col},{row}: {got} for {want}"
            );
            inked += u32::from(got > 0);
            apart = apart.max((want - once).abs());
        }
    }
    assert!(inked >= 1);
    assert!(apart > 5.0, "the two means give the same picture: {apart}");
}

#[test]
fn a_dot_line_starts_on_a_pixel_before_the_pen_moves() {
    let style = TextStyle {
        dot_pitch: Some(0.062),
        ..TextStyle::new(0, 16)
    };
    let (s, id) = sheet(DOTS, style, "abc");
    let mut on_pixel = canvas();
    s.paint(&mut on_pixel, id, "abc", 20.0, 40, WHITE)
        .expect("painted");
    // the pens are 6.4 and 12.8 pixels on: added to 20.4 they would round to other pixels
    for x in [19.5, 19.8, 20.2, 20.4] {
        let mut c = canvas();
        s.paint(&mut c, id, "abc", x, 40, WHITE).expect("painted");
        assert_eq!(c, on_pixel, "{x}");
    }
}

#[test]
fn where_glyphs_overlap_the_larger_coverage_counts() {
    let style = TextStyle {
        spacing: -14.0,
        ..TextStyle::new(0, 40)
    };
    let (s, id) = sheet(QUAD, style, "AO");
    for (text, first, second, pen) in [
        ("AO", outline_a(), outline_o(), 10.0),
        ("OA", outline_o(), outline_a(), 14.0),
    ] {
        let mut c = canvas();
        s.paint(&mut c, id, text, 30.0, 60, WHITE).expect("painted");
        let mut both = 0;
        for row in 0..H {
            for col in 0..W {
                let a = value(&first, 40.0, 0.0, 30.0, 60.0, col, row);
                let b = value(&second, 40.0, 0.0, 30.0 + pen, 60.0, col, row);
                let got = red(&c, col, row);
                assert!(
                    (f64::from(got) - a.max(b)).abs() <= 0.51,
                    "{text} {col},{row}"
                );
                both += u32::from(a > b + 1.0 && b > 0.0) + u32::from(b > a + 1.0 && a > 0.0);
            }
        }
        assert!(both > 10, "{both}");
    }
}

#[test]
fn width_is_the_advances_and_the_spacing() {
    let style = TextStyle {
        spacing: 2.5,
        ..TextStyle::new(0, 40)
    };
    let (s, id) = sheet(QUAD, style, "AO ");
    let w = s.width(id, "AO A").expect("planned");
    assert!(
        (w - (0.6 + 0.7 + 0.25 + 0.6) * 40.0 - 10.0).abs() < 1e-4,
        "{w}"
    );
    assert_eq!(s.width(id, ""), Ok(0.0));
}

#[test]
fn colour_and_alpha_are_scaled_by_the_coverage() {
    let (s, id) = sheet(QUAD, TextStyle::new(0, 48), "A");
    let (mut full, mut half) = (canvas(), canvas());
    s.paint(&mut full, id, "A", 10.0, 60, WHITE)
        .expect("painted");
    s.paint(&mut half, id, "A", 10.0, 60, [200, 100, 50, 128])
        .expect("painted");
    let mut inked = 0;
    for (a, b) in full.rgba().chunks_exact(4).zip(half.rgba().chunks_exact(4)) {
        let share = f64::from(a[0]) / 255.0 * 128.0 / 255.0;
        for (got, ink) in b.iter().zip([200.0, 100.0, 50.0]) {
            // the alpha is a whole step, then the colour is
            assert!((f64::from(*got) - ink * share).abs() <= 0.5 * ink / 255.0 + 0.5 + 1e-9);
        }
        assert_eq!(b[3], 255);
        inked += u32::from(a[0] > 0);
    }
    assert!(inked > 300);
}

#[test]
fn a_line_across_an_edge_is_cut_not_moved() {
    let (s, id) = sheet(QUAD, TextStyle::new(0, 40), "AO");
    let mut whole = canvas();
    s.paint(&mut whole, id, "AO", 50.0, 50, WHITE)
        .expect("painted");
    for (dx, dy) in [
        (-60, 0),
        (90, 0),
        (0, -35),
        (0, 45),
        (-60, -35),
        (400, 0),
        (0, -400),
    ] {
        let mut c = canvas();
        s.paint(&mut c, id, "AO", 50.0 + f64::from(dx), 50 + dy, WHITE)
            .expect("painted");
        for row in 0..H as i32 {
            for col in 0..W as i32 {
                let (x, y) = (col - dx, row - dy);
                let want = if (0..W as i32).contains(&x) && (0..H as i32).contains(&y) {
                    red(&whole, x as u32, y as u32)
                } else {
                    0
                };
                assert_eq!(
                    red(&c, col as u32, row as u32),
                    want,
                    "{dx},{dy} at {col},{row}"
                );
            }
        }
    }
    let mut c = canvas();
    for x in [f64::MAX, f64::MIN] {
        s.paint(&mut c, id, "AO", x, i32::MAX, WHITE)
            .expect("painted");
    }
    assert_eq!(c, canvas());
}

#[test]
fn what_was_not_planned_is_an_error_and_paints_nothing() {
    let mut plan = TextPlan::new();
    let small = plan.style(TextStyle::new(0, 16));
    let large = plan.style(TextStyle::new(0, 32));
    plan.text(small, "AAO");
    plan.text(large, "A");
    assert_eq!(plan.len(), 3);
    let s = plan.draw(&[QUAD]).expect("drawn");
    let mut c = canvas();
    let missing = Err(TextError::NotPlanned {
        style: large,
        ch: 'O',
    });
    assert_eq!(s.paint(&mut c, large, "AO", 9.0, 40, WHITE), missing);
    assert_eq!(s.width(large, "AO").map(|_| ()), missing);
    assert_eq!(
        s.paint(&mut c, small, "A", f64::NAN, 40, WHITE),
        Err(TextError::BadPosition)
    );
    let third = { plan.style(TextStyle::new(0, 8)) };
    assert_eq!(
        s.paint(&mut c, third, "A", 9.0, 40, WHITE),
        Err(TextError::NoStyle(third))
    );
    assert_eq!(c, canvas());
}

#[test]
fn a_plan_that_cannot_be_drawn_says_why() {
    use alice_font::outline::sfnt::SfntGlyphError;
    assert_eq!(TextPlan::new().draw(&[QUAD]), Err(TextError::Empty));
    let one = |style: TextStyle, text: &str, faces: &[&[u8]]| {
        let mut plan = TextPlan::new();
        let id = plan.style(style);
        plan.text(id, text);
        (plan.draw(faces).map(|_| ()), id)
    };
    let good = TextStyle::new(0, 16);
    assert_eq!(one(good, "A", &[QUAD]).0, Ok(()));
    assert_eq!(
        one(good, "AZ", &[QUAD]).0,
        Err(TextError::Font {
            face: 0,
            error: SfntGlyphError::NotInFont('Z')
        })
    );
    assert_eq!(
        one(TextStyle::new(1, 16), "A", &[QUAD]).0,
        Err(TextError::NoFace { face: 1 })
    );
    assert!(matches!(
        one(good, "A", &[b"not a font"]).0,
        Err(TextError::Font {
            face: 0,
            error: SfntGlyphError::Parse(_)
        })
    ));
    for bad in [
        TextStyle { size: 0, ..good },
        TextStyle { size: 513, ..good },
        TextStyle { grow: -0.1, ..good },
        TextStyle {
            grow: f64::NAN,
            ..good
        },
        TextStyle {
            spacing: f64::INFINITY,
            ..good
        },
        TextStyle {
            dot_pitch: Some(0.0),
            ..good
        },
        TextStyle {
            dot_pitch: Some(f64::NAN),
            ..good
        },
    ] {
        let (r, id) = one(bad, "A", &[QUAD]);
        assert_eq!(r, Err(TextError::BadStyle(id)), "{bad:?}");
    }
}

#[test]
fn the_sheet_does_not_depend_on_the_number_of_threads() {
    let mut plan = TextPlan::new();
    for size in 8..40 {
        let id = plan.style(TextStyle {
            grow: 0.3,
            ..TextStyle::new(0, size)
        });
        plan.text(id, "AO C");
    }
    let on = |n: usize| {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(n)
            .build()
            .expect("a pool");
        pool.install(|| plan.draw(&[QUAD]).expect("drawn"))
    };
    assert_eq!(on(1), on(4));
}
