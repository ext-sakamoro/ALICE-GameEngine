//! Panels, borders, stripes and small images painted into an RGBA8 picture on the CPU.
//!
//! A [`UiCanvas`] is the picture of a screen's 2D part. Positions and sizes are whole pixels, every
//! step is integer arithmetic, and the same calls give the same bytes on every machine, so a test
//! can compare the picture pixel by pixel without a graphics device. The canvas keeps its own
//! alpha: painted on a transparent canvas, the parts can be laid over a rendered scene, by
//! [`UiCanvas::image`] on a canvas that holds the scene or by a renderer that blends straight
//! alpha.
//!
//! Painting is the `over` operator of Porter and Duff on straight (not premultiplied) 8-bit
//! channels: with source `s` and destination `d`, `a = s.a + d.a (1 - s.a)` and
//! `c = (s.c s.a + d.c d.a (1 - s.a)) / a`, each computed once as an exact fraction and rounded to
//! the nearest step (a half goes up). Every call blends a pixel at most once, so the corners of a
//! translucent border are not darker than its sides. What lies outside the canvas is cut off.
//!
//! ```rust
//! use alice_game_engine::ui_canvas::{PixelRect, UiCanvas};
//!
//! let mut c = UiCanvas::new(64, 32, [0, 0, 0, 0]).unwrap();
//! let panel = PixelRect::new(4, 4, 40, 20);
//! c.fill(panel, [26, 21, 34, 240]);
//! c.border(panel, 3, [109, 90, 67, 255]);
//! assert_eq!(c.pixel(4, 4), Some([109, 90, 67, 255]));
//! assert_eq!(c.pixel(7, 7), Some([26, 21, 34, 240]));
//! assert_eq!(c.pixel(44, 4), Some([0, 0, 0, 0]));
//! ```

use std::fmt;

/// A straight-alpha colour: red, green, blue, alpha.
pub type Rgba = [u8; 4];

/// The longest side of a canvas, in pixels: larger is refused before any pixel is allocated.
pub const MAX_CANVAS_SIDE: u32 = 16384;

/// Why a canvas or an image was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum CanvasError {
    /// A canvas or an image with a side of 0.
    Empty,
    /// A canvas side over [`MAX_CANVAS_SIDE`].
    TooLarge,
    /// The bytes are not `width * height * 4` long.
    Length { expected: u64, found: u64 },
}

impl fmt::Display for CanvasError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "a side is 0 pixels"),
            Self::TooLarge => write!(f, "a side is over {MAX_CANVAS_SIDE} pixels"),
            Self::Length { expected, found } => {
                write!(f, "{found} bytes for a picture of {expected}")
            }
        }
    }
}

impl std::error::Error for CanvasError {}

/// A rectangle of whole pixels: the columns `x .. x + width` and the rows `y .. y + height`. It
/// may lie partly or wholly outside the canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PixelRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl PixelRect {
    #[inline]
    #[must_use]
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

/// An RGBA8 image to paint, rows top first, straight alpha.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageView<'a> {
    width: u32,
    height: u32,
    rgba: &'a [u8],
}

impl<'a> ImageView<'a> {
    /// # Errors
    /// [`CanvasError::Empty`] for a side of 0, [`CanvasError::Length`] when `rgba` is not
    /// `width * height * 4` bytes.
    pub fn new(width: u32, height: u32, rgba: &'a [u8]) -> Result<Self, CanvasError> {
        if width == 0 || height == 0 {
            return Err(CanvasError::Empty);
        }
        // u32 * u32 fits in u64; the factor 4 may not
        let expected = (u64::from(width) * u64::from(height)).saturating_mul(4);
        let found = rgba.len() as u64;
        if found != expected {
            return Err(CanvasError::Length { expected, found });
        }
        Ok(Self {
            width,
            height,
            rgba,
        })
    }

    #[inline]
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    #[inline]
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    fn at(&self, col: u32, row: u32) -> Rgba {
        let i = (row as usize * self.width as usize + col as usize) * 4;
        [
            self.rgba[i],
            self.rgba[i + 1],
            self.rgba[i + 2],
            self.rgba[i + 3],
        ]
    }
}

/// `n / d` to the nearest whole number, a half up.
const fn nearest(n: u32, d: u32) -> u32 {
    (2 * n + d) / (2 * d)
}

/// `s` over `d`, both with straight alpha.
#[allow(clippy::cast_possible_truncation)]
fn over(s: Rgba, d: Rgba) -> Rgba {
    let (sa, da) = (u32::from(s[3]), u32::from(d[3]));
    // the weights of the two colours, and their sum: the new alpha, all in units of 1/255²
    let (ws, wd) = (sa * 255, da * (255 - sa));
    let a = ws + wd;
    if a == 0 {
        return [0; 4];
    }
    let mix = |i: usize| nearest(u32::from(s[i]) * ws + u32::from(d[i]) * wd, a) as u8;
    [mix(0), mix(1), mix(2), nearest(a, 255) as u8]
}

/// A picture that panels, borders, stripes and images are painted into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiCanvas {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl UiCanvas {
    /// A canvas with every pixel `background` (`[0; 4]` for a layer to put over something else).
    ///
    /// # Errors
    /// [`CanvasError::Empty`] for a side of 0, [`CanvasError::TooLarge`] for a side over
    /// [`MAX_CANVAS_SIDE`].
    pub fn new(width: u32, height: u32, background: Rgba) -> Result<Self, CanvasError> {
        Self::check(width, height)?;
        Ok(Self {
            width,
            height,
            rgba: background.repeat(width as usize * height as usize),
        })
    }

    /// A canvas that starts as a picture already made, rows top first.
    ///
    /// # Errors
    /// As [`UiCanvas::new`], and [`CanvasError::Length`] when `rgba` is not `width * height * 4`
    /// bytes.
    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self, CanvasError> {
        Self::check(width, height)?;
        ImageView::new(width, height, &rgba)?;
        Ok(Self {
            width,
            height,
            rgba,
        })
    }

    const fn check(width: u32, height: u32) -> Result<(), CanvasError> {
        if width == 0 || height == 0 {
            return Err(CanvasError::Empty);
        }
        if width > MAX_CANVAS_SIDE || height > MAX_CANVAS_SIDE {
            return Err(CanvasError::TooLarge);
        }
        Ok(())
    }

    #[inline]
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    #[inline]
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// The pixels, 4 bytes each, rows top first.
    #[inline]
    #[must_use]
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    /// The canvas as an image, to paint on another canvas.
    #[inline]
    #[must_use]
    pub fn view(&self) -> ImageView<'_> {
        ImageView {
            width: self.width,
            height: self.height,
            rgba: &self.rgba,
        }
    }

    /// The colour of a pixel, `None` outside the canvas.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> Option<Rgba> {
        (x < self.width && y < self.height).then(|| self.view().at(x, y))
    }

    /// Every pixel of `r`.
    pub fn fill(&mut self, r: PixelRect, colour: Rgba) {
        self.paint(r, |_, _| colour);
    }

    /// The outermost `thickness` pixels of `r` on each side, inside `r`. A border at least half as
    /// thick as the shorter side fills `r`.
    pub fn border(&mut self, r: PixelRect, thickness: u32, colour: Rgba) {
        let t = u64::from(thickness);
        let (w, h) = (u64::from(r.width), u64::from(r.height));
        if 2 * t >= w.min(h) {
            self.fill(r, colour);
            return;
        }
        let inner_h = r.height - 2 * thickness;
        let (low, right) = (r.height - thickness, r.width - thickness);
        // the two rows of full width, then the sides between them: no pixel twice
        for (dx, dy, w, h) in [
            (0, 0, r.width, thickness),
            (0, low, r.width, thickness),
            (0, thickness, thickness, inner_h),
            (right, thickness, thickness, inner_h),
        ] {
            let part =
                |origin: i32, offset: u32| i32::try_from(i64::from(origin) + i64::from(offset));
            // a side that starts beyond the i32 range is beyond every canvas
            if let (Ok(x), Ok(y)) = (part(r.x, dx), part(r.y, dy)) {
                self.fill(PixelRect::new(x, y, w, h), colour);
            }
        }
    }

    /// `r` in diagonal stripes that rise to the right, `first` and `second` by turns from the
    /// top-left corner of `r`, each `stripe` pixels wide measured across the stripe. A pixel has the
    /// colour of the stripe its centre lies in. A `stripe` of 0 paints nothing.
    pub fn stripes(&mut self, r: PixelRect, stripe: u32, first: Rgba, second: Rgba) {
        if stripe == 0 {
            return;
        }
        // the centre of column c, row k is (c + k + 1) / √2 from the corner across the stripes,
        // so it lies in stripe ⌊n / (s √2)⌋ with n = c + k + 1: the largest i with 2 s² i² <= n²
        // (√2 is irrational: no centre lies on an edge)
        let side = 2 * u128::from(stripe) * u128::from(stripe);
        // n is the same along a diagonal, so the root is taken once for each diagonal the canvas
        // can show: they start at the first column and row of r that are not cut off
        let cut = |from: i32| u64::from(from.min(0).unsigned_abs());
        let start = cut(r.x) + cut(r.y);
        let diagonals: Vec<Rgba> = (0..u64::from(self.width) + u64::from(self.height))
            .map(|i| {
                let n = u128::from(start + i) + 1;
                if isqrt(n * n / side).is_multiple_of(2) {
                    first
                } else {
                    second
                }
            })
            .collect();
        #[allow(clippy::cast_possible_truncation)] // under the length of diagonals
        self.paint(r, |col, row| {
            diagonals[(u64::from(col) + u64::from(row) - start) as usize]
        });
    }

    /// `image` with its top-left pixel at (`x`, `y`), each of its pixels `scale` by `scale` pixels,
    /// `mirrored` left to right if asked. A `scale` of 0 paints nothing.
    pub fn image(&mut self, image: ImageView<'_>, x: i32, y: i32, scale: u32, mirrored: bool) {
        if scale == 0 {
            return;
        }
        // a side beyond u32 is cut at u32::MAX, far outside every canvas
        let r = PixelRect::new(
            x,
            y,
            image.width.saturating_mul(scale),
            image.height.saturating_mul(scale),
        );
        self.paint(r, |col, row| {
            let c = col / scale;
            let c = if mirrored { image.width - 1 - c } else { c };
            image.at(c, row / scale)
        });
    }

    /// Lays `ink` over `r`, its alpha scaled at each pixel by `values` (255 is all of it), one byte
    /// for each pixel of `r`, rows top first.
    #[cfg(feature = "font")]
    #[allow(clippy::cast_possible_truncation)] // at most 255
    pub(crate) fn coverage(&mut self, r: PixelRect, values: &[u8], ink: Rgba) {
        debug_assert_eq!(values.len(), r.width as usize * r.height as usize);
        self.paint(r, |col, row| {
            let v = values[row as usize * r.width as usize + col as usize];
            let alpha = nearest(u32::from(ink[3]) * u32::from(v), 255) as u8;
            [ink[0], ink[1], ink[2], alpha]
        });
    }

    /// Lays `colour(column, row)`, counted from the top-left of `r`, over each pixel of `r` that is
    /// on the canvas.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn paint(&mut self, r: PixelRect, colour: impl Fn(u32, u32) -> Rgba) {
        let (left, top) = (i64::from(r.x), i64::from(r.y));
        // both ends lie in 0..=side, so the casts to u32 and usize are exact
        let cut = |from: i64, len: u32, side: u32| {
            let side = i64::from(side);
            (from.clamp(0, side), (from + i64::from(len)).clamp(0, side))
        };
        let (x0, x1) = cut(left, r.width, self.width);
        let (y0, y1) = cut(top, r.height, self.height);
        if x0 == x1 {
            return;
        }
        let stride = self.width as usize * 4;
        for y in y0..y1 {
            let start = y as usize * stride;
            let line = &mut self.rgba[start + x0 as usize * 4..start + x1 as usize * 4];
            for (px, x) in line.chunks_exact_mut(4).zip(x0..) {
                let c = over(
                    colour((x - left) as u32, (y - top) as u32),
                    [px[0], px[1], px[2], px[3]],
                );
                px.copy_from_slice(&c);
            }
        }
    }
}

/// The whole part of the square root.
const fn isqrt(n: u128) -> u128 {
    if n == 0 {
        return 0;
    }
    // n / 2 + 1 is at or above the root, and Newton's step from above falls until its whole part
    let mut x = n / 2 + 1;
    loop {
        let next = u128::midpoint(x, n / x);
        if next >= x {
            return x;
        }
        x = next;
    }
}

/// The line's fields are public, so its bytes are checked against its size as in [`ImageView::new`].
#[cfg(feature = "font")]
impl<'a> TryFrom<&'a crate::text_atlas::LineImage> for ImageView<'a> {
    type Error = CanvasError;

    fn try_from(l: &'a crate::text_atlas::LineImage) -> Result<Self, CanvasError> {
        Self::new(l.width, l.height, &l.rgba)
    }
}
