//! A glyph atlas made from ALICE-Font's glyph laws: no font file and no glyph images.
//!
//! [`GlyphAtlas::build`] asks ALICE-Font once for each distinct character and keeps its distance
//! field in one 8-bit image, one [`CELL`]-square cell per character. A byte is the coverage of
//! the distance as ALICE-Font defines it (`coverage_edge_value`: 128 on the contour, larger
//! inside), clamped to 0..1 and rounded to 255 steps; rows run top first. A renderer draws
//! the glyph by testing the byte against the contour value, softened over about one pixel.
//! [`GlyphAtlas::layout`] places the cells of a line of text from each glyph's advance and box.
//!
//! Where the samples are: `glyph_dispatcher::generate` (the only source this atlas takes) puts
//! sample `k` of a row at `bbox_min + k / (CELL - 1) * width`, so samples 0 and `CELL - 1` lie on
//! the box's edges (corners, not texel centres). A quad's uv is therefore inset by half a texel
//! (`cell + 0.5` to `cell + CELL - 0.5`): a renderer that samples texel `k` at its centre then puts
//! it where ALICE-Font measured it, and never reads the neighbouring cell. ALICE-Font's outline
//! rasteriser samples at texel centres under the same field contract; when ALICE-Font settles one
//! stated rule for both, this inset changes with it in the same change.
//!
//! A character ALICE-Font has no glyph for is an error; nothing is drawn in its place.
//!
//! ```rust
//! use alice_game_engine::text_atlas::GlyphAtlas;
//!
//! let atlas = GlyphAtlas::build("かいふく".chars()).unwrap();
//! let quads = atlas.layout("かいふく", 32.0).unwrap();
//! assert_eq!(quads.len(), 4);
//! assert!(GlyphAtlas::build("爆".chars()).is_err());
//! ```

use std::collections::BTreeMap;
use std::fmt;

use alice_font::glyph::{coverage_edge_value, GlyphSdf, GLYPH_SDF_SIZE};
use alice_font::glyph_dispatcher;
use alice_font::param::MetaFontParams;

/// Side of one character's cell, in pixels (ALICE-Font's field size).
#[allow(clippy::cast_possible_truncation)]
pub const CELL: u32 = GLYPH_SDF_SIZE as u32;

/// Why an atlas or a layout was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AtlasError {
    /// ALICE-Font has no glyph for the character (or, in a layout, the atlas lacks it).
    GlyphMissing(char),
    /// No characters to build from, or (in a line image) nothing drawn.
    Empty,
    /// A size that is not a finite number above zero.
    BadSize,
    /// A line image wider or taller than [`MAX_LINE_SIDE`] pixels.
    TooLarge,
}

impl fmt::Display for AtlasError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::GlyphMissing(c) => write!(f, "no glyph for {c:?} (U+{:04X})", *c as u32),
            Self::Empty => write!(f, "no characters to build the atlas from"),
            Self::BadSize => write!(f, "the size must be a finite number above zero"),
            Self::TooLarge => write!(
                f,
                "the line image would be over {MAX_LINE_SIDE} pixels on a side"
            ),
        }
    }
}

impl std::error::Error for AtlasError {}

/// Where a character's cell is and how its glyph sits on the line, in em.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    /// Top-left pixel of the cell in the atlas.
    pub cell: (u32, u32),
    /// Pen movement after the glyph.
    pub advance: f32,
    /// The box the cell covers, from the pen position on the baseline (y up).
    pub bbox_min: [f32; 2],
    pub bbox_max: [f32; 2],
    /// False for a glyph with no inside (a space): a layout gives it no quad.
    pub drawn: bool,
}

/// One drawn glyph of a layout: a rectangle in pixels (x right, y down, the baseline at y = 0,
/// the line starting at x = 0) and the matching rectangle of the atlas (0..1), whose edges are
/// the centres of the cell's outer texels (see the module doc).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlyphQuad {
    pub ch: char,
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
}

/// The longest side of a [`GlyphAtlas::line_image`], in pixels: larger is refused before any
/// pixel is allocated.
pub const MAX_LINE_SIDE: u32 = 16384;

/// One line of text drawn into an RGBA8 image (rows top first): the ink colour where a glyph is,
/// transparent (all 0) elsewhere. The image is the bounding box of the line's quads, whole pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// The pixel of the image where the line starts on the baseline (the layout's origin).
    pub origin: (i32, i32),
}

/// The cells of a set of characters in one 8-bit image.
#[derive(Debug, Clone, PartialEq)]
pub struct GlyphAtlas {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    glyphs: BTreeMap<char, Placed>,
}

/// The coverage byte of a distance (em, negative inside).
fn byte_of(distance: f32) -> u8 {
    let c = coverage_edge_value(distance).clamp(0.0, 1.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let b = (c * 255.0).round() as u8;
    b
}

impl GlyphAtlas {
    /// The atlas of every distinct character in `chars`, laid in order of the character.
    ///
    /// # Errors
    /// [`AtlasError::GlyphMissing`] for the first character (in that order) ALICE-Font has no
    /// glyph for, [`AtlasError::Empty`] for no characters.
    pub fn build(chars: impl IntoIterator<Item = char>) -> Result<Self, AtlasError> {
        let set: std::collections::BTreeSet<char> = chars.into_iter().collect();
        if set.is_empty() {
            return Err(AtlasError::Empty);
        }
        let params = MetaFontParams::sans_regular();
        let mut fields: Vec<(char, GlyphSdf)> = Vec::with_capacity(set.len());
        for ch in set {
            let f = glyph_dispatcher::generate(ch, &params)
                .map_err(|_| AtlasError::GlyphMissing(ch))?;
            fields.push((ch, f));
        }
        let count = u32::try_from(fields.len()).map_err(|_| AtlasError::Empty)?;
        let columns = count.isqrt() + u32::from(count.isqrt().pow(2) < count);
        let rows = count.div_ceil(columns);
        let (width, height) = (columns * CELL, rows * CELL);
        let mut pixels = vec![0u8; (width * height) as usize];
        let mut glyphs = BTreeMap::new();
        let n = GLYPH_SDF_SIZE;
        for (i, (ch, f)) in (0u32..).zip(&fields) {
            let cell = ((i % columns) * CELL, (i / columns) * CELL);
            for top_row in 0..n {
                // the field's row 0 is the bottom of the tile
                let row = n - 1 - top_row;
                let start = (cell.1 as usize + top_row) * width as usize + cell.0 as usize;
                for (col, out) in pixels[start..start + n].iter_mut().enumerate() {
                    *out = byte_of(f.data[row * n + col]);
                }
            }
            glyphs.insert(
                *ch,
                Placed {
                    cell,
                    advance: f.advance,
                    bbox_min: [f.bbox_min.x, f.bbox_min.y],
                    bbox_max: [f.bbox_max.x, f.bbox_max.y],
                    drawn: f.data.iter().any(|d| *d < 0.0),
                },
            );
        }
        Ok(Self {
            width,
            height,
            pixels,
            glyphs,
        })
    }

    /// Pixels per row of the image.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Rows of the image.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// The image, `width * height` bytes, top row first.
    #[must_use]
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Characters in the atlas.
    #[must_use]
    pub fn len(&self) -> usize {
        self.glyphs.len()
    }

    /// True for an atlas without characters (never: [`GlyphAtlas::build`] refuses that).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.glyphs.is_empty()
    }

    /// Where `ch` is, if the atlas has it.
    #[must_use]
    pub fn glyph(&self, ch: char) -> Option<&Placed> {
        self.glyphs.get(&ch)
    }

    /// A copy of `ch`'s cell, [`CELL`] rows of [`CELL`] bytes, top row first.
    #[must_use]
    pub fn tile(&self, ch: char) -> Option<Vec<u8>> {
        let p = self.glyphs.get(&ch)?;
        let mut out = Vec::with_capacity((CELL * CELL) as usize);
        for r in 0..CELL {
            let start = ((p.cell.1 + r) * self.width + p.cell.0) as usize;
            out.extend_from_slice(&self.pixels[start..start + CELL as usize]);
        }
        Some(out)
    }

    /// `text` in one line at `size` pixels per em, as [`GlyphAtlas::layout`] places it, drawn in
    /// `ink` (its alpha is the alpha of every inked pixel).
    ///
    /// A pixel is inked when its centre lies in a quad and the tile's sample nearest to it is at
    /// or above the contour value (128): the samples sit on the quad's edges as the module doc
    /// says, so sample `k` of `CELL` is at `x0 + k / (CELL - 1) * (x1 - x0)`. No softening and no
    /// filtering: at sizes far above [`CELL`] pixels per box the steps of the samples show.
    ///
    /// # Errors
    /// [`AtlasError::BadSize`] for a size that is not finite or not above zero,
    /// [`AtlasError::GlyphMissing`] as [`GlyphAtlas::layout`], [`AtlasError::TooLarge`] for an
    /// image over [`MAX_LINE_SIDE`] on a side, [`AtlasError::Empty`] for a line that inks no
    /// pixel (no drawn glyph, or glyphs too small to cover a pixel centre).
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        clippy::cast_possible_wrap
    )]
    pub fn line_image(&self, text: &str, size: f32, ink: [u8; 4]) -> Result<LineImage, AtlasError> {
        if !size.is_finite() || size <= 0.0 {
            return Err(AtlasError::BadSize);
        }
        let quads = self.layout(text, size)?;
        let left = quads
            .iter()
            .map(|q| q.x0)
            .fold(f32::INFINITY, f32::min)
            .floor();
        let top = quads
            .iter()
            .map(|q| q.y0)
            .fold(f32::INFINITY, f32::min)
            .floor();
        let right = quads
            .iter()
            .map(|q| q.x1)
            .fold(f32::NEG_INFINITY, f32::max)
            .ceil();
        let bottom = quads
            .iter()
            .map(|q| q.y1)
            .fold(f32::NEG_INFINITY, f32::max)
            .ceil();
        let (span_x, span_y) = (right - left, bottom - top);
        // an infinite span is above the cap; NaN is refused by name
        let side = MAX_LINE_SIDE as f32;
        if span_x.is_nan() || span_y.is_nan() || span_x > side || span_y > side {
            return Err(AtlasError::TooLarge);
        }
        let (width, height) = (span_x as u32, span_y as u32);
        let bytes = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or(AtlasError::TooLarge)?;
        let mut rgba = vec![0u8; bytes];
        let mut inked = 0usize;
        let last = (CELL - 1) as f32;
        for q in &quads {
            let tile = self.tile(q.ch).ok_or(AtlasError::GlyphMissing(q.ch))?;
            let (w, h) = (q.x1 - q.x0, q.y1 - q.y0);
            if w <= 0.0 || h <= 0.0 {
                continue;
            }
            // the pixels whose centres lie in the quad
            let cols = ((q.x0 - left - 0.5).ceil().max(0.0) as i64)
                ..=((q.x1 - left - 0.5).floor().min(width as f32 - 1.0) as i64);
            let rows = ((q.y0 - top - 0.5).ceil().max(0.0) as i64)
                ..=((q.y1 - top - 0.5).floor().min(height as f32 - 1.0) as i64);
            for row in rows {
                let y = top + row as f32 + 0.5;
                let t = ((y - q.y0) / h * last).round() as usize;
                for col in cols.clone() {
                    let x = left + col as f32 + 0.5;
                    let k = ((x - q.x0) / w * last).round() as usize;
                    if tile[t * CELL as usize + k] >= 128 {
                        let at = (row as usize * width as usize + col as usize) * 4;
                        rgba[at..at + 4].copy_from_slice(&ink);
                        inked += 1;
                    }
                }
            }
        }
        if inked == 0 {
            return Err(AtlasError::Empty);
        }
        Ok(LineImage {
            width,
            height,
            rgba,
            origin: (-left as i32, -top as i32),
        })
    }

    /// The quads of `text` in one line at `size` pixels per em.
    ///
    /// # Errors
    /// [`AtlasError::GlyphMissing`] for the first character the atlas lacks.
    #[allow(clippy::cast_precision_loss)]
    pub fn layout(&self, text: &str, size: f32) -> Result<Vec<GlyphQuad>, AtlasError> {
        let (w, h) = (self.width as f32, self.height as f32);
        let mut pen = 0.0f32;
        let mut quads = Vec::new();
        for ch in text.chars() {
            let p = self.glyphs.get(&ch).ok_or(AtlasError::GlyphMissing(ch))?;
            if p.drawn {
                quads.push(GlyphQuad {
                    ch,
                    x0: p.bbox_min[0].mul_add(size, pen),
                    x1: p.bbox_max[0].mul_add(size, pen),
                    y0: -p.bbox_max[1] * size,
                    y1: -p.bbox_min[1] * size,
                    // half a texel in: generate()'s samples sit on the box's edges (module doc)
                    u0: (p.cell.0 as f32 + 0.5) / w,
                    v0: (p.cell.1 as f32 + 0.5) / h,
                    u1: ((p.cell.0 + CELL) as f32 - 0.5) / w,
                    v1: ((p.cell.1 + CELL) as f32 - 0.5) / h,
                });
            }
            pen = p.advance.mul_add(size, pen);
        }
        Ok(quads)
    }
}
