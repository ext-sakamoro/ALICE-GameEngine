//! A line of text drawn into an image from the glyph atlas. The expected pixels are computed here
//! from ALICE-Font's own field (`glyph_dispatcher::generate`) and its coverage map, at the sample
//! positions the module doc states (sample `k` on `x0 + k / (CELL - 1) * (x1 - x0)`), not from the
//! atlas's tiles.
#![cfg(feature = "font")]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap
)]

use std::collections::HashMap;

use alice_font::glyph::{coverage_edge_value, GLYPH_SDF_SIZE};
use alice_font::glyph_dispatcher;
use alice_font::param::MetaFontParams;
use alice_game_engine::text_atlas::{AtlasError, GlyphAtlas, GlyphQuad, LineImage};

const INK: [u8; 4] = [240, 230, 200, 255];
/// Lines and sizes drawn: kana of the first screens, below, near and above one field per box.
const CASES: [(&str, f32); 4] = [
    ("かえるにょ", 96.0),
    ("はじめる", 48.0),
    ("もういちど", 20.0),
    ("0123456789", 33.0),
];

/// ALICE-Font's field of each char of `text`, as the atlas contract stores it: for each sample
/// (row from the top `t`, column `k`), whether the coverage byte is at or above the contour (128).
fn fields(text: &str) -> HashMap<char, Vec<bool>> {
    let n = GLYPH_SDF_SIZE;
    text.chars()
        .map(|ch| {
            let f = glyph_dispatcher::generate(ch, &MetaFontParams::sans_regular())
                .expect("has a glyph");
            let inside = (0..n * n)
                .map(|i| {
                    let (t, k) = (i / n, i % n);
                    let d = f.data[(n - 1 - t) * n + k];
                    (coverage_edge_value(d).clamp(0.0, 1.0) * 255.0).round() as u8 >= 128
                })
                .collect();
            (ch, inside)
        })
        .collect()
}

/// The ink a pixel of `image` must have, from the quads and the field.
fn expected(
    image: &LineImage,
    quads: &[GlyphQuad],
    inside: &HashMap<char, Vec<bool>>,
    col: u32,
    row: u32,
) -> bool {
    let last = (GLYPH_SDF_SIZE - 1) as f32;
    let x = col as f32 + 0.5 - image.origin.0 as f32;
    let y = row as f32 + 0.5 - image.origin.1 as f32;
    quads.iter().any(|q| {
        if x < q.x0 || x > q.x1 || y < q.y0 || y > q.y1 {
            return false;
        }
        let k = ((x - q.x0) / (q.x1 - q.x0) * last).round() as usize;
        let t = ((y - q.y0) / (q.y1 - q.y0) * last).round() as usize;
        inside[&q.ch][t * GLYPH_SDF_SIZE + k]
    })
}

fn inked(image: &LineImage, col: u32, row: u32) -> bool {
    let at = ((row * image.width + col) * 4) as usize;
    match &image.rgba[at..at + 4] {
        p if p == INK => true,
        [0, 0, 0, 0] => false,
        p => panic!("pixel ({col}, {row}) is {p:?}: neither the ink nor transparent"),
    }
}

#[test]
fn every_pixel_is_the_fields_sample_at_its_place() {
    let mut compared = 0usize;
    let mut ink = 0usize;
    for (text, size) in CASES {
        let atlas = GlyphAtlas::build(text.chars()).expect("builds");
        let quads = atlas.layout(text, size).expect("lays out");
        let image = atlas.line_image(text, size, INK).expect("draws");
        let inside = fields(text);
        assert_eq!(image.rgba.len(), (image.width * image.height * 4) as usize);
        // the image is the quads' box in whole pixels, the origin where the line starts
        let left = quads
            .iter()
            .map(|q| q.x0)
            .fold(f32::INFINITY, f32::min)
            .floor();
        let right = quads
            .iter()
            .map(|q| q.x1)
            .fold(f32::NEG_INFINITY, f32::max)
            .ceil();
        let top = quads
            .iter()
            .map(|q| q.y0)
            .fold(f32::INFINITY, f32::min)
            .floor();
        let bottom = quads
            .iter()
            .map(|q| q.y1)
            .fold(f32::NEG_INFINITY, f32::max)
            .ceil();
        assert_eq!(image.width, (right - left) as u32, "{text}");
        assert_eq!(image.height, (bottom - top) as u32, "{text}");
        assert_eq!(image.origin, (-left as i32, -top as i32), "{text}");
        let mut per_glyph = vec![0usize; quads.len()];
        for row in 0..image.height {
            for col in 0..image.width {
                let got = inked(&image, col, row);
                assert_eq!(
                    got,
                    expected(&image, &quads, &inside, col, row),
                    "{text} at ({col}, {row})"
                );
                compared += 1;
                if got {
                    ink += 1;
                    let x = col as f32 + 0.5 - image.origin.0 as f32;
                    let y = row as f32 + 0.5 - image.origin.1 as f32;
                    let owner = quads
                        .iter()
                        .position(|q| x >= q.x0 && x <= q.x1 && y >= q.y0 && y <= q.y1)
                        .unwrap_or_else(|| {
                            panic!("{text}: ink at ({col}, {row}) outside every box")
                        });
                    per_glyph[owner] += 1;
                }
            }
        }
        for (q, n) in quads.iter().zip(&per_glyph) {
            assert!(*n > 0, "{text}: {} has no ink", q.ch);
        }
    }
    assert!(compared > 0 && ink > 0, "compared {compared}, inked {ink}");
    // the ink is a part of the image, not all of it
    assert!(ink * 2 < compared, "inked {ink} of {compared}");
}

#[test]
fn a_glyph_is_not_upside_down_or_mirrored() {
    // 'つ' opens to the bottom-left: its field has more inside in the top half than the bottom,
    // and the drawn line must agree (counted from the field, then from the image)
    let atlas = GlyphAtlas::build("つ".chars()).expect("builds");
    let n = GLYPH_SDF_SIZE;
    let field = &fields("つ")[&'つ'];
    let field_top = field[..n * n / 2].iter().filter(|b| **b).count();
    let field_bottom = field[n * n / 2..].iter().filter(|b| **b).count();
    assert_ne!(field_top, field_bottom);
    let image = atlas.line_image("つ", 63.0, INK).expect("draws");
    let half = image.height / 2;
    let count = |rows: std::ops::Range<u32>| {
        rows.flat_map(|r| (0..image.width).map(move |c| (c, r)))
            .filter(|&(c, r)| inked(&image, c, r))
            .count()
    };
    let (top, bottom) = (count(0..half), count(half..image.height));
    assert_eq!(
        top > bottom,
        field_top > field_bottom,
        "top {top} bottom {bottom}"
    );
}

#[test]
fn bad_sizes_missing_glyphs_and_blank_lines_are_refused() {
    let atlas = GlyphAtlas::build("はじめる ".chars()).expect("builds");
    for size in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert_eq!(
            atlas.line_image("はじめる", size, INK),
            Err(AtlasError::BadSize),
            "{size}"
        );
    }
    assert_eq!(
        atlas.line_image("はじめた", 32.0, INK),
        Err(AtlasError::GlyphMissing('た'))
    );
    assert_eq!(atlas.line_image("   ", 32.0, INK), Err(AtlasError::Empty));
    assert_eq!(atlas.line_image("", 32.0, INK), Err(AtlasError::Empty));
}
