//! The glyph atlas built from ALICE-Font's glyph laws. Every expected value is computed here
//! from ALICE-Font's own field (`glyph_dispatcher::generate`) and its documented coverage map
//! (`coverage_edge_value`: 0.5 on the contour, larger inside), not by calling the atlas.
#![cfg(feature = "font")]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::many_single_char_names
)]

use alice_font::glyph::{coverage_edge_value, GlyphSdf, GLYPH_SDF_SIZE};
use alice_font::glyph_dispatcher;
use alice_font::param::MetaFontParams;
use alice_game_engine::text_atlas::{AtlasError, GlyphAtlas, CELL};

/// Words the game's first screens show (kana and digits only: the kanji ALICE-Font draws do not
/// cover them all).
const WORDS: [&str; 7] = [
    "ばくげき",
    "かいふく",
    "もういちど",
    "しない",
    "もどす",
    "とめる",
    "0123456789",
];

fn field(ch: char) -> GlyphSdf {
    glyph_dispatcher::generate(ch, &MetaFontParams::sans_regular()).expect("ALICE-Font has it")
}

/// The tile's bytes as the contract says they must be: rows top first (the field's row 0 is the
/// bottom), each value the coverage of the distance, clamped to 0..1, times 255, rounded.
fn expected_tile(ch: char) -> Vec<u8> {
    let f = field(ch);
    let n = GLYPH_SDF_SIZE;
    let mut out = Vec::with_capacity(n * n);
    for top_row in 0..n {
        let row = n - 1 - top_row;
        for col in 0..n {
            let c = coverage_edge_value(f.data[row * n + col]).clamp(0.0, 1.0);
            out.push((c * 255.0).round() as u8);
        }
    }
    out
}

fn all_chars() -> Vec<char> {
    let mut c: Vec<char> = WORDS.iter().flat_map(|w| w.chars()).collect();
    c.sort_unstable();
    c.dedup();
    c
}

#[test]
fn every_tile_is_the_fields_coverage_top_row_first() {
    let chars = all_chars();
    let atlas = GlyphAtlas::build(chars.iter().copied()).expect("every char has a glyph");
    assert_eq!(CELL as usize, GLYPH_SDF_SIZE);
    let mut compared = 0;
    for &ch in &chars {
        let tile = atlas.tile(ch).expect("in the atlas");
        assert_eq!(tile, expected_tile(ch), "{ch}");
        compared += 1;
    }
    assert_eq!(compared, chars.len());
    // 17 distinct kana in WORDS plus 10 digits
    assert_eq!(compared, 27);
}

#[test]
fn every_glyph_has_pixels_inside() {
    let chars = all_chars();
    let atlas = GlyphAtlas::build(chars.iter().copied()).expect("builds");
    for &ch in &chars {
        // inside = negative distance in the field (counted from ALICE-Font, not from the atlas)
        let inside = field(ch).data.iter().filter(|d| **d < 0.0).count();
        assert!(inside > 0, "{ch} has no inside in its field");
        // and the atlas shows them above the contour value
        let above = atlas
            .tile(ch)
            .expect("in the atlas")
            .iter()
            .filter(|b| **b > 128)
            .count();
        assert!(above > 0, "{ch} has no pixel inside in the atlas");
        assert!(atlas.glyph(ch).expect("placed").drawn, "{ch}");
    }
}

#[test]
fn different_letters_have_different_tiles() {
    let chars = all_chars();
    let atlas = GlyphAtlas::build(chars.iter().copied()).expect("builds");
    let mut pairs = 0;
    for (i, &a) in chars.iter().enumerate() {
        for &b in &chars[i + 1..] {
            assert_ne!(atlas.tile(a), atlas.tile(b), "{a} and {b}");
            pairs += 1;
        }
    }
    assert_eq!(pairs, chars.len() * (chars.len() - 1) / 2);
    assert!(pairs > 0);
}

#[test]
fn a_char_without_a_glyph_is_refused_by_name() {
    // '爆' is not among the kanji ALICE-Font draws (checked: its generate is Err)
    assert!(glyph_dispatcher::generate('爆', &MetaFontParams::sans_regular()).is_err());
    let e = GlyphAtlas::build("ばくげき爆".chars()).expect_err("no glyph for 爆");
    assert_eq!(e, AtlasError::GlyphMissing('爆'));
    assert!(e.to_string().contains('爆'), "{e}");
    assert_eq!(GlyphAtlas::build("".chars()), Err(AtlasError::Empty));
    // layout of a char the atlas lacks is refused, not drawn as something else
    let atlas = GlyphAtlas::build("しない".chars()).expect("builds");
    assert_eq!(
        atlas.layout("しなく", 32.0),
        Err(AtlasError::GlyphMissing('く'))
    );
}

#[test]
fn each_char_is_placed_once_in_its_own_cell() {
    let atlas = GlyphAtlas::build("ももももしない".chars()).expect("builds");
    let cells: Vec<(u32, u32)> = ['も', 'し', 'な', 'い']
        .iter()
        .map(|c| atlas.glyph(*c).expect("placed").cell)
        .collect();
    let mut sorted = cells.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), 4, "{cells:?}");
    assert_eq!(atlas.len(), 4);
    for (x, y) in cells {
        assert!(x + CELL <= atlas.width() && y + CELL <= atlas.height());
        assert_eq!(x % CELL, 0);
        assert_eq!(y % CELL, 0);
    }
    assert_eq!(
        atlas.pixels().len(),
        (atlas.width() * atlas.height()) as usize
    );
}

#[test]
fn layout_follows_the_fields_advance_and_box() {
    let text = "もどす 12";
    let atlas = GlyphAtlas::build(text.chars()).expect("builds");
    let size = 40.0;
    let quads = atlas.layout(text, size).expect("lays out");
    // the space draws nothing
    let drawn: Vec<char> = text.chars().filter(|c| *c != ' ').collect();
    assert_eq!(quads.iter().map(|q| q.ch).collect::<Vec<_>>(), drawn);
    let mut pen = 0.0f32;
    let mut i = 0;
    for ch in text.chars() {
        let f = field(ch);
        if ch != ' ' {
            let q = quads[i];
            i += 1;
            let close = |a: f32, b: f32| (a - b).abs() <= 1e-4 * size;
            assert!(close(q.x0, pen + f.bbox_min.x * size), "{ch} x0");
            assert!(close(q.x1, pen + f.bbox_max.x * size), "{ch} x1");
            // y grows downward from the baseline
            assert!(close(q.y0, -f.bbox_max.y * size), "{ch} y0");
            assert!(close(q.y1, -f.bbox_min.y * size), "{ch} y1");
        }
        pen += f.advance * size;
    }
    assert_eq!(i, quads.len());
    assert!(quads.windows(2).all(|p| p[0].x0 < p[1].x0));
}

/// Each texel, sampled at its centre through a quad's uv, lands where ALICE-Font measured it.
///
/// Expected positions come from ALICE-Font `generate`'s sample rule (glyph/mod.rs, the rasteriser
/// of `generate_from_skeleton`): column `k` of the field is at `bbox_min.x + k / (N - 1) * width`,
/// row `r` (0 = bottom) at `bbox_min.y + r / (N - 1) * height`, corners not centres. The atlas's
/// half-texel inset is tied to that rule and must change with it when ALICE-Font settles one
/// stated rule for its generators (its outline rasteriser samples texel centres).
#[test]
fn texel_centres_land_on_alice_fonts_sample_positions() {
    let text = "かいふく";
    let size = 48.0;
    let atlas = GlyphAtlas::build(text.chars()).expect("builds");
    let quads = atlas.layout(text, size).expect("lays out");
    let (aw, ah) = (atlas.width() as f32, atlas.height() as f32);
    let last = (GLYPH_SDF_SIZE - 1) as f32;
    let mut pen = 0.0f32;
    let mut compared = 0;
    for (q, ch) in quads.iter().zip(text.chars()) {
        let f = field(ch);
        let cell = atlas.glyph(ch).expect("placed").cell;
        let (bw, bh) = (f.bbox_max.x - f.bbox_min.x, f.bbox_max.y - f.bbox_min.y);
        for k in [0usize, 1, 17, 32, 62, 63] {
            // the centre of texel k of the cell, in atlas uv
            let u = (cell.0 as f32 + k as f32 + 0.5) / aw;
            // the quad maps u0..u1 linearly onto x0..x1
            let x = q.x0 + (u - q.u0) / (q.u1 - q.u0) * (q.x1 - q.x0);
            let want_x = pen + (f.bbox_min.x + k as f32 / last * bw) * size;
            assert!(
                (x - want_x).abs() <= 1e-4 * size,
                "{ch} column {k}: {x} vs {want_x}"
            );
            // texel row k from the top is the field's row N - 1 - k
            let v = (cell.1 as f32 + k as f32 + 0.5) / ah;
            let y = q.y0 + (v - q.v0) / (q.v1 - q.v0) * (q.y1 - q.y0);
            let field_row = GLYPH_SDF_SIZE - 1 - k;
            let want_y = -(f.bbox_min.y + field_row as f32 / last * bh) * size;
            assert!(
                (y - want_y).abs() <= 1e-4 * size,
                "{ch} row {k}: {y} vs {want_y}"
            );
            compared += 2;
        }
        // the quad's uv stays inside the cell (no bilinear read of the neighbour)
        assert!(q.u0 * aw >= cell.0 as f32 + 0.5 - 1e-3);
        assert!(q.u1 * aw <= (cell.0 + CELL) as f32 - 0.5 + 1e-3);
        assert!(q.v0 * ah >= cell.1 as f32 + 0.5 - 1e-3);
        assert!(q.v1 * ah <= (cell.1 + CELL) as f32 - 0.5 + 1e-3);
        pen += f.advance * size;
    }
    assert_eq!(compared, 4 * 6 * 2);
}
