//! Scalar fields for the 2D renderer: a grid of values, blobs added to it, and the rule that
//! turns a value into coverage. The renderer draws a field as one filled shape with one
//! outline (`wasm2d::Renderer2D::field_draw`); this module is the same arithmetic on every
//! target, so the shape is tested natively.
//!
//! Texel `(i, j)` has its centre at `origin + (i + 1/2, j + 1/2) * texel`; row 0 is the lowest
//! `y`. A blob of radius `R` and height `peak` adds `peak * (1 - r²/R²)²` within `r < R`
//! (smooth at the rim, no square root). A value `v` is covered by
//! `clamp((v - level) / soft + 1/2, 0, 1)`: half at the level, a ramp `soft` wide. So one blob
//! is covered inside the radius `R * sqrt(1 - sqrt(level / peak))`, and two blobs join when
//! the sum between them reaches the level.

/// A grid of values over a rectangle of the plane.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    w: usize,
    h: usize,
    origin: [f32; 2],
    texel: f32,
    values: Vec<f32>,
}

impl Field {
    /// A field of `w` by `h` texels of side `texel` whose lower left corner is `origin`, all
    /// zero. `None` for an empty grid or a texel that is not positive and finite.
    #[must_use]
    pub fn new(w: usize, h: usize, origin: [f32; 2], texel: f32) -> Option<Self> {
        let cells = w.checked_mul(h)?;
        (cells > 0 && texel.is_finite() && texel > 0.0).then(|| Self {
            w,
            h,
            origin,
            texel,
            values: vec![0.0; cells],
        })
    }

    /// The grid's width and height in texels.
    #[must_use]
    pub const fn size(&self) -> (usize, usize) {
        (self.w, self.h)
    }

    /// Sets every value to zero.
    pub fn clear(&mut self) {
        self.values.fill(0.0);
    }

    /// Adds a blob at `at`: `peak * (1 - r²/R²)²` at the texel centres within `radius`.
    pub fn splat(&mut self, at: [f32; 2], radius: f32, peak: f32) {
        self.splat_affine(at, [[radius, 0.0], [0.0, radius]], peak);
    }

    /// Adds a blob shaped by `m`: the image of the unit disc under `d = m q`, with
    /// `peak * (1 - |q|²)²` at the texel centres inside it. So `m = [[R, 0], [0, R]]` is
    /// [`Self::splat`], and `m = F * R` is a round blob carried by the deformation `F`: an
    /// ellipse of area `|det m| pi`. A singular or non-finite `m` adds nothing.
    pub fn splat_affine(&mut self, at: [f32; 2], m: [[f32; 2]; 2], peak: f32) {
        let det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
        if !(det.abs() > 0.0 && det.is_finite()) {
            return;
        }
        // q = m⁻¹ d
        let inv = [
            [m[1][1] / det, -m[0][1] / det],
            [-m[1][0] / det, m[0][0] / det],
        ];
        // the ellipse's half extent on each axis: the length of that row of m
        let reach = [
            (m[0][0] * m[0][0] + m[0][1] * m[0][1]).sqrt(),
            (m[1][0] * m[1][0] + m[1][1] * m[1][1]).sqrt(),
        ];
        // the texel centres within the reach, by axis
        let span = |c: f32, r: f32, o: f32, n: usize| {
            let lo = ((c - r - o) / self.texel - 0.5).ceil().max(0.0);
            let hi = ((c + r - o) / self.texel - 0.5).floor();
            if !(hi >= lo) {
                return 0..0;
            }
            (lo as usize)..((hi as usize).saturating_add(1)).min(n)
        };
        for j in span(at[1], reach[1], self.origin[1], self.h) {
            let dy = self.origin[1] + (j as f32 + 0.5) * self.texel - at[1];
            for i in span(at[0], reach[0], self.origin[0], self.w) {
                let dx = self.origin[0] + (i as f32 + 0.5) * self.texel - at[0];
                let q = [
                    inv[0][0] * dx + inv[0][1] * dy,
                    inv[1][0] * dx + inv[1][1] * dy,
                ];
                let s = 1.0 - (q[0] * q[0] + q[1] * q[1]);
                if s > 0.0 {
                    self.values[j * self.w + i] += peak * s * s;
                }
            }
        }
    }

    /// The values as bytes, row 0 first: `round(clamp(v, 0, 1) * 255)`.
    #[must_use]
    pub fn bytes(&self) -> Vec<u8> {
        self.values
            .iter()
            .map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
            .collect()
    }
}

/// The value of a `w` by `h` grid of bytes at `(u, v)` in `0..=1` across it, as a renderer's
/// linear filter reads it: texel centres hold their own value, the edge texels extend outward.
///
/// # Panics
/// `bytes` is shorter than `w * h`, or the grid is empty.
#[must_use]
pub fn sample(bytes: &[u8], w: usize, h: usize, u: f32, v: f32) -> f32 {
    let axis = |t: f32, n: usize| {
        let x = (t * n as f32 - 0.5).clamp(0.0, (n - 1) as f32);
        let i = (x.floor() as usize).min(n - 1);
        (i, (i + 1).min(n - 1), x - i as f32)
    };
    let (i0, i1, fx) = axis(u, w);
    let (j0, j1, fy) = axis(v, h);
    let at = |i: usize, j: usize| f32::from(bytes[j * w + i]) / 255.0;
    let low = at(i0, j0) + (at(i1, j0) - at(i0, j0)) * fx;
    let high = at(i0, j1) + (at(i1, j1) - at(i0, j1)) * fx;
    low + (high - low) * fy
}

/// How much of a point with value `value` is covered: half at `level`, a ramp `soft` wide.
#[must_use]
pub fn coverage(value: f32, level: f32, soft: f32) -> f32 {
    ((value - level) / soft + 0.5).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const N: usize = 64;
    const R: f32 = 20.0;
    const LEVEL: f32 = 0.36;
    const SOFT: f32 = 0.02;

    /// the covered area and its centroid, by `sub` points a texel side
    fn covered(field: &Field, sub: usize) -> (f32, [f32; 2]) {
        let bytes = field.bytes();
        let step = 1.0 / (N * sub) as f32;
        let (mut area, mut cx, mut cy) = (0.0f64, 0.0f64, 0.0f64);
        for j in 0..N * sub {
            for i in 0..N * sub {
                let (u, v) = ((i as f32 + 0.5) * step, (j as f32 + 0.5) * step);
                let c = f64::from(coverage(sample(&bytes, N, N, u, v), LEVEL, SOFT));
                area += c;
                cx += c * f64::from(u);
                cy += c * f64::from(v);
            }
        }
        let cell = f64::from(step * N as f32).powi(2);
        (
            (area * cell) as f32,
            [(cx / area) as f32 * N as f32, (cy / area) as f32 * N as f32],
        )
    }

    #[test]
    fn one_blob_is_covered_inside_its_level_radius() {
        let mut field = Field::new(N, N, [0.0, 0.0], 1.0).unwrap();
        let at = [26.0, 39.0];
        field.splat(at, R, 1.0);
        // peak (1 - r²/R²)² = level at r = R sqrt(1 - sqrt(level)) = 20 sqrt(0.4)
        let r = R * (1.0 - LEVEL.sqrt()).sqrt();
        let exact = core::f32::consts::PI * r * r;
        // the value is off by at most the linear filter's error (texel²/8 times the second
        // derivative, at most 8/R², on each axis) plus half a byte; the rim moves by that over
        // the slope 4 r/R² (1 - r²/R²); the sum over points moves it by at most half a point's
        // diagonal; the ramp is symmetric about the level, its curvature term under 0.01
        let value = 2.0 * (1.0 / 8.0) * (8.0 / (R * R)) + 0.5 / 255.0;
        let slope = 4.0 * r / (R * R) * (1.0 - r * r / (R * R));
        let sub = 4;
        let rim = value / slope + 0.5 * core::f32::consts::SQRT_2 / sub as f32 + 0.01;
        let bound = 2.0 * core::f32::consts::PI * r * rim;
        let (area, centre) = covered(&field, sub);
        assert!(
            (area - exact).abs() <= bound,
            "area {area}, exact {exact}, bound {bound}"
        );
        assert!(
            bound < 0.06 * exact,
            "the bound {bound} says little of {exact}"
        );
        // a blob is symmetric about its centre, and so is the grid about a texel corner
        for k in 0..2 {
            assert!(
                (centre[k] - at[k]).abs() <= rim,
                "centre {centre:?} of {at:?}"
            );
        }
    }

    #[test]
    fn a_carried_blob_is_the_ellipse_of_its_matrix() {
        // a round blob of radius 14 stretched 1.8 along a line turned 30° and squeezed 1/1.8
        // across it: m = Rot diag(25.2, 14/1.8) Rotᵀ, det m = 196
        let (c, sn) = (0.75f32.sqrt(), 0.5f32);
        let (a, b) = (25.2f32, 14.0 / 1.8);
        let m = [
            [a * c * c + b * sn * sn, (a - b) * c * sn],
            [(a - b) * c * sn, a * sn * sn + b * c * c],
        ];
        let mut field = Field::new(N, N, [0.0, 0.0], 1.0).unwrap();
        let at = [32.0, 32.0];
        field.splat_affine(at, m, 1.0);
        // covered where (1 - |q|²)² >= level: |q|² <= 1 - sqrt(level) = 0.4, an ellipse of
        // semi-axes a sqrt(0.4) and b sqrt(0.4): area pi a b 0.4. The rim moves by the value's
        // error over the slope, each at its worst (second derivative at most 8/b² across the
        // short axis, slope 4 sqrt(0.4) 0.6 / a along the long one), plus the points' half
        // diagonal
        let exact = core::f32::consts::PI * a * b * 0.4;
        let sub = 4;
        let value = 2.0 * (1.0 / 8.0) * (8.0 / (b * b)) + 0.5 / 255.0;
        let slope = 4.0 * 0.4f32.sqrt() * 0.6 / a;
        let rim = value / slope + 0.5 * core::f32::consts::SQRT_2 / sub as f32 + 0.01;
        // the perimeter is under 2 pi times the long semi-axis
        let bound = 2.0 * core::f32::consts::PI * a * 0.4f32.sqrt() * rim;
        let (area, centre) = covered(&field, sub);
        assert!(
            (area - exact).abs() <= bound,
            "area {area}, exact {exact}, bound {bound}"
        );
        assert!(bound < 0.5 * exact);
        for k in 0..2 {
            assert!((centre[k] - at[k]).abs() <= rim, "centre {centre:?}");
        }
        // along the long axis it reaches a sqrt(0.4) = 15.9, across it b sqrt(0.4) = 4.9
        let bytes = field.bytes();
        let cover = |d: f32, along: bool| {
            let dir = if along { [c, sn] } else { [-sn, c] };
            let (u, v) = (
                (at[0] + d * dir[0]) / N as f32,
                (at[1] + d * dir[1]) / N as f32,
            );
            coverage(sample(&bytes, N, N, u, v), LEVEL, SOFT)
        };
        assert!((cover(13.0, true) - 1.0).abs() < f32::EPSILON);
        assert!(cover(19.0, true) < f32::EPSILON);
        assert!((cover(3.0, false) - 1.0).abs() < f32::EPSILON);
        assert!(cover(7.0, false) < f32::EPSILON);
        // the round blob is the same call
        let mut round = Field::new(N, N, [0.0, 0.0], 1.0).unwrap();
        round.splat(at, R, 0.7);
        let mut same = Field::new(N, N, [0.0, 0.0], 1.0).unwrap();
        same.splat_affine(at, [[R, 0.0], [0.0, R]], 0.7);
        assert_eq!(round, same);
        // no area, or not a number: nothing
        let mut none = Field::new(N, N, [0.0, 0.0], 1.0).unwrap();
        none.splat_affine(at, [[3.0, 6.0], [1.0, 2.0]], 1.0);
        none.splat_affine(at, [[f32::NAN, 0.0], [0.0, 1.0]], 1.0);
        none.splat_affine(at, [[f32::INFINITY, 0.0], [0.0, 1.0]], 1.0);
        assert!(none.bytes().iter().all(|v| *v == 0));
    }

    #[test]
    fn two_blobs_join_when_their_sum_between_them_reaches_the_level() {
        // between two blobs a distance d apart the sum is 2 (1 - d²/(4R²))²: it is the level
        // at d = 2R sqrt(1 - sqrt(level/2)) = 30.35; one blob alone is 0.26 there at d = 28
        let between = |d: f32| {
            let mut field = Field::new(N, N, [0.0, 0.0], 1.0).unwrap();
            field.splat([32.0 - d / 2.0, 32.0], R, 1.0);
            field.splat([32.0 + d / 2.0, 32.0], R, 1.0);
            sample(&field.bytes(), N, N, 0.5, 0.5)
        };
        let exact = |d: f32| 2.0 * (1.0 - d * d / (4.0 * R * R)).powi(2);
        for d in [28.0, 33.0] {
            let filter = 2.0 * (1.0 / 8.0) * (2.0 * 8.0 / (R * R)) + 0.5 / 255.0;
            assert!(
                (between(d) - exact(d)).abs() <= filter,
                "d {d}: {}",
                between(d)
            );
        }
        assert!((coverage(between(28.0), LEVEL, SOFT) - 1.0).abs() < f32::EPSILON);
        assert!(coverage(between(33.0), LEVEL, SOFT) < f32::EPSILON);
    }

    #[test]
    fn a_texel_centre_reads_its_own_value_and_the_edges_extend() {
        let bytes: Vec<u8> = (0..12).map(|k| k * 20).collect();
        for j in 0..3 {
            for i in 0..4 {
                let got = sample(&bytes, 4, 3, (i as f32 + 0.5) / 4.0, (j as f32 + 0.5) / 3.0);
                assert!((got - f32::from(bytes[j * 4 + i]) / 255.0).abs() < 1e-6);
            }
        }
        // halfway between two centres: their mean; beyond the last centre: the edge texel
        let mid = sample(&bytes, 4, 3, 0.25, 0.5 / 3.0);
        assert!((mid - 10.0 / 255.0).abs() < 1e-6, "{mid}");
        assert!((sample(&bytes, 4, 3, 1.0, 1.0) - 220.0 / 255.0).abs() < 1e-6);
        assert!(sample(&bytes, 4, 3, 0.0, 0.0).abs() < 1e-6);
    }

    #[test]
    fn coverage_is_a_ramp_about_the_level() {
        assert!(coverage(LEVEL - SOFT / 2.0, LEVEL, SOFT).abs() < 1e-5);
        assert!((coverage(LEVEL, LEVEL, SOFT) - 0.5).abs() < 1e-6);
        assert!((coverage(LEVEL + SOFT / 2.0, LEVEL, SOFT) - 1.0).abs() < 1e-5);
        assert!((coverage(LEVEL + SOFT / 4.0, LEVEL, SOFT) - 0.75).abs() < 1e-5);
        assert!(coverage(0.0, LEVEL, SOFT).abs() < f32::EPSILON);
    }

    #[test]
    fn bytes_round_and_stop_at_one_and_the_grid_keeps_its_rows() {
        let mut field = Field::new(3, 2, [10.0, 20.0], 2.0).unwrap();
        assert_eq!(field.size(), (3, 2));
        // texel (2, 1) has its centre at (15, 23): a blob there of radius 1 touches it alone
        field.splat([15.0, 23.0], 1.0, 0.5);
        assert_eq!(field.bytes(), [0, 0, 0, 0, 0, 128]);
        field.splat([15.0, 23.0], 1.0, 3.0);
        assert_eq!(field.bytes()[5], 255);
        // off the grid, or with no radius: nothing
        field.clear();
        field.splat([-50.0, 0.0], 3.0, 1.0);
        field.splat([15.0, 23.0], 0.0, 1.0);
        field.splat([15.0, 23.0], f32::NAN, 1.0);
        assert_eq!(field.bytes(), [0; 6]);
        assert!(Field::new(0, 4, [0.0, 0.0], 1.0).is_none());
        assert!(Field::new(4, 4, [0.0, 0.0], 0.0).is_none());
        assert!(Field::new(4, 4, [0.0, 0.0], f32::INFINITY).is_none());
    }
}
