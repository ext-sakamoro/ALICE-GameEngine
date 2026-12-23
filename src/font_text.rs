//! Lines of text in a TrueType or OpenType font, painted at exact pixel sizes.
//!
//! A [`TextPlan`] collects the styles a program uses and every text it can show in each. Its
//! [`TextPlan::draw`] then draws each character of each style once, on rayon's threads, into a
//! [`TextSheet`]; call it before the first frame. Painting a line only copies what the sheet holds:
//! a character that was not planned is an error, never drawn late and never left blank.
//!
//! # How a pixel gets its value
//!
//! Nothing is scaled and no distance table is read in between: the exact distance `d` from the
//! pixel's centre to the glyph's outline (ALICE-Font's `signed_distances`, negative inside) gives
//! the coverage `clamp(0.5 + grow - d * size, 0, 1)`, stored as the nearest of 255 steps (a half
//! goes up). `grow` moves the edge outward by that many pixels, so thin strokes stay readable at
//! small sizes.
//!
//! # Where a glyph goes
//!
//! A glyph is drawn once for a style, so it always starts on a whole pixel: the pen's position is
//! rounded for each character (a half goes right), and the error does not add up along the line.
//!
//! In a font that is itself made of dots ([`TextStyle::dot_pitch`]), at the size where a dot is
//! about one pixel, a dot between two pixels would smear over both. Such a style also starts its
//! lines on a whole pixel and moves each glyph so that its dots lie on pixels: by more than -3/4
//! and at most 1/4 of a pixel to the right, and by more than -1/4 and at most 3/4 upward. Where
//! the dots of a glyph lie is read from its outline (the circular mean of the points' positions
//! within one pitch, which is where the dots' edges are).
//!
//! ```rust
//! use alice_game_engine::font_text::{TextPlan, TextStyle};
//!
//! # let font = include_bytes!("../tests/fonts/quad.ttf");
//! let mut plan = TextPlan::new();
//! let body = plan.style(TextStyle::new(0, 24));
//! plan.text(body, "AO");
//! let sheet = plan.draw(&[font]).unwrap();
//! // the advances of A and O are 0.6 and 0.7 em
//! assert!((sheet.width(body, "AO").unwrap() - 1.3 * 24.0).abs() < 1e-3);
//! assert!(sheet.width(body, "C").is_err());
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::TAU;
use std::fmt;

use alice_det_math::double::{atan2_64, cos64, sin64};
use alice_det_math::ops::{floor64, max64, min64};
use alice_font::outline::sfnt::{SfntGlyphError, SfntGlyphs};
use alice_font::outline::{signed_distances, OutlineGlyph};
use rayon::prelude::*;

/// The largest [`TextStyle::size`], in pixels per em.
pub const MAX_TEXT_SIZE: u32 = 512;

/// The largest [`TextStyle::grow`], in pixels.
pub const MAX_GROW: f64 = 4.0;

/// How a text looks: which font, how large, how heavy.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    /// The font: its place in the list given to [`TextPlan::draw`].
    pub face: usize,
    /// Pixels per em, 1 to [`MAX_TEXT_SIZE`].
    pub size: u32,
    /// Pixels the edge of a glyph is moved outward, 0 to [`MAX_GROW`].
    pub grow: f64,
    /// Pixels added after every character.
    pub spacing: f64,
    /// For a font made of dots, the distance between two dots in em: puts the dots on pixels. For
    /// the size at which that distance is about one pixel.
    ///
    /// Where the dots lie is the circular mean of the outline's points as ALICE-Font gives them: a
    /// contour ends on its first point again, so that point counts twice.
    pub dot_pitch: Option<f64>,
}

impl TextStyle {
    /// `face` at `size` pixels per em, as the font draws it.
    #[must_use]
    pub const fn new(face: usize, size: u32) -> Self {
        Self {
            face,
            size,
            grow: 0.0,
            spacing: 0.0,
            dot_pitch: None,
        }
    }

    fn is_usable(&self) -> bool {
        (1..=MAX_TEXT_SIZE).contains(&self.size)
            && (0.0..=MAX_GROW).contains(&self.grow)
            && self.spacing.is_finite()
            && self.dot_pitch.is_none_or(|p| p > 0.0 && p <= 1.0)
    }
}

/// A style of a [`TextPlan`], and of the [`TextSheet`] drawn from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StyleId(usize);

/// Why a sheet was not drawn, or a line not painted.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum TextError {
    /// The plan has no character to draw.
    Empty,
    /// A style whose size, grow, spacing or dot pitch is outside its range.
    BadStyle(StyleId),
    /// A style names a font that is not in the list.
    NoFace {
        /// the font's place in the list
        face: usize,
    },
    /// ALICE-Font could not read the font, or has no usable glyph for a character in it.
    Font {
        /// the font's place in the list
        face: usize,
        /// what was found
        error: SfntGlyphError,
    },
    /// The style is not one of this sheet's.
    NoStyle(StyleId),
    /// The character was not planned for this style.
    NotPlanned {
        /// the style
        style: StyleId,
        /// the character
        ch: char,
    },
    /// The place to paint at is not a finite number.
    BadPosition,
}

impl fmt::Display for TextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "no characters to draw"),
            Self::BadStyle(s) => write!(f, "style {} has a value outside its range", s.0),
            Self::NoFace { face } => write!(f, "there is no font {face}"),
            Self::Font { face, error } => write!(f, "font {face}: {error}"),
            Self::NoStyle(s) => write!(f, "there is no style {} in this sheet", s.0),
            Self::NotPlanned { style, ch } => {
                write!(
                    f,
                    "{ch:?} (U+{:04X}) was not planned for style {}",
                    *ch as u32, style.0
                )
            }
            Self::BadPosition => write!(f, "the position is not a finite number"),
        }
    }
}

impl std::error::Error for TextError {}

/// The styles of a program and the characters it can show in each.
#[derive(Debug, Clone, Default)]
pub struct TextPlan {
    styles: Vec<(TextStyle, BTreeSet<char>)>,
}

impl TextPlan {
    /// A plan with no styles.
    #[must_use]
    pub const fn new() -> Self {
        Self { styles: Vec::new() }
    }

    /// Adds a style.
    pub fn style(&mut self, style: TextStyle) -> StyleId {
        self.styles.push((style, BTreeSet::new()));
        StyleId(self.styles.len() - 1)
    }

    /// Plans the characters of `text` in `style`.
    ///
    /// # Panics
    /// If `style` came from another plan and this one has fewer styles.
    pub fn text(&mut self, style: StyleId, text: &str) {
        self.styles[style.0].1.extend(text.chars());
    }

    /// Characters to draw, counted once for each style.
    #[must_use]
    pub fn len(&self) -> usize {
        self.styles.iter().map(|(_, c)| c.len()).sum()
    }

    /// True when there is nothing to draw.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Draws every planned character, `faces` being the bytes of the font files. The result does
    /// not depend on the number of threads.
    ///
    /// # Errors
    /// [`TextError::Empty`], [`TextError::BadStyle`], [`TextError::NoFace`], or
    /// [`TextError::Font`] for a font that cannot be read or lacks a planned character.
    pub fn draw(&self, faces: &[&[u8]]) -> Result<TextSheet, TextError> {
        if self.is_empty() {
            return Err(TextError::Empty);
        }
        for (i, (style, _)) in self.styles.iter().enumerate() {
            if !style.is_usable() {
                return Err(TextError::BadStyle(StyleId(i)));
            }
            if style.face >= faces.len() {
                return Err(TextError::NoFace { face: style.face });
            }
        }
        let fonts: Vec<SfntGlyphs<'_>> = faces
            .iter()
            .enumerate()
            .map(|(face, bytes)| {
                SfntGlyphs::parse(bytes).map_err(|error| TextError::Font { face, error })
            })
            .collect::<Result<_, _>>()?;
        let work: Vec<(usize, char)> = self
            .styles
            .iter()
            .enumerate()
            .flat_map(|(i, (_, chars))| chars.iter().map(move |c| (i, *c)))
            .collect();
        let drawn: Vec<Result<Glyph, TextError>> = work
            .par_iter()
            .map(|&(i, ch)| {
                let style = &self.styles[i].0;
                draw_glyph(&fonts[style.face], ch, style).map_err(|error| TextError::Font {
                    face: style.face,
                    error,
                })
            })
            .collect();
        let mut styles: Vec<StyleGlyphs> = self
            .styles
            .iter()
            .map(|(style, _)| StyleGlyphs {
                style: *style,
                glyphs: BTreeMap::new(),
            })
            .collect();
        for ((i, ch), glyph) in work.into_iter().zip(drawn) {
            styles[i].glyphs.insert(ch, glyph?);
        }
        Ok(TextSheet { styles })
    }
}

/// One character of one style: its coverage, and where that lies from the pen on the baseline.
#[derive(Debug, Clone, PartialEq)]
struct Glyph {
    /// Pixels the pen moves on, without the style's spacing.
    advance: f64,
    /// The first column, from the pen.
    left: i32,
    /// The first row, from the baseline (rows go down; row -1 is the one above the baseline).
    top: i32,
    /// Pixels in a row; 0 for a character without ink.
    width: usize,
    coverage: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
struct StyleGlyphs {
    style: TextStyle,
    glyphs: BTreeMap<char, Glyph>,
}

/// Every planned character, drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct TextSheet {
    styles: Vec<StyleGlyphs>,
}

/// To the nearest whole number, a half up.
fn nearest(v: f64) -> f64 {
    floor64(v + 0.5)
}

/// Where the dots of an outline lie along one axis: a dot's middle, in em, between half a pitch and
/// one and a half.
fn dot_middle(points: impl Iterator<Item = f64>, pitch: f64) -> f64 {
    let (mut s, mut c) = (0.0, 0.0);
    for v in points {
        let angle = v / pitch * TAU;
        s += sin64(angle);
        c += cos64(angle);
    }
    let turn = atan2_64(s, c) / TAU;
    let edge = if turn < 0.0 { turn + 1.0 } else { turn };
    (edge + 0.5) * pitch
}

/// The movement, more than `low` and at most `low + 1` pixels, that puts the dot next to the middle
/// of the em on the middle of a pixel.
fn onto_pixel(middle: f64, pitch: f64, size: f64, low: f64) -> f64 {
    let centre = pitch.mul_add(nearest((0.5 - middle) / pitch), middle);
    let at = centre * size - 0.5;
    let back = floor64(at) - at;
    if back <= low {
        back + 1.0
    } else {
        back
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn draw_glyph(font: &SfntGlyphs<'_>, ch: char, style: &TextStyle) -> Result<Glyph, SfntGlyphError> {
    let outline: OutlineGlyph = font.outline(ch)?;
    let size = f64::from(style.size);
    let mut glyph = Glyph {
        advance: f64::from(outline.advance) * size,
        left: 0,
        top: 0,
        width: 0,
        coverage: Vec::new(),
    };
    let axis = |a: usize| {
        outline
            .contours
            .iter()
            .flatten()
            .map(move |p| f64::from(p[a]))
    };
    let ends = |a: usize| {
        axis(a).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (min64(lo, v), max64(hi, v))
        })
    };
    if axis(0).next().is_none() {
        return Ok(glyph);
    }
    let (right, up) = style.dot_pitch.map_or((0.0, 0.0), |pitch| {
        (
            onto_pixel(dot_middle(axis(0), pitch), pitch, size, -0.75),
            onto_pixel(dot_middle(axis(1), pitch), pitch, size, -0.25),
        )
    });
    // the pixels whose centre can lie within `reach` of the outline's box; a font's coordinates
    // are at most 2^15 units and size is at most 512, so whole pixels fit in i32
    let reach = style.grow + 0.5;
    let ((x0, x1), (y0, y1)) = (ends(0), ends(1));
    let columns =
        floor64(x0 * size + right - reach) as i32..floor64(x1 * size + right + reach) as i32 + 1;
    let rows =
        floor64(-(y1 * size + up) - reach) as i32..floor64(-(y0 * size + up) + reach) as i32 + 1;
    let centres: Vec<[f64; 2]> = rows
        .clone()
        .flat_map(|row| {
            let y = (-(f64::from(row) + 0.5) - up) / size;
            columns
                .clone()
                .map(move |column| [(f64::from(column) + 0.5 - right) / size, y])
        })
        .collect();
    let distances = signed_distances(&outline, &centres)
        .map_err(|error| SfntGlyphError::Raster { ch, error })?;
    glyph.left = columns.start;
    glyph.top = rows.start;
    glyph.width = columns.len();
    glyph.coverage = distances
        .iter()
        .map(|d| nearest(min64(max64(reach - d * size, 0.0), 1.0) * 255.0) as u8)
        .collect();
    Ok(glyph)
}

impl TextSheet {
    fn style(&self, id: StyleId) -> Result<&StyleGlyphs, TextError> {
        self.styles.get(id.0).ok_or(TextError::NoStyle(id))
    }

    /// The glyphs of `text` with the pen position before each, from the line's start, and the
    /// position after the last.
    fn pens(&self, id: StyleId, text: &str) -> Result<(Vec<(&Glyph, f64)>, f64), TextError> {
        let s = self.style(id)?;
        let mut pen = 0.0;
        let mut out = Vec::new();
        for ch in text.chars() {
            let g = s
                .glyphs
                .get(&ch)
                .ok_or(TextError::NotPlanned { style: id, ch })?;
            out.push((g, pen));
            pen += g.advance + s.style.spacing;
        }
        Ok((out, pen))
    }

    /// Pixels the pen moves over `text`, the spacing after the last character included.
    ///
    /// # Errors
    /// [`TextError::NoStyle`], [`TextError::NotPlanned`].
    pub fn width(&self, style: StyleId, text: &str) -> Result<f64, TextError> {
        Ok(self.pens(style, text)?.1)
    }

    /// Paints `text` in `ink` on `canvas`, its line starting at `x` on the baseline between the
    /// rows `baseline - 1` and `baseline`. Where two glyphs of the line meet, the larger coverage
    /// counts and the pixel is blended once. What lies outside the canvas is cut off.
    ///
    /// # Errors
    /// [`TextError::NoStyle`], [`TextError::NotPlanned`], [`TextError::BadPosition`]. Nothing is
    /// painted then.
    #[cfg(feature = "ui")]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_possible_wrap
    )]
    pub fn paint(
        &self,
        canvas: &mut crate::ui_canvas::UiCanvas,
        style: StyleId,
        text: &str,
        x: f64,
        baseline: i32,
        ink: crate::ui_canvas::Rgba,
    ) -> Result<(), TextError> {
        let (glyphs, _) = self.pens(style, text)?;
        if !x.is_finite() {
            return Err(TextError::BadPosition);
        }
        let start = if self.style(style)?.style.dot_pitch.is_some() {
            nearest(x)
        } else {
            x
        };
        // the line's coverage on the canvas, each glyph cut to it
        let (w, h) = (i64::from(canvas.width()), i64::from(canvas.height()));
        let placed: Vec<(&Glyph, i64, i64)> = glyphs
            .into_iter()
            .filter(|(g, _)| g.width > 0)
            .map(|(g, pen)| {
                // `as` holds a position beyond i64 at its end, far off every canvas
                let column = (nearest(start + pen) as i64).saturating_add(i64::from(g.left));
                (g, column, i64::from(baseline) + i64::from(g.top))
            })
            .filter(|(g, column, row)| {
                let rows = (g.coverage.len() / g.width) as i64;
                *column < w && *column > -(g.width as i64) && *row < h && *row > -rows
            })
            .collect();
        let Some(left) = placed.iter().map(|p| p.1.max(0)).min() else {
            return Ok(());
        };
        let top = placed.iter().map(|p| p.2.max(0)).min().unwrap_or(0);
        let right = placed
            .iter()
            .map(|p| (p.1 + p.0.width as i64).min(w))
            .max()
            .unwrap_or(left);
        let bottom = placed
            .iter()
            .map(|p| (p.2 + (p.0.coverage.len() / p.0.width) as i64).min(h))
            .max()
            .unwrap_or(top);
        let line_width = (right - left) as usize;
        let mut line = vec![0u8; line_width * (bottom - top) as usize];
        for (g, column, row) in placed {
            for (r, values) in (row..).zip(g.coverage.chunks_exact(g.width)) {
                if r < top || r >= bottom {
                    continue;
                }
                for (c, v) in (column..).zip(values) {
                    if c >= left && c < right {
                        let at = &mut line[(r - top) as usize * line_width + (c - left) as usize];
                        *at = (*at).max(*v);
                    }
                }
            }
        }
        // on the canvas, so every number fits
        let area = crate::ui_canvas::PixelRect::new(
            left as i32,
            top as i32,
            line_width as u32,
            (bottom - top) as u32,
        );
        canvas.coverage(area, &line, ink);
        Ok(())
    }
}
