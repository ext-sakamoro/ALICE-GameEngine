//! Drawing a posed VRM primitive into an offscreen image with a two-tone (toon) shader.
//!
//! The vertices come already posed ([`crate::vrm_pose::VrmPose::posed_positions`]), so the
//! skinning and the morph targets are the CPU's, one implementation for both the image and
//! anything that hashes or compares the pose. The shader is `MToon` 1.0's shading:
//! `s = dot(normal, light) + shift`, `t = clamp((s + 1 - toony) / (2 - 2 toony), 0, 1)` (a step at
//! `s = 0` when toony is 1), colour = `mix(shade, base, t)`. A part may carry a [`FacePaint`]:
//! 2D shapes (ellipses and strokes) on a plane in front of the face, evaluated per fragment as
//! signed distances, so eyes, brows and a mouth are laws on the surface rather than meshes, and
//! an expression is a change of the shapes' numbers. A part may also carry a [`Surface`]: UVs, a
//! base-colour and a shade texture (multiplying the base and shade colours, as `MToon` 1.0's
//! `baseColorTexture` and `shadeMultiplyTexture`), a UV transform (`KHR_texture_transform`) and
//! an alpha mode (opaque, mask with a cutoff, or blend). [`toon_wgsl`] is plain text (validated
//! by naga in the tests); the renderer is behind the `gpu` feature.
//!
//! [`ToonTerms`] add, per part, what a toon material may carry beyond that: culling of the back
//! faces, and a [`Rim`] light, where the surface turns away from the viewer:
//! `f = pow(1 - |n . v|, power)`, a ramp from `border - blur / 2` to `border + blur / 2` (widened
//! by `fwidth(f) * antialias`), times the lit factor by the shadow mask, coloured by the rim colour
//! (times a mask texture, and mixed toward colour * base by the albedo mix) and added in linear
//! light. The outline may take the base colour, unshaded, in place of its lighting mix. An
//! [`AlphaMask`] sets or changes the alpha from a separate image's red channel:
//! `k = clamp(r * scale + value, 0, 1)` (r decoded from sRGB when the image is sRGB-encoded), the
//! alpha becoming `k`, `a * k`, `clamp(a + k)` or `clamp(a - k)`; a cutout and a blend both use
//! the alpha after the mask. With `linear_light` the surface is shaded in linear light: the
//! colours and the textures decoded from sRGB (each on its own, `decode(colour) * decode(texel)`),
//! the toon mix and the rim in linear light, the result encoded once; the outline is drawn as
//! without it. Without terms a part is drawn as before: both faces, no rim, the outline's lighting
//! mix, the base colour's alpha, the toon mix of the encoded values. A per-vertex `receive`
//! attenuation (0..=1, the light the scene's shape lets through, see `vrm_occlusion`) scales the
//! half-Lambert term `h = (dot(n, l) + 1) / 2` before the ramp, as `h * a`; at 1 the shading is
//! unchanged.
//!
//! The renderer draws one sample per pixel unless told 4 ([`ToonRenderer::set_samples`]):
//! multisampled edges, the fragment shaded once per pixel and the samples averaged.

/// The WGSL of the toon pipeline: `vs_main` / `fs_main` for the surface and `vs_outline` /
/// `fs_outline` for its inverted-hull outline, one uniform block at group 0
#[must_use]
#[allow(clippy::too_many_lines)] // the shader's text
pub const fn toon_wgsl() -> &'static str {
    r"
struct Params {
    view_proj: mat4x4<f32>,
    base_color: vec4<f32>,
    shade_color: vec4<f32>,
    // xyz: the direction towards the light; w: the shading shift
    light: vec4<f32>,
    // x: the shading toony factor (0..=1)
    shading: vec4<f32>,
    // x: outline width, y: mode (0 none, 1 world, 2 screen), z: lighting mix, w: image aspect
    outline: vec4<f32>,
    // rgb: outline colour
    outline_color: vec4<f32>,
    // x: base texture present, y: shade texture present, z: alpha mode (0 opaque, 1 mask,
    // 2 blend), w: the mask's cutoff
    surface: vec4<f32>,
    // xy: UV offset, zw: UV scale
    uv_a: vec4<f32>,
    // x: UV rotation (radians)
    uv_b: vec4<f32>,
    // the inverse of view_proj (a fragment's view ray)
    inv_view_proj: mat4x4<f32>,
    // xy: the image size in pixels
    viewport: vec4<f32>,
    // rim: rgb colour, a strength
    rim_color: vec4<f32>,
    // x: Fresnel power, y: border, z: blur, w: shadow mask (0..=1)
    rim: vec4<f32>,
    // x: albedo mix, y: antialias, z: 1 = no rim on back faces, w: 1 = rim on
    rim_b: vec4<f32>,
    // x: 1 = the outline colour times the base colour (unshaded) in place of the lighting mix
    outline_b: vec4<f32>,
    // the alpha mask: x mode (0 none, 1 replace, 2 multiply, 3 add, 4 subtract), y scale,
    // z value, w 1 = the mask's red is sRGB-encoded
    alpha_mask: vec4<f32>,
    // x: 1 = shade in linear light (colours and textures decoded, the result encoded once)
    light_b: vec4<f32>,
    // world -> face plane: xy are the paint coordinates, z the depth along the face's forward
    to_face: mat4x4<f32>,
    // x: the number of shapes, y: the least face depth that is painted
    paint: vec4<f32>,
    // 3 vec4 per shape: (kind, p0.x, p0.y, p1.x), (p1.y, p2.x, p2.y, half width), colour
    shapes: array<vec4<f32>, 96>,
};

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var base_tex: texture_2d<f32>;
@group(0) @binding(2) var shade_tex: texture_2d<f32>;
@group(0) @binding(3) var samp: sampler;
@group(0) @binding(4) var rim_tex: texture_2d<f32>;
@group(0) @binding(5) var alpha_mask_tex: texture_2d<f32>;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    // the light received (1 without a receive term)
    @location(3) receive: f32,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) world: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) receive: f32,
};

@vertex
fn vs_main(v: VsIn) -> VsOut {
    var out: VsOut;
    out.clip = params.view_proj * vec4<f32>(v.position, 1.0);
    out.normal = v.normal;
    out.world = v.position;
    out.uv = v.uv;
    out.receive = v.receive;
    return out;
}

// KHR_texture_transform: offset + rotation(scale * uv), the rotation as the extension writes it
fn uv_of(uv: vec2<f32>) -> vec2<f32> {
    let s = uv * params.uv_a.zw;
    let c = cos(params.uv_b.x);
    let n = sin(params.uv_b.x);
    return params.uv_a.xy + vec2<f32>(c * s.x + n * s.y, -n * s.x + c * s.y);
}

// the lit and the shaded colour of a fragment: the colours times their textures (always sampled,
// in uniform control flow; a part without a texture samples a white texel), as encoded values or,
// with `linear`, each decoded from sRGB before the product (the alpha as it is)
fn colours_in(uv: vec2<f32>, linear: bool) -> array<vec4<f32>, 2> {
    let t = uv_of(uv);
    let b = select(vec4<f32>(1.0), textureSample(base_tex, samp, t), params.surface.x > 0.5);
    let h = select(vec4<f32>(1.0), textureSample(shade_tex, samp, t), params.surface.y > 0.5);
    if (linear) {
        return array<vec4<f32>, 2>(
            vec4<f32>(to_linear(params.base_color.rgb) * to_linear(b.rgb), params.base_color.a * b.a),
            vec4<f32>(to_linear(params.shade_color.rgb) * to_linear(h.rgb), params.shade_color.a * h.a),
        );
    }
    return array<vec4<f32>, 2>(params.base_color * b, params.shade_color * h);
}

fn colours(uv: vec2<f32>) -> array<vec4<f32>, 2> {
    return colours_in(uv, false);
}

// The outline hull: the surface pushed out along its normal, drawn with front faces culled
// (MToon 1.0): in world mode by the width in model units, in screen mode by the width as a
// fraction of the image height, in the direction the normal points on screen
@vertex
fn vs_outline(v: VsIn) -> VsOut {
    var out: VsOut;
    let n = normalize(v.normal);
    let width = params.outline.x;
    if (params.outline.y < 1.5) {
        out.clip = params.view_proj * vec4<f32>(v.position + n * width, 1.0);
    } else {
        let c = params.view_proj * vec4<f32>(v.position, 1.0);
        let aspect = params.outline.w;
        // the normal's direction in clip space (as UniVRM's MToon takes it)
        let nc = (params.view_proj * vec4<f32>(n, 0.0)).xy;
        let len = length(nc);
        var dir = vec2<f32>(0.0, 0.0);
        if (len > 0.0) {
            dir = nc / len;
        }
        // NDC spans 2 over the image height; x is divided by the aspect so a width across is the
        // same number of pixels as one up; times w, so the width holds at any depth
        let off = dir * (2.0 * width) * vec2<f32>(1.0 / aspect, 1.0);
        out.clip = vec4<f32>(c.xy + off * c.w, c.zw);
    }
    out.normal = v.normal;
    out.world = v.position;
    out.uv = v.uv;
    out.receive = v.receive;
    return out;
}

fn segment(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let ab = b - a;
    let h = clamp(dot(p - a, ab) / max(dot(ab, ab), 1e-12), 0.0, 1.0);
    return length(p - a - ab * h);
}

fn bez(a: vec2<f32>, b: vec2<f32>, c: vec2<f32>, t: f32) -> vec2<f32> {
    let u = 1.0 - t;
    return u * u * a + 2.0 * u * t * b + t * t * c;
}

// signed distance of shape i at p (negative inside)
fn shape_distance(i: u32, p: vec2<f32>) -> f32 {
    let s0 = params.shapes[3u * i];
    let s1 = params.shapes[3u * i + 1u];
    if (s0.x < 0.5) {
        // ellipse: centre s0.yz, radii (s0.w, s1.x); the sign is exact
        let r = vec2<f32>(s0.w, s1.x);
        return (length((p - s0.yz) / r) - 1.0) * min(r.x, r.y);
    }
    // stroke: the quadratic curve a = s0.yz, b = (s0.w, s1.x), c = s1.yz, sampled at 9 points
    let a = s0.yz;
    let b = vec2<f32>(s0.w, s1.x);
    let c = s1.yz;
    var d = 1e9;
    var prev = a;
    for (var k = 1u; k <= 8u; k = k + 1u) {
        let next = bez(a, b, c, f32(k) / 8.0);
        d = min(d, segment(p, prev, next));
        prev = next;
    }
    return d - s1.w;
}

// the lit factor at a normal (MToon 1.0 shading): 0 in shade, 1 lit
fn lit_factor(normal: vec3<f32>) -> f32 {
    return ramp(dot(normalize(normal), normalize(params.light.xyz)) + params.light.w);
}

// the lit factor with the received light a: the half-Lambert h = (dot + 1) / 2 scaled to h a
// before the ramp (the same as lit_factor at a = 1)
fn lit_factor_received(normal: vec3<f32>, a: f32) -> f32 {
    if (a >= 1.0) {
        return lit_factor(normal);
    }
    let h = clamp(dot(normalize(normal), normalize(params.light.xyz)) * 0.5 + 0.5, 0.0, 1.0) * a;
    return ramp(2.0 * h - 1.0 + params.light.w);
}

// MToon's ramp of s = dot(n, l) + shift by the toony factor
fn ramp(s: f32) -> f32 {
    let toony = params.shading.x;
    let width = 2.0 - 2.0 * toony;
    if (width <= 0.0) {
        return select(0.0, 1.0, s >= 0.0);
    }
    return clamp((s + 1.0 - toony) / width, 0.0, 1.0);
}

// the surface's toon colour between its shaded and lit colours at a lit factor
fn toon_at(t: f32, c: array<vec4<f32>, 2>) -> vec4<f32> {
    return vec4<f32>(mix(c[1].rgb, c[0].rgb, t), c[0].a);
}

// the surface's toon colour at a normal between its shaded and lit colours
fn toon(normal: vec3<f32>, c: array<vec4<f32>, 2>) -> vec4<f32> {
    return toon_at(lit_factor(normal), c);
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
}

fn to_srgb(c: vec3<f32>) -> vec3<f32> {
    return select(1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3<f32>(0.0031308));
}

// 1 - |n . v| to the Fresnel power, v the direction from the fragment toward the viewer
fn rim_fresnel(f: VsOut) -> f32 {
    let ndc = vec2<f32>(2.0 * f.clip.x / params.viewport.x - 1.0, 1.0 - 2.0 * f.clip.y / params.viewport.y);
    let near = params.inv_view_proj * vec4<f32>(ndc, 0.0, 1.0);
    let v = normalize(near.xyz / near.w - f.world);
    return pow(clamp(1.0 - abs(dot(normalize(f.normal), v)), 0.0, 1.0), params.rim.x);
}

// the rim's light in linear light, to add to a colour in linear light (none without a rim, or on
// a back face when the rim skips them); albedo is the base colour in linear light
fn rim_light(albedo: vec3<f32>, fres: f32, fw: f32, m: vec4<f32>, lit: f32, front: bool) -> vec3<f32> {
    if (params.rim_b.w < 0.5 || (params.rim_b.z > 0.5 && !front)) {
        return vec3<f32>(0.0);
    }
    let lo = clamp(params.rim.y - params.rim.z * 0.5, 0.0, 1.0);
    let hi = clamp(params.rim.y + params.rim.z * 0.5, 0.0, 1.0);
    var r = clamp((fres - lo) / max(clamp(hi - lo + fw * params.rim_b.y, 0.0, 1.0), 0.0001), 0.0, 1.0);
    r = mix(r, r * lit, params.rim.w);
    var col = to_linear(params.rim_color.rgb) * to_linear(m.rgb);
    col = mix(col, col * albedo, params.rim_b.x);
    return col * (params.rim_color.a * m.a * r);
}

// the colour (encoded) with the rim added in linear light (unchanged without a rim, or on a back
// face when the rim skips them)
fn add_rim(rgb: vec3<f32>, albedo: vec3<f32>, fres: f32, fw: f32, m: vec4<f32>, lit: f32, front: bool) -> vec3<f32> {
    if (params.rim_b.w < 0.5 || (params.rim_b.z > 0.5 && !front)) {
        return rgb;
    }
    return to_srgb(to_linear(rgb) + rim_light(to_linear(albedo), fres, fw, m, lit, front));
}

// the base colour's alpha after the alpha mask (unchanged without one); m is the mask's red
fn masked_alpha(a: f32, m: f32) -> f32 {
    let mode = params.alpha_mask.x;
    if (mode < 0.5) {
        return a;
    }
    let r = select(m, to_linear(vec3<f32>(m)).x, params.alpha_mask.w > 0.5);
    let k = clamp(r * params.alpha_mask.y + params.alpha_mask.z, 0.0, 1.0);
    if (mode < 1.5) {
        return k;
    }
    if (mode < 2.5) {
        return a * k;
    }
    if (mode < 3.5) {
        return clamp(a + k, 0.0, 1.0);
    }
    return clamp(a - k, 0.0, 1.0);
}

// the outline colour, tinted by the surface's lit colour by the lighting mix
@fragment
fn fs_outline(f: VsOut) -> @location(0) vec4<f32> {
    let c0 = colours(f.uv);
    let alpha = masked_alpha(c0[0].a, textureSample(alpha_mask_tex, samp, uv_of(f.uv)).r);
    if (params.surface.z > 0.5 && params.surface.z < 1.5 && alpha < params.surface.w) {
        discard;
    }
    let lit = toon(f.normal, c0).rgb;
    var c = params.outline_color.rgb * mix(vec3<f32>(1.0, 1.0, 1.0), lit, params.outline.z);
    if (params.outline_b.x > 0.5) {
        c = params.outline_color.rgb * c0[0].rgb;
    }
    return vec4<f32>(c, 1.0);
}

@fragment
fn fs_main(f: VsOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let linear = params.light_b.x > 0.5;
    let c0 = colours_in(f.uv, linear);
    // sampled and differentiated in uniform control flow, before any discard
    let rim_mask = textureSample(rim_tex, samp, uv_of(f.uv));
    let alpha = masked_alpha(c0[0].a, textureSample(alpha_mask_tex, samp, uv_of(f.uv)).r);
    let fres = rim_fresnel(f);
    let fw = fwidth(fres);
    // mask: below the cutoff the fragment is not drawn at all
    if (params.surface.z > 0.5 && params.surface.z < 1.5 && alpha < params.surface.w) {
        discard;
    }
    let lit = lit_factor_received(f.normal, f.receive);
    var color = vec4<f32>(toon_at(lit, c0).rgb, alpha);
    if (linear) {
        // c0 and the toon mix are in linear light: add the rim there and encode once
        let rim = rim_light(c0[0].rgb, fres, fw, rim_mask, lit, front);
        color = vec4<f32>(to_srgb(color.rgb + rim), color.a);
    } else {
        color = vec4<f32>(add_rim(color.rgb, c0[0].rgb, fres, fw, rim_mask, lit, front), color.a);
    }
    // opaque and mask draw solid; blend keeps the alpha
    if (params.surface.z < 1.5) {
        color.a = 1.0;
    }
    let count = u32(params.paint.x);
    if (count > 0u) {
        let q = (params.to_face * vec4<f32>(f.world, 1.0)).xyz;
        if (q.z >= params.paint.y) {
            // in order: a later shape is drawn over an earlier one, flat (unlit)
            for (var i = 0u; i < count; i = i + 1u) {
                if (shape_distance(i, q.xy) <= 0.0) {
                    color = params.shapes[3u * i + 2u];
                }
            }
        }
    }
    return color;
}
"
}

/// What a draw is lit and seen with
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToonParams {
    /// Column-major view-projection matrix
    pub view_proj: [f32; 16],
    /// The colour of a lit fragment
    pub base_color: [f32; 4],
    /// The colour of a fragment in shade
    pub shade_color: [f32; 4],
    /// The direction towards the light (need not be unit length)
    pub light_dir: [f32; 3],
    /// `MToon` `shadingShiftFactor`: added to `dot(normal, light)`
    pub shading_shift: f32,
    /// `MToon` `shadingToonyFactor` (0..=1): 1 is a hard step at 0, lower values a wider ramp
    pub shading_toony: f32,
    /// The colour the image is cleared to
    pub clear: [f32; 4],
}

impl ToonParams {
    /// The parameters of a material: its base colour, and its `MToon` shade colour, shift and
    /// toony (a material without `MToon` is drawn in its base colour alone: shade = base)
    #[must_use]
    pub fn from_material(
        m: &crate::vrm::Material,
        view_proj: [f32; 16],
        light_dir: [f32; 3],
        clear: [f32; 4],
    ) -> Self {
        let (shade, shift, toony) = m.mtoon.map_or(
            (
                [m.base_color[0], m.base_color[1], m.base_color[2]],
                0.0,
                1.0,
            ),
            |t| (t.shade_color, t.shading_shift, t.shading_toony),
        );
        Self {
            view_proj,
            base_color: m.base_color,
            shade_color: [shade[0], shade[1], shade[2], m.base_color[3]],
            light_dir,
            shading_shift: shift,
            shading_toony: toony,
            clear,
        }
    }
}

/// The most shapes a [`FacePaint`] holds
pub const MAX_PAINT_SHAPES: usize = 32;

/// A 2D shape of a [`FacePaint`], in face-plane coordinates
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PaintShape {
    /// The inside of an axis-aligned ellipse
    Ellipse {
        /// Centre
        center: [f32; 2],
        /// Radii along x and y (both > 0)
        radii: [f32; 2],
        /// Colour
        color: [f32; 4],
    },
    /// Every point within `half_width` of the quadratic curve from `a` through control `b` to
    /// `c` (the curve is sampled at 9 points, t = 0, 1/8, ..., 1)
    Stroke {
        /// Start
        a: [f32; 2],
        /// Control point
        b: [f32; 2],
        /// End
        c: [f32; 2],
        /// Half the width (> 0)
        half_width: f32,
        /// Colour
        color: [f32; 4],
    },
}

/// Shapes painted on a part: a fragment at world `w` is taken to the face plane by `to_face`
/// (`q = to_face * (w, 1)`), and where `q.z >= min_depth` the last shape whose signed distance
/// at `q.xy` is <= 0 gives its colour, flat (unlit)
#[derive(Debug, Clone, PartialEq)]
pub struct FacePaint {
    /// Column-major world -> face-plane matrix
    pub to_face: [f32; 16],
    /// The least face depth that is painted (keeps the back of a head clear)
    pub min_depth: f32,
    /// The shapes, drawn in order (at most [`MAX_PAINT_SHAPES`])
    pub shapes: Vec<PaintShape>,
}

/// Checks a paint: at most [`MAX_PAINT_SHAPES`] shapes, every number finite, radii and half
/// widths positive
///
/// # Errors
///
/// [`RenderError::BadPaint`]
pub fn check_paint(p: &FacePaint) -> Result<(), RenderError> {
    if p.shapes.len() > MAX_PAINT_SHAPES {
        return Err(RenderError::BadPaint(format!(
            "{} shapes, at most {MAX_PAINT_SHAPES}",
            p.shapes.len()
        )));
    }
    if !p.to_face.iter().all(|x| x.is_finite()) || !p.min_depth.is_finite() {
        return Err(RenderError::BadPaint("a non-finite matrix or depth".into()));
    }
    for (i, s) in p.shapes.iter().enumerate() {
        let (nums, size): (Vec<f32>, [f32; 2]) = match *s {
            PaintShape::Ellipse {
                center,
                radii,
                color,
            } => (
                center.iter().chain(&radii).chain(&color).copied().collect(),
                radii,
            ),
            PaintShape::Stroke {
                a,
                b,
                c,
                half_width,
                color,
            } => (
                a.iter()
                    .chain(&b)
                    .chain(&c)
                    .chain(&[half_width])
                    .chain(&color)
                    .copied()
                    .collect(),
                [half_width; 2],
            ),
        };
        if !nums.iter().all(|x| x.is_finite()) {
            return Err(RenderError::BadPaint(format!(
                "shape {i}: a non-finite number"
            )));
        }
        if size.iter().any(|&r| r <= 0.0) {
            return Err(RenderError::BadPaint(format!(
                "shape {i}: a radius or half width that is not positive"
            )));
        }
    }
    Ok(())
}

/// The uniform words of a paint (after the toon parameters): the matrix, the header and 96 vec4
fn paint_words(p: Option<&FacePaint>) -> Vec<f32> {
    let mut w = Vec::with_capacity(16 + 4 + 96 * 4);
    let identity = [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ];
    w.extend_from_slice(&p.map_or(identity, |p| p.to_face));
    #[allow(clippy::cast_precision_loss)]
    let count = p.map_or(0, |p| p.shapes.len()) as f32;
    w.extend_from_slice(&[count, p.map_or(0.0, |p| p.min_depth), 0.0, 0.0]);
    for s in p.map_or(&[][..], |p| &p.shapes[..]) {
        match *s {
            PaintShape::Ellipse {
                center,
                radii,
                color,
            } => {
                w.extend_from_slice(&[0.0, center[0], center[1], radii[0]]);
                w.extend_from_slice(&[radii[1], 0.0, 0.0, 0.0]);
                w.extend_from_slice(&color);
            }
            PaintShape::Stroke {
                a,
                b,
                c,
                half_width,
                color,
            } => {
                w.extend_from_slice(&[1.0, a[0], a[1], b[0]]);
                w.extend_from_slice(&[b[1], c[0], c[1], half_width]);
                w.extend_from_slice(&color);
            }
        }
    }
    w.resize(16 + 4 + 96 * 4, 0.0);
    w
}

/// An inverted-hull outline (`MToon` 1.0's outline)
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Outline {
    /// `World` (width in model units) or `Screen` (width as a fraction of the image height)
    pub mode: OutlineMode,
    /// The width (not negative)
    pub width: f32,
    /// The colour
    pub color: [f32; 3],
    /// How much the surface's lit colour tints the outline (0..=1): colour * mix(1, lit, this)
    pub lighting_mix: f32,
}

/// How an [`Outline`]'s width is measured
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutlineMode {
    /// In model units, so the line thins with distance
    World,
    /// As a fraction of the image height, the same at any distance
    Screen,
}

impl Outline {
    /// The outline of a material: `None` when it has no `MToon`, its mode is `none` or its width
    /// is 0
    #[must_use]
    pub fn from_material(m: &crate::vrm::Material) -> Option<Self> {
        let t = m.mtoon?;
        let mode = match t.outline_width_mode {
            crate::vrm::OutlineWidthMode::None => return None,
            crate::vrm::OutlineWidthMode::World => OutlineMode::World,
            crate::vrm::OutlineWidthMode::Screen => OutlineMode::Screen,
        };
        (t.outline_width > 0.0).then_some(Self {
            mode,
            width: t.outline_width,
            color: t.outline_color,
            lighting_mix: t.outline_lighting_mix,
        })
    }
}

fn check_outline(o: &Outline) -> Result<(), RenderError> {
    if !(o.width.is_finite() && o.width >= 0.0) {
        return Err(RenderError::BadOutline(format!("width {}", o.width)));
    }
    if !(0.0..=1.0).contains(&o.lighting_mix) {
        return Err(RenderError::BadOutline(format!(
            "lighting mix {}",
            o.lighting_mix
        )));
    }
    if !o.color.iter().all(|x| x.is_finite()) {
        return Err(RenderError::BadOutline("a non-finite colour".into()));
    }
    Ok(())
}

/// An RGBA8 image a part samples: `width` x `height` texels, rows top first (as decoded), four
/// bytes each. The bytes are taken as they are (no sRGB conversion), as the colours are
#[derive(Debug, Clone, Copy)]
pub struct ToonTexture<'a> {
    /// Texels across (1..=8192)
    pub width: u32,
    /// Texels down (1..=8192)
    pub height: u32,
    /// `width * height * 4` bytes
    pub rgba: &'a [u8],
    /// The caller's name for exactly these bytes, if any: a renderer uploads a keyed texture once
    /// and draws later parts of the same key from that upload (until `forget_textures`), so the
    /// same key must never name different bytes. `None` uploads at every draw
    pub key: Option<u64>,
}

/// A UV transform (`KHR_texture_transform`): `offset + rotation(scale * uv)`
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UvTransform {
    /// Added last
    pub offset: [f32; 2],
    /// Multiplies the UV first
    pub scale: [f32; 2],
    /// Radians, as the extension writes it
    pub rotation: f32,
}

impl UvTransform {
    /// No change
    pub const IDENTITY: Self = Self {
        offset: [0.0, 0.0],
        scale: [1.0, 1.0],
        rotation: 0.0,
    };
}

/// How a part's alpha is drawn
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AlphaMode {
    /// Solid
    Opaque,
    /// Solid where the alpha is at least the cutoff (0..=1), not drawn elsewhere
    Mask(f32),
    /// Mixed over what is behind it by its alpha; drawn after the solid parts, in their order,
    /// without writing depth
    Blend,
}

/// A part's textured surface
#[derive(Debug, Clone, Copy)]
pub struct Surface<'a> {
    /// One UV per vertex
    pub uvs: &'a [[f32; 2]],
    /// Multiplies the base colour, if any
    pub base: Option<ToonTexture<'a>>,
    /// Multiplies the shade colour, if any
    pub shade: Option<ToonTexture<'a>>,
    /// Applied to the UVs before sampling
    pub transform: UvTransform,
    /// How the base colour's alpha is drawn
    pub alpha: AlphaMode,
}

/// Checks a surface against its part's vertex count: one finite UV per vertex, each texture of
/// a size in 1..=8192 with exactly its bytes, a finite transform and a mask cutoff in 0..=1
///
/// # Errors
///
/// [`RenderError::BadSurface`]
pub fn check_surface(s: &Surface<'_>, vertices: usize) -> Result<(), RenderError> {
    if s.uvs.len() != vertices {
        return Err(RenderError::BadSurface(format!(
            "{} uvs for {vertices} vertices",
            s.uvs.len()
        )));
    }
    if !s.uvs.iter().flatten().all(|x| x.is_finite()) {
        return Err(RenderError::BadSurface("a uv that is not finite".into()));
    }
    for (name, t) in [("base", s.base), ("shade", s.shade)] {
        let Some(t) = t else { continue };
        if !(1..=8192).contains(&t.width) || !(1..=8192).contains(&t.height) {
            return Err(RenderError::BadSurface(format!(
                "{name} texture {} x {}",
                t.width, t.height
            )));
        }
        if t.rgba.len() as u64 != u64::from(t.width) * u64::from(t.height) * 4 {
            return Err(RenderError::BadSurface(format!(
                "{name} texture {} x {} with {} bytes",
                t.width,
                t.height,
                t.rgba.len()
            )));
        }
    }
    let tr = s.transform;
    if !tr
        .offset
        .iter()
        .chain(&tr.scale)
        .chain([&tr.rotation])
        .all(|x| x.is_finite())
    {
        return Err(RenderError::BadSurface(
            "a uv transform that is not finite".into(),
        ));
    }
    if let AlphaMode::Mask(c) = s.alpha {
        if !(0.0..=1.0).contains(&c) {
            return Err(RenderError::BadSurface(format!("mask cutoff {c}")));
        }
    }
    Ok(())
}

fn srgb_to_linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f32) -> u8 {
    let s = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055f32.mul_add(c.powf(1.0 / 2.4), -0.055)
    };
    // in 0..=255 after the clamp
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let v = (s.clamp(0.0, 1.0) * 255.0).round() as u8;
    v
}

/// The mip chain of an RGBA8 image (sRGB colour, linear alpha), level 0 first and every level
/// after it, down to 1 x 1: each level's texel is the mean of the 2 x 2 texels above it (the
/// last row or column repeated where a size is odd), the colour averaged in linear light.
/// Returns the bytes of all levels in order and the number of levels
#[must_use]
pub fn mip_chain(rgba: &[u8], width: u32, height: u32) -> (Vec<u8>, u32) {
    let mut out = rgba.to_vec();
    let (mut w, mut h) = (width as usize, height as usize);
    let mut level: Vec<[f32; 4]> = rgba
        .chunks_exact(4)
        .map(|p| {
            [
                srgb_to_linear(p[0]),
                srgb_to_linear(p[1]),
                srgb_to_linear(p[2]),
                f32::from(p[3]) / 255.0,
            ]
        })
        .collect();
    let mut levels = 1;
    while w > 1 || h > 1 {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let mut next = vec![[0.0f32; 4]; nw * nh];
        for y in 0..nh {
            for x in 0..nw {
                let mut acc = [0.0f32; 4];
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let sx = (2 * x + dx).min(w - 1);
                    let sy = (2 * y + dy).min(h - 1);
                    let t = level[sy * w + sx];
                    for c in 0..4 {
                        acc[c] += t[c] * 0.25;
                    }
                }
                next[y * nw + x] = acc;
            }
        }
        for t in &next {
            out.extend_from_slice(&[
                linear_to_srgb(t[0]),
                linear_to_srgb(t[1]),
                linear_to_srgb(t[2]),
                // in 0..=255 after the clamp
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                {
                    (t[3].clamp(0.0, 1.0) * 255.0).round() as u8
                },
            ]);
        }
        level = next;
        w = nw;
        h = nh;
        levels += 1;
    }
    (out, levels)
}

/// The uniform words of a surface (after the outline): presence, alpha mode and cutoff, then
/// the UV transform
fn surface_words(s: Option<&Surface<'_>>) -> [f32; 12] {
    let Some(s) = s else {
        return [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0];
    };
    let (mode, cutoff) = match s.alpha {
        AlphaMode::Opaque => (0.0, 0.0),
        AlphaMode::Mask(c) => (1.0, c),
        AlphaMode::Blend => (2.0, 0.0),
    };
    let flag = |t: Option<ToonTexture<'_>>| if t.is_some() { 1.0 } else { 0.0 };
    let tr = s.transform;
    [
        flag(s.base),
        flag(s.shade),
        mode,
        cutoff,
        tr.offset[0],
        tr.offset[1],
        tr.scale[0],
        tr.scale[1],
        tr.rotation,
        0.0,
        0.0,
        0.0,
    ]
}

/// One primitive of a multi-part draw: its mesh and the parameters it is lit and seen with
#[derive(Debug, Clone, Copy)]
pub struct ToonPart<'a> {
    /// Vertex positions
    pub positions: &'a [[f32; 3]],
    /// Vertex normals, one per position
    pub normals: &'a [[f32; 3]],
    /// Triangle indices
    pub indices: &'a [u32],
    /// The material, light and view of this part (its `clear` is not used)
    pub params: ToonParams,
    /// Shapes painted on this part, if any
    pub paint: Option<&'a FacePaint>,
    /// The part's outline, if any
    pub outline: Option<Outline>,
    /// The part's textured surface, if any (without one: the colours alone, opaque)
    pub surface: Option<Surface<'a>>,
}

/// A rim light: where the surface turns away from the viewer (see the module doc)
#[derive(Debug, Clone, Copy)]
pub struct Rim<'a> {
    /// rgb: the colour (sRGB, as a material stores it), a: the strength
    pub color: [f32; 4],
    /// The power of `1 - |n . v|` (> 0)
    pub fresnel_power: f32,
    /// The centre of the ramp
    pub border: f32,
    /// The width of the ramp (>= 0)
    pub blur: f32,
    /// How much `fwidth` widens the ramp (>= 0; 0 is none)
    pub antialias: f32,
    /// 0..=1: 0 the rim ignores shade, 1 the rim is times the lit factor
    pub shadow_mask: f32,
    /// 0..=1: 0 the rim colour as it is, 1 the rim colour times the base colour
    pub albedo_mix: f32,
    /// No rim on back faces
    pub skip_back_faces: bool,
    /// Multiplies the colour and the strength, sampled at the surface's UVs (needs a surface)
    pub mask: Option<ToonTexture<'a>>,
}

/// How an [`AlphaMask`]'s value `k` changes the base colour's alpha `a`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlphaMaskMode {
    /// The alpha becomes `k`
    Replace,
    /// `a * k`
    Multiply,
    /// `clamp(a + k, 0, 1)`
    Add,
    /// `clamp(a - k, 0, 1)`
    Subtract,
}

/// An alpha mask: a separate image whose red channel, read at the surface's UVs, gives
/// `k = clamp(r * scale + value, 0, 1)`, applied to the alpha by `mode` (see the module doc)
#[derive(Debug, Clone, Copy)]
pub struct AlphaMask<'a> {
    /// The mask image (its red channel is read)
    pub texture: ToonTexture<'a>,
    /// How `k` changes the alpha
    pub mode: AlphaMaskMode,
    /// Multiplies the red channel
    pub scale: f32,
    /// Added after the scale
    pub value: f32,
    /// The red channel is sRGB-encoded (decoded to linear before the scale)
    pub srgb: bool,
}

/// What a part carries beyond [`ToonPart`] (the default: both faces drawn, no rim)
#[derive(Debug, Clone, Copy, Default)]
pub struct ToonTerms<'a> {
    /// Back faces are not drawn (glTF's `doubleSided: false`)
    pub cull_back: bool,
    /// A rim light, if any
    pub rim: Option<Rim<'a>>,
    /// The outline's colour is its colour times the base colour (with its texture), unshaded,
    /// in place of the outline's lighting mix
    pub outline_times_base: bool,
    /// The textures are read at their full size only (no smaller mip level): for a texture that
    /// is data (a colour strip indexed by UV), where a mip level would blend unrelated texels
    pub base_level_only: bool,
    /// An alpha mask, if any (needs a surface)
    pub alpha_mask: Option<AlphaMask<'a>>,
    /// The surface is shaded in linear light (see the module doc); the outline is not
    pub linear_light: bool,
    /// The light each vertex receives, 0..=1 (one per vertex of the part; see the module doc)
    pub receive: Option<&'a [f32]>,
}

/// Checks a part's terms: a rim's numbers finite, its power positive, its blur and antialias not
/// negative, its shadow mask and albedo mix in 0..=1, and its mask texture of a size in 1..=8192
/// with exactly its bytes, on a part with a surface
///
/// # Errors
///
/// [`RenderError::BadTerms`]
pub fn check_terms(t: &ToonTerms<'_>, has_surface: bool) -> Result<(), RenderError> {
    if let Some(r) = t.receive {
        if let Some(a) = r.iter().find(|a| !(0.0..=1.0).contains(*a)) {
            return Err(RenderError::BadTerms(format!("received light {a}")));
        }
    }
    if let Some(m) = t.alpha_mask {
        if !has_surface {
            return Err(RenderError::BadTerms(
                "an alpha mask on a part without a surface".into(),
            ));
        }
        if !m.scale.is_finite() || !m.value.is_finite() {
            return Err(RenderError::BadTerms(format!(
                "alpha mask scale {} value {}",
                m.scale, m.value
            )));
        }
        check_term_texture("alpha mask", m.texture)?;
    }
    let Some(r) = t.rim else { return Ok(()) };
    let nums = [
        r.fresnel_power,
        r.border,
        r.blur,
        r.antialias,
        r.shadow_mask,
        r.albedo_mix,
    ];
    if !r.color.iter().chain(&nums).all(|x| x.is_finite()) {
        return Err(RenderError::BadTerms(
            "a rim number that is not finite".into(),
        ));
    }
    if r.fresnel_power <= 0.0 {
        return Err(RenderError::BadTerms(format!(
            "rim power {}",
            r.fresnel_power
        )));
    }
    if r.blur < 0.0 || r.antialias < 0.0 {
        return Err(RenderError::BadTerms(format!(
            "rim blur {} antialias {}",
            r.blur, r.antialias
        )));
    }
    if !(0.0..=1.0).contains(&r.shadow_mask) || !(0.0..=1.0).contains(&r.albedo_mix) {
        return Err(RenderError::BadTerms(format!(
            "rim shadow mask {} albedo mix {}",
            r.shadow_mask, r.albedo_mix
        )));
    }
    if let Some(m) = r.mask {
        if !has_surface {
            return Err(RenderError::BadTerms(
                "a rim mask on a part without a surface".into(),
            ));
        }
        check_term_texture("rim mask", m)?;
    }
    Ok(())
}

/// A term's texture: a size in 1..=8192 with exactly its bytes
fn check_term_texture(name: &str, m: ToonTexture<'_>) -> Result<(), RenderError> {
    if !(1..=8192).contains(&m.width) || !(1..=8192).contains(&m.height) {
        return Err(RenderError::BadTerms(format!(
            "{name} {} x {}",
            m.width, m.height
        )));
    }
    if m.rgba.len() as u64 != u64::from(m.width) * u64::from(m.height) * 4 {
        return Err(RenderError::BadTerms(format!(
            "{name} {} x {} with {} bytes",
            m.width,
            m.height,
            m.rgba.len()
        )));
    }
    Ok(())
}

/// The uniform words of the terms (after the surface): the inverse view-projection, the image
/// size, the rim, the outline's base flag, the alpha mask, then the linear-light flag
fn terms_words(t: &ToonTerms<'_>, view_proj: [f32; 16], width: f32, height: f32) -> Vec<f32> {
    let mut w = glam::Mat4::from_cols_array(&view_proj)
        .inverse()
        .to_cols_array()
        .to_vec();
    w.extend_from_slice(&[width, height, 0.0, 0.0]);
    match t.rim {
        None => w.extend_from_slice(&[0.0; 12]),
        Some(r) => {
            w.extend_from_slice(&r.color);
            w.extend_from_slice(&[r.fresnel_power, r.border, r.blur, r.shadow_mask]);
            w.extend_from_slice(&[
                r.albedo_mix,
                r.antialias,
                if r.skip_back_faces { 1.0 } else { 0.0 },
                1.0,
            ]);
        }
    }
    w.extend_from_slice(&[if t.outline_times_base { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0]);
    w.extend_from_slice(&t.alpha_mask.map_or([0.0; 4], |m| {
        let mode = match m.mode {
            AlphaMaskMode::Replace => 1.0,
            AlphaMaskMode::Multiply => 2.0,
            AlphaMaskMode::Add => 3.0,
            AlphaMaskMode::Subtract => 4.0,
        };
        [mode, m.scale, m.value, if m.srgb { 1.0 } else { 0.0 }]
    }));
    w.extend_from_slice(&[if t.linear_light { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0]);
    w
}

/// Why a draw failed
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RenderError {
    /// No GPU adapter or device
    NoDevice(String),
    /// The vertex data does not describe triangles of the given vertices
    BadMesh(String),
    /// The image could not be read back
    Readback(String),
    /// A face paint that [`check_paint`] refuses
    BadPaint(String),
    /// An outline with a negative or non-finite width, a lighting mix outside 0..=1 or a
    /// non-finite colour
    BadOutline(String),
    /// A surface that [`check_surface`] refuses
    BadSurface(String),
    /// Terms that [`check_terms`] refuses, or not one per part
    BadTerms(String),
    /// A sample count other than 1 or 4
    BadSamples(String),
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoDevice(e) => write!(f, "no GPU device: {e}"),
            Self::BadMesh(e) => write!(f, "bad mesh: {e}"),
            Self::Readback(e) => write!(f, "readback failed: {e}"),
            Self::BadPaint(e) => write!(f, "bad paint: {e}"),
            Self::BadOutline(e) => write!(f, "bad outline: {e}"),
            Self::BadSurface(e) => write!(f, "bad surface: {e}"),
            Self::BadTerms(e) => write!(f, "bad terms: {e}"),
            Self::BadSamples(e) => write!(f, "bad samples: {e}"),
        }
    }
}

impl std::error::Error for RenderError {}

/// Checks a mesh before anything is uploaded: as many normals as positions, every index names a
/// vertex, the index count is a multiple of 3, and every number is finite
///
/// # Errors
///
/// [`RenderError::BadMesh`]
pub fn check_mesh(
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    indices: &[u32],
) -> Result<(), RenderError> {
    if positions.len() != normals.len() {
        return Err(RenderError::BadMesh(format!(
            "{} positions and {} normals",
            positions.len(),
            normals.len()
        )));
    }
    if indices.is_empty() || !indices.len().is_multiple_of(3) {
        return Err(RenderError::BadMesh(format!(
            "{} indices is not a whole number of triangles",
            indices.len()
        )));
    }
    if let Some(i) = indices.iter().find(|&&i| i as usize >= positions.len()) {
        return Err(RenderError::BadMesh(format!(
            "index {i} past {} vertices",
            positions.len()
        )));
    }
    if !positions
        .iter()
        .chain(normals)
        .flatten()
        .all(|x| x.is_finite())
    {
        return Err(RenderError::BadMesh("a coordinate is not finite".into()));
    }
    Ok(())
}

#[cfg(feature = "gpu")]
pub use gpu::{SceneDepth, ToonRenderer};

/// The GPU objects a [`ToonRenderer`] has made since it was made, by kind (a drawing loop that
/// makes some at every frame grows without bound where the GPU memory is freed only by a garbage
/// collector, as wgpu's web backend)
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GpuCreated {
    /// Buffers (vertices, indices, parameters, readback)
    pub buffers: u64,
    /// Textures (images, colour and depth targets)
    pub textures: u64,
    /// Bind groups
    pub bind_groups: u64,
}

#[cfg(feature = "gpu")]
mod gpu {
    use super::{
        check_mesh, check_outline, check_paint, check_surface, check_terms, paint_words,
        surface_words, terms_words, toon_wgsl, AlphaMode, GpuCreated, OutlineMode, RenderError,
        ToonParams, ToonPart, ToonTerms, ToonTexture,
    };
    use wgpu::util::DeviceExt;

    const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
    const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

    /// The depth (and with 4 samples the unresolved multisampled colour) a
    /// [`ToonRenderer::draw_parts_terms_keep_depth_into`] kept, for a later pass on the same
    /// device. It borrows the renderer mutably, so while it lives no other draw, resize or
    /// sample change can reuse the targets and overwrite the depth:
    ///
    /// ```compile_fail
    /// # fn f(r: &mut alice_game_engine::vrm_render::ToonRenderer, v: &wgpu::TextureView) {
    /// let kept = r.draw_parts_terms_keep_depth_into(&[], &[], [0.0; 4], v).unwrap();
    /// r.draw_parts_terms_into(&[], &[], [0.0; 4], v).unwrap(); // the kept depth is in use
    /// let _ = kept.samples();
    /// # }
    /// ```
    ///
    /// Once it is dropped the renderer draws again:
    ///
    /// ```no_run
    /// # fn f(r: &mut alice_game_engine::vrm_render::ToonRenderer, v: &wgpu::TextureView) {
    /// let kept = r.draw_parts_terms_keep_depth_into(&[], &[], [0.0; 4], v).unwrap();
    /// let _ = kept.samples();
    /// drop(kept);
    /// r.draw_parts_terms_into(&[], &[], [0.0; 4], v).unwrap();
    /// # }
    /// ```
    #[derive(Debug)]
    pub struct SceneDepth<'r> {
        depth: wgpu::TextureView,
        msaa: Option<wgpu::TextureView>,
        samples: u32,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        _renderer: std::marker::PhantomData<&'r mut ToonRenderer>,
    }

    impl SceneDepth<'_> {
        /// The kept depth (`Depth32Float`, `samples()` per pixel)
        #[must_use]
        pub const fn depth(&self) -> &wgpu::TextureView {
            &self.depth
        }

        /// With 4 samples, the kept multisampled colour (not yet resolved); with 1, `None` (the
        /// colour is already in the view)
        #[must_use]
        pub const fn msaa(&self) -> Option<&wgpu::TextureView> {
            self.msaa.as_ref()
        }

        /// The samples per pixel (1 or 4)
        #[must_use]
        pub const fn samples(&self) -> u32 {
            self.samples
        }

        /// The colour format of the image
        #[must_use]
        pub const fn format(&self) -> wgpu::TextureFormat {
            self.format
        }

        /// The image size, width and height
        #[must_use]
        pub const fn size(&self) -> (u32, u32) {
            (self.width, self.height)
        }
    }

    /// An offscreen toon renderer of one size
    pub struct ToonRenderer {
        device: wgpu::Device,
        queue: wgpu::Queue,
        pipeline: wgpu::RenderPipeline,
        blend_pipeline: wgpu::RenderPipeline,
        cull_pipeline: wgpu::RenderPipeline,
        cull_blend_pipeline: wgpu::RenderPipeline,
        outline_pipeline: wgpu::RenderPipeline,
        shader: wgpu::ShaderModule,
        pipeline_layout: wgpu::PipelineLayout,
        samples: u32,
        sampler: wgpu::Sampler,
        base_sampler: wgpu::Sampler,
        layout: wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        textures: std::sync::Mutex<std::collections::HashMap<u64, Tex>>,
        created: std::sync::Mutex<GpuCreated>,
        kept: std::sync::Mutex<Kept>,
        next_id: std::sync::atomic::AtomicU64,
    }

    /// A texture, its full view, and the id the renderer gave it (a bind group is made again when
    /// one of its ids changes)
    #[derive(Clone)]
    struct Tex {
        id: u64,
        texture: wgpu::Texture,
        view: wgpu::TextureView,
    }

    /// A buffer, its id, and the bytes of it the last image used
    struct Buf {
        id: u64,
        buffer: wgpu::Buffer,
        used: u64,
    }

    /// An unkeyed texture a slot drew last, with the bytes it was made from
    struct Unkeyed {
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        tex: Tex,
    }

    /// What the part at one place in the list keeps from one image to the next
    struct Slot {
        vertices: Buf,
        indices: Buf,
        index_data: Vec<u32>,
        params: Buf,
        /// base, shade, rim mask, alpha mask
        unkeyed: [Option<Unkeyed>; 4],
        bind: wgpu::BindGroup,
        /// the ids the bind group was made from (parameters, the 4 textures) and its sampler
        bind_inputs: [u64; 6],
    }

    /// The depth target, and with several samples the multisampled colour target, of one size
    struct Targets {
        key: (u32, u32, u32),
        msaa: Option<(wgpu::Texture, wgpu::TextureView)>,
        depth: (wgpu::Texture, wgpu::TextureView),
    }

    /// The target and buffer `draw_parts` reads an image back through, of one size
    struct Readback {
        key: (u32, u32),
        target: wgpu::Texture,
        view: wgpu::TextureView,
        buffer: wgpu::Buffer,
    }

    /// The GPU objects kept between images: made again only when what they hold no longer fits.
    /// A replaced object is destroyed at once (where the GPU memory is otherwise freed only by a
    /// garbage collector, as wgpu's web backend, whose drop does nothing)
    #[derive(Default)]
    struct Kept {
        slots: Vec<Option<Slot>>,
        white: Option<Tex>,
        targets: Option<Targets>,
        readback: Option<Readback>,
    }

    impl Targets {
        fn destroy(self) {
            self.depth.0.destroy();
            if let Some((m, _)) = self.msaa {
                m.destroy();
            }
        }
    }

    impl Slot {
        fn destroy(self) {
            self.vertices.buffer.destroy();
            self.indices.buffer.destroy();
            self.params.buffer.destroy();
            for u in self.unkeyed.into_iter().flatten() {
                u.tex.texture.destroy();
            }
        }
    }

    /// A pipeline of the toon shader with these entry points, culling `cull`; `blend` mixes by
    /// alpha and does not write depth; `format` is the colour target's
    #[allow(clippy::too_many_arguments)]
    fn toon_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        vs: &str,
        fs: &str,
        cull: Option<wgpu::Face>,
        blend: bool,
        format: wgpu::TextureFormat,
        samples: u32,
    ) -> wgpu::RenderPipeline {
        let vertex_attrs =
            wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32];
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(vs),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some(vs),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 36,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &vertex_attrs,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some(fs),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: blend.then_some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: cull,
                ..wgpu::PrimitiveState::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(!blend),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: samples,
                ..wgpu::MultisampleState::default()
            },
            multiview_mask: None,
            cache: None,
        })
    }

    /// The five pipelines (solid, blended, both culled, outline) at `samples` per pixel
    fn toon_pipelines(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        pl: &wgpu::PipelineLayout,
        format: wgpu::TextureFormat,
        samples: u32,
    ) -> [wgpu::RenderPipeline; 5] {
        let back = Some(wgpu::Face::Back);
        let main = |cull, blend| {
            toon_pipeline(
                device, shader, pl, "vs_main", "fs_main", cull, blend, format, samples,
            )
        };
        // the hull's front faces would cover the surface; its back faces show around it
        let outline = toon_pipeline(
            device,
            shader,
            pl,
            "vs_outline",
            "fs_outline",
            Some(wgpu::Face::Front),
            false,
            format,
            samples,
        );
        [
            main(None, false),
            main(None, true),
            main(back, false),
            main(back, true),
            outline,
        ]
    }

    const fn texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
        wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        }
    }

    impl ToonRenderer {
        /// The GPU objects made by this renderer so far
        #[must_use]
        pub fn gpu_created(&self) -> GpuCreated {
            *self
                .created
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        }

        /// Counts one made object of a kind
        fn count(&self, kind: fn(&mut GpuCreated) -> &mut u64) {
            *kind(
                &mut self
                    .created
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            ) += 1;
        }

        /// A new id for a kept object
        fn id(&self) -> u64 {
            self.next_id
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        }

        /// The texture a binding draws: the shared white for none, the keyed cache for a keyed
        /// image, else the slot's own upload of these bytes (uploaded again only when the bytes
        /// differ from the slot's last)
        fn texture(
            &self,
            t: Option<ToonTexture<'_>>,
            own: &mut Option<Unkeyed>,
            white: &mut Option<Tex>,
        ) -> Tex {
            let drop_own = |own: &mut Option<Unkeyed>| {
                if let Some(u) = own.take() {
                    u.tex.texture.destroy();
                }
            };
            let Some(t) = t else {
                drop_own(own);
                return white
                    .get_or_insert_with(|| {
                        self.upload(ToonTexture {
                            width: 1,
                            height: 1,
                            rgba: &[255, 255, 255, 255],
                            key: None,
                        })
                    })
                    .clone();
            };
            if let Some(key) = t.key {
                drop_own(own);
                let mut cache = self
                    .textures
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                return cache.entry(key).or_insert_with(|| self.upload(t)).clone();
            }
            if let Some(u) = own {
                if u.width == t.width && u.height == t.height && u.rgba == t.rgba {
                    return u.tex.clone();
                }
            }
            drop_own(own);
            let tex = self.upload(t);
            *own = Some(Unkeyed {
                width: t.width,
                height: t.height,
                rgba: t.rgba.to_vec(),
                tex: tex.clone(),
            });
            tex
        }

        /// Drops the keyed textures, so a key can name new bytes
        pub fn forget_textures(&self) {
            for (_, t) in self
                .textures
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .drain()
            {
                t.texture.destroy();
            }
        }

        /// Drops what is kept from the last image, textures too. After a draw whose device error
        /// was caught: an object that could not be made is kept like any other, and would fail
        /// every later draw
        pub(crate) fn forget_kept(&self) {
            self.forget_textures();
            let kept = std::mem::take(
                &mut *self
                    .kept
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            );
            for s in kept.slots.into_iter().flatten() {
                s.destroy();
            }
            if let Some(w) = kept.white {
                w.texture.destroy();
            }
            if let Some(t) = kept.targets {
                t.destroy();
            }
            if let Some(r) = kept.readback {
                r.target.destroy();
                r.buffer.destroy();
            }
        }

        /// `data` in the kept buffer if it fits there, else in a new buffer (the old one destroyed)
        fn put(
            &self,
            old: Option<Buf>,
            data: &[u8],
            usage: wgpu::BufferUsages,
            label: &str,
        ) -> Buf {
            let used = data.len() as u64;
            match old {
                Some(b) if b.buffer.size() >= used => {
                    self.queue.write_buffer(&b.buffer, 0, data);
                    Buf { used, ..b }
                }
                old => {
                    if let Some(b) = old {
                        b.buffer.destroy();
                    }
                    self.count(|c| &mut c.buffers);
                    Buf {
                        id: self.id(),
                        buffer: crate::sprite_render::buffer_via_queue(
                            &self.device,
                            &self.queue,
                            label,
                            data,
                            usage,
                        ),
                        used,
                    }
                }
            }
        }

        /// Uploads the image with its mip chain ([`super::mip_chain`])
        fn upload(&self, t: ToonTexture<'_>) -> Tex {
            let (data, levels) = super::mip_chain(t.rgba, t.width, t.height);
            self.count(|c| &mut c.textures);
            let texture = self.device.create_texture_with_data(
                &self.queue,
                &wgpu::TextureDescriptor {
                    label: Some("vrm toon texture"),
                    size: wgpu::Extent3d {
                        width: t.width,
                        height: t.height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: levels,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: FORMAT,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                },
                wgpu::util::TextureDataOrder::LayerMajor,
                &data,
            );
            Tex {
                id: self.id(),
                view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
                texture,
            }
        }

        /// A renderer on the default adapter, drawing `width` x `height` images
        ///
        /// # Errors
        ///
        /// [`RenderError::NoDevice`]
        pub fn new_headless(width: u32, height: u32) -> Result<Self, RenderError> {
            if width == 0 || height == 0 || width > 8192 || height > 8192 {
                return Err(RenderError::BadMesh(format!(
                    "image size {width} x {height}"
                )));
            }
            let instance = wgpu::Instance::default();
            let adapter = pollster::block_on(
                instance.request_adapter(&wgpu::RequestAdapterOptions::default()),
            )
            .map_err(|e| RenderError::NoDevice(e.to_string()))?;
            let (device, queue) =
                pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                    label: Some("vrm toon"),
                    required_features: wgpu::Features::empty(),
                    // the downlevel limits, but textures as large as the adapter allows (a
                    // character's textures are often 4096 across)
                    required_limits: wgpu::Limits {
                        max_texture_dimension_2d: adapter.limits().max_texture_dimension_2d,
                        ..wgpu::Limits::downlevel_defaults()
                    },
                    memory_hints: wgpu::MemoryHints::default(),
                    trace: wgpu::Trace::Off,
                    default_queue: wgpu::QueueDescriptor::default(),
                    experimental_features: wgpu::ExperimentalFeatures::disabled(),
                }))
                .map_err(|e| RenderError::NoDevice(e.to_string()))?;
            Self::with_device(device, queue, FORMAT, width, height)
        }

        /// A renderer on a device the caller made (a browser's, a window's), drawing
        /// `width` x `height` images of `format` (`draw_parts_into` a view of that format;
        /// `draw_parts` reads back only from `Rgba8Unorm`). The device needs textures as large as
        /// the parts', and the downlevel limits otherwise
        ///
        /// # Errors
        ///
        /// [`RenderError::BadMesh`] for a size outside 1..=8192
        pub fn with_device(
            device: wgpu::Device,
            queue: wgpu::Queue,
            format: wgpu::TextureFormat,
            width: u32,
            height: u32,
        ) -> Result<Self, RenderError> {
            if width == 0 || height == 0 || width > 8192 || height > 8192 {
                return Err(RenderError::BadMesh(format!(
                    "image size {width} x {height}"
                )));
            }
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("vrm toon"),
                source: wgpu::ShaderSource::Wgsl(toon_wgsl().into()),
            });
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("vrm toon params"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    texture_entry(1),
                    texture_entry(2),
                    texture_entry(4),
                    texture_entry(5),
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("vrm toon"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
            let [pipeline, blend_pipeline, cull_pipeline, cull_blend_pipeline, outline_pipeline] =
                toon_pipelines(&device, &shader, &pl, format, 1);
            // linear filtering within the nearest mip level, repeating (UVs outside 0..1 wrap, as
            // glTF's default sampler)
            let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("vrm toon"),
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::Repeat,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Nearest,
                ..wgpu::SamplerDescriptor::default()
            });
            // the same at the full-size level only
            let base_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("vrm toon base level"),
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::Repeat,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Nearest,
                lod_max_clamp: 0.0,
                ..wgpu::SamplerDescriptor::default()
            });
            Ok(Self {
                device,
                queue,
                pipeline,
                blend_pipeline,
                cull_pipeline,
                cull_blend_pipeline,
                outline_pipeline,
                shader,
                pipeline_layout: pl,
                samples: 1,
                sampler,
                base_sampler,
                layout,
                format,
                width,
                height,
                textures: std::sync::Mutex::new(std::collections::HashMap::new()),
                created: std::sync::Mutex::new(GpuCreated::default()),
                kept: std::sync::Mutex::new(Kept::default()),
                next_id: std::sync::atomic::AtomicU64::new(0),
            })
        }

        /// Draws later images with `samples` per pixel: 1, or 4 (multisampled, resolved into the
        /// image)
        ///
        /// # Errors
        ///
        /// [`RenderError::BadSamples`] for any other count
        pub fn set_samples(&mut self, samples: u32) -> Result<(), RenderError> {
            if samples != 1 && samples != 4 {
                return Err(RenderError::BadSamples(format!(
                    "{samples} samples, 1 or 4"
                )));
            }
            if samples != self.samples {
                let [a, b, c, d, e] = toon_pipelines(
                    &self.device,
                    &self.shader,
                    &self.pipeline_layout,
                    self.format,
                    samples,
                );
                self.pipeline = a;
                self.blend_pipeline = b;
                self.cull_pipeline = c;
                self.cull_blend_pipeline = d;
                self.outline_pipeline = e;
                self.samples = samples;
            }
            Ok(())
        }

        /// The samples per pixel images are drawn with
        #[must_use]
        pub const fn samples(&self) -> u32 {
            self.samples
        }

        /// Draws later images `width` x `height` (1..=8192 each)
        ///
        /// # Errors
        ///
        /// [`RenderError::BadMesh`] for a size outside 1..=8192
        pub fn resize(&mut self, width: u32, height: u32) -> Result<(), RenderError> {
            if width == 0 || height == 0 || width > 8192 || height > 8192 {
                return Err(RenderError::BadMesh(format!(
                    "image size {width} x {height}"
                )));
            }
            self.width = width;
            self.height = height;
            Ok(())
        }

        /// Draws one primitive (both faces) and returns the image as RGBA8 rows, top row first
        ///
        /// # Errors
        ///
        /// [`RenderError::BadMesh`] or [`RenderError::Readback`]
        pub fn draw(
            &self,
            positions: &[[f32; 3]],
            normals: &[[f32; 3]],
            indices: &[u32],
            p: &ToonParams,
        ) -> Result<Vec<u8>, RenderError> {
            self.draw_parts(
                &[ToonPart {
                    positions,
                    normals,
                    indices,
                    params: *p,
                    paint: None,
                    outline: None,
                    surface: None,
                }],
                p.clear,
            )
        }

        /// Draws the parts (both faces of each) into one image with one depth buffer, so a nearer
        /// fragment hides a farther one whatever the order of the parts, and returns the image as
        /// RGBA8 rows, top row first. Each part has its own material, light and view
        ///
        /// # Errors
        ///
        /// [`RenderError::BadMesh`] (no part, or a part whose mesh `check_mesh` refuses, named by
        /// its index) or [`RenderError::Readback`]
        pub fn draw_parts(
            &self,
            parts: &[ToonPart<'_>],
            clear: [f32; 4],
        ) -> Result<Vec<u8>, RenderError> {
            self.draw_parts_terms(parts, &[], clear)
        }

        /// As `draw_parts`, each part with its [`ToonTerms`] (one per part; none: the defaults)
        ///
        /// # Errors
        ///
        /// As `draw_parts`, and [`RenderError::BadTerms`]
        pub fn draw_parts_terms(
            &self,
            parts: &[ToonPart<'_>],
            terms: &[ToonTerms<'_>],
            clear: [f32; 4],
        ) -> Result<Vec<u8>, RenderError> {
            if self.format != FORMAT {
                return Err(RenderError::Readback(format!(
                    "reading back {:?}, only {FORMAT:?} is read",
                    self.format
                )));
            }
            let size = wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            };
            let row = self.width * 4;
            let padded = row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
                * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
            // the target and readback buffer of this size, kept until the size changes
            let (target, tview, readback) = {
                let mut kept = self
                    .kept
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let key = (self.width, self.height);
                if kept.readback.as_ref().is_none_or(|r| r.key != key) {
                    if let Some(old) = kept.readback.take() {
                        old.target.destroy();
                        old.buffer.destroy();
                    }
                    self.count(|c| &mut c.textures);
                    let target = self.device.create_texture(&wgpu::TextureDescriptor {
                        label: Some("vrm toon target"),
                        size,
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: FORMAT,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::COPY_SRC,
                        view_formats: &[],
                        texture_binding_view_dimension: None,
                    });
                    self.count(|c| &mut c.buffers);
                    let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("vrm toon readback"),
                        size: u64::from(padded) * u64::from(self.height),
                        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                        mapped_at_creation: false,
                    });
                    kept.readback = Some(Readback {
                        key,
                        view: target.create_view(&wgpu::TextureViewDescriptor::default()),
                        target,
                        buffer,
                    });
                }
                let r = kept.readback.as_ref().expect("made above");
                let out = (r.target.clone(), r.view.clone(), r.buffer.clone());
                drop(kept);
                out
            };
            let mut enc = self.encode(parts, terms, clear, &tview, false)?;
            enc.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: &target,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(padded),
                        rows_per_image: Some(self.height),
                    },
                },
                size,
            );
            crate::gpu_wait::before_host_read(&mut enc, &readback);
            self.queue.submit(Some(enc.finish()));
            crate::gpu_wait::read_buffer(&self.device, &readback, |data| {
                let mut out = Vec::with_capacity((row * self.height) as usize);
                for y in 0..self.height as usize {
                    let s = y * padded as usize;
                    out.extend_from_slice(&data[s..s + row as usize]);
                }
                out
            })
            .map_err(RenderError::Readback)
        }

        /// Draws the parts as `draw_parts` does into `view` (a `width` x `height` view of the
        /// renderer's format, a browser canvas or a window surface) and submits the work
        ///
        /// # Errors
        ///
        /// As `draw_parts`, without the readback
        pub fn draw_parts_into(
            &self,
            parts: &[ToonPart<'_>],
            clear: [f32; 4],
            view: &wgpu::TextureView,
        ) -> Result<(), RenderError> {
            self.draw_parts_terms_into(parts, &[], clear, view)
        }

        /// As `draw_parts_into`, each part with its [`ToonTerms`] (one per part; none: the
        /// defaults)
        ///
        /// # Errors
        ///
        /// As `draw_parts_into`, and [`RenderError::BadTerms`]
        pub fn draw_parts_terms_into(
            &self,
            parts: &[ToonPart<'_>],
            terms: &[ToonTerms<'_>],
            clear: [f32; 4],
            view: &wgpu::TextureView,
        ) -> Result<(), RenderError> {
            let enc = self.encode(parts, terms, clear, view, false)?;
            self.queue.submit(Some(enc.finish()));
            Ok(())
        }

        /// As `draw_parts_terms_into`, but keeps the depth (and with 4 samples the multisampled
        /// colour, unresolved) for a later pass on the same device, such as
        /// [`crate::sprite_render::DepthSpriteRenderer`]: that pass loads both and, with 4
        /// samples, resolves into `view`. With 4 samples `view` holds nothing until that pass
        /// runs (it resolves with no sprite too). The returned [`SceneDepth`] borrows the
        /// renderer mutably, so no other draw, resize or sample change can overwrite the kept
        /// targets while the depth is in use
        ///
        /// # Errors
        ///
        /// As `draw_parts_terms_into`
        pub fn draw_parts_terms_keep_depth_into(
            &mut self,
            parts: &[ToonPart<'_>],
            terms: &[ToonTerms<'_>],
            clear: [f32; 4],
            view: &wgpu::TextureView,
        ) -> Result<SceneDepth<'_>, RenderError> {
            let enc = self.encode(parts, terms, clear, view, true)?;
            self.queue.submit(Some(enc.finish()));
            let views = self
                .kept
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .targets
                .as_ref()
                .map(|t| (t.depth.1.clone(), t.msaa.as_ref().map(|m| m.1.clone())));
            let (depth, msaa) =
                views.ok_or_else(|| RenderError::BadMesh("no target after a draw".into()))?;
            Ok(SceneDepth {
                depth,
                msaa,
                samples: self.samples,
                format: self.format,
                width: self.width,
                height: self.height,
                _renderer: std::marker::PhantomData,
            })
        }

        #[allow(clippy::too_many_lines)]
        fn encode(
            &self,
            parts: &[ToonPart<'_>],
            terms: &[ToonTerms<'_>],
            clear: [f32; 4],
            tview: &wgpu::TextureView,
            keep: bool,
        ) -> Result<wgpu::CommandEncoder, RenderError> {
            if parts.is_empty() {
                return Err(RenderError::BadMesh("no part to draw".into()));
            }
            if !terms.is_empty() && terms.len() != parts.len() {
                return Err(RenderError::BadTerms(format!(
                    "{} terms for {} parts",
                    terms.len(),
                    parts.len()
                )));
            }
            let default_terms = ToonTerms::default();
            let term_of = |i: usize| terms.get(i).unwrap_or(&default_terms);
            let max_tex = self.device.limits().max_texture_dimension_2d;
            for (i, part) in parts.iter().enumerate() {
                if let Some(s) = &part.surface {
                    for t in [s.base, s.shade].into_iter().flatten() {
                        if t.width > max_tex || t.height > max_tex {
                            return Err(RenderError::BadSurface(format!(
                                "part {i}: texture {} x {} past this device's {max_tex}",
                                t.width, t.height
                            )));
                        }
                    }
                }
                check_mesh(part.positions, part.normals, part.indices)
                    .map_err(|e| RenderError::BadMesh(format!("part {i}: {e}")))?;
                if let Some(o) = &part.outline {
                    check_outline(o).map_err(|e| match e {
                        RenderError::BadOutline(m) => {
                            RenderError::BadOutline(format!("part {i}: {m}"))
                        }
                        other => other,
                    })?;
                }
                if let Some(surface) = &part.surface {
                    check_surface(surface, part.positions.len()).map_err(|e| match e {
                        RenderError::BadSurface(m) => {
                            RenderError::BadSurface(format!("part {i}: {m}"))
                        }
                        other => other,
                    })?;
                }
                if let Some(paint) = part.paint {
                    check_paint(paint).map_err(|e| match e {
                        RenderError::BadPaint(m) => RenderError::BadPaint(format!("part {i}: {m}")),
                        other => other,
                    })?;
                }
                check_terms(term_of(i), part.surface.is_some()).map_err(|e| match e {
                    RenderError::BadTerms(m) => RenderError::BadTerms(format!("part {i}: {m}")),
                    other => other,
                })?;
                if let Some(r) = term_of(i).receive {
                    if r.len() != part.positions.len() {
                        return Err(RenderError::BadTerms(format!(
                            "part {i}: {} received values for {} vertices",
                            r.len(),
                            part.positions.len()
                        )));
                    }
                }
                let masks = [
                    ("rim mask", term_of(i).rim.and_then(|r| r.mask)),
                    ("alpha mask", term_of(i).alpha_mask.map(|m| m.texture)),
                ];
                for (name, m) in masks {
                    let Some(m) = m else { continue };
                    if m.width > max_tex || m.height > max_tex {
                        return Err(RenderError::BadTerms(format!(
                            "part {i}: {name} {} x {} past this device's {max_tex}",
                            m.width, m.height
                        )));
                    }
                }
            }
            // the objects kept from the last image: each part's buffers, textures and bind group
            // are updated in place and made again only when what they hold no longer fits
            let mut kept = self
                .kept
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Kept {
                slots,
                white,
                targets,
                ..
            } = &mut *kept;
            if slots.len() < parts.len() {
                slots.resize_with(parts.len(), || None);
            }
            let mut uploads = Vec::with_capacity(parts.len());
            for (i, part) in parts.iter().enumerate() {
                let p = &part.params;
                let term = term_of(i);
                let uvs = part.surface.as_ref().map(|s| s.uvs);
                let verts: Vec<f32> = part
                    .positions
                    .iter()
                    .zip(part.normals)
                    .enumerate()
                    .flat_map(|(k, (a, n))| {
                        let uv = uvs.map_or([0.0, 0.0], |u| u[k]);
                        let rec = [term.receive.map_or(1.0, |r| r[k])];
                        a.iter()
                            .chain(n)
                            .chain(&uv)
                            .chain(&rec)
                            .copied()
                            .collect::<Vec<f32>>()
                    })
                    .collect();
                let mut uni: Vec<f32> = p.view_proj.to_vec();
                uni.extend_from_slice(&p.base_color);
                uni.extend_from_slice(&p.shade_color);
                uni.extend_from_slice(&[
                    p.light_dir[0],
                    p.light_dir[1],
                    p.light_dir[2],
                    p.shading_shift,
                ]);
                uni.extend_from_slice(&[p.shading_toony, 0.0, 0.0, 0.0]);
                #[allow(clippy::cast_precision_loss)]
                let aspect = self.width as f32 / self.height as f32;
                let (width, mode, mix, color) =
                    part.outline.map_or((0.0, 0.0, 0.0, [0.0; 3]), |o| {
                        let mode = match o.mode {
                            OutlineMode::World => 1.0,
                            OutlineMode::Screen => 2.0,
                        };
                        (o.width, mode, o.lighting_mix, o.color)
                    });
                uni.extend_from_slice(&[width, mode, mix, aspect]);
                uni.extend_from_slice(&[color[0], color[1], color[2], 1.0]);
                uni.extend_from_slice(&surface_words(part.surface.as_ref()));
                #[allow(clippy::cast_precision_loss)]
                let (w, h) = (self.width as f32, self.height as f32);
                uni.extend(terms_words(term, p.view_proj, w, h));
                uni.extend(paint_words(part.paint));
                let (mut own, vold, iold, index_data, pold, bind_old) = match slots[i].take() {
                    Some(s) => (
                        s.unkeyed,
                        Some(s.vertices),
                        Some(s.indices),
                        s.index_data,
                        Some(s.params),
                        Some((s.bind, s.bind_inputs)),
                    ),
                    None => (Default::default(), None, None, Vec::new(), None, None),
                };
                let surf = part.surface.as_ref();
                let wanted = [
                    surf.and_then(|s| s.base),
                    surf.and_then(|s| s.shade),
                    term.rim.and_then(|r| r.mask),
                    term.alpha_mask.map(|m| m.texture),
                ];
                let [base, shade, rim, am] = {
                    let mut it = wanted.into_iter().zip(own.iter_mut());
                    std::array::from_fn(|_| {
                        let (t, o) = it.next().expect("4 bindings");
                        self.texture(t, o, white)
                    })
                };
                let vertices = self.put(
                    vold,
                    bytemuck::cast_slice(&verts),
                    wgpu::BufferUsages::VERTEX,
                    "vrm toon vertices",
                );
                let (indices, index_data) = match iold {
                    Some(b) if index_data == part.indices => (b, index_data),
                    iold => (
                        self.put(
                            iold,
                            bytemuck::cast_slice(part.indices),
                            wgpu::BufferUsages::INDEX,
                            "vrm toon indices",
                        ),
                        part.indices.to_vec(),
                    ),
                };
                let params = self.put(
                    pold,
                    bytemuck::cast_slice(&uni),
                    wgpu::BufferUsages::UNIFORM,
                    "vrm toon params",
                );
                let bind_inputs = [
                    params.id,
                    base.id,
                    shade.id,
                    rim.id,
                    am.id,
                    u64::from(term.base_level_only),
                ];
                let bind = match bind_old {
                    Some((b, inputs)) if inputs == bind_inputs => b,
                    _ => {
                        self.count(|c| &mut c.bind_groups);
                        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                            label: Some("vrm toon params"),
                            layout: &self.layout,
                            entries: &[
                                wgpu::BindGroupEntry {
                                    binding: 0,
                                    resource: params.buffer.as_entire_binding(),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 1,
                                    resource: wgpu::BindingResource::TextureView(&base.view),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 2,
                                    resource: wgpu::BindingResource::TextureView(&shade.view),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 3,
                                    resource: wgpu::BindingResource::Sampler(
                                        if term.base_level_only {
                                            &self.base_sampler
                                        } else {
                                            &self.sampler
                                        },
                                    ),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 4,
                                    resource: wgpu::BindingResource::TextureView(&rim.view),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 5,
                                    resource: wgpu::BindingResource::TextureView(&am.view),
                                },
                            ],
                        })
                    }
                };
                #[allow(clippy::cast_possible_truncation)]
                let count = part.indices.len() as u32;
                let outlined = part.outline.is_some_and(|o| o.width > 0.0);
                let blended = surf.is_some_and(|s| s.alpha == AlphaMode::Blend);
                uploads.push((
                    vertices.buffer.clone(),
                    vertices.used,
                    indices.buffer.clone(),
                    indices.used,
                    bind.clone(),
                    count,
                    outlined,
                    blended,
                    term.cull_back,
                ));
                slots[i] = Some(Slot {
                    vertices,
                    indices,
                    index_data,
                    params,
                    unkeyed: own,
                    bind,
                    bind_inputs,
                });
            }
            // the places past this list's end: destroyed now, made again if a later list is longer
            for s in slots.drain(parts.len()..).flatten() {
                s.destroy();
            }
            // the depth target, and with several samples a multisampled colour target resolved
            // into the view, of this size and sample count
            let key = (self.width, self.height, self.samples);
            if targets.as_ref().is_none_or(|t| t.key != key) {
                if let Some(old) = targets.take() {
                    old.destroy();
                }
                let size = wgpu::Extent3d {
                    width: self.width,
                    height: self.height,
                    depth_or_array_layers: 1,
                };
                let msaa = (self.samples > 1).then(|| {
                    self.count(|c| &mut c.textures);
                    let t = self.device.create_texture(&wgpu::TextureDescriptor {
                        label: Some("vrm toon multisampled"),
                        size,
                        mip_level_count: 1,
                        sample_count: self.samples,
                        dimension: wgpu::TextureDimension::D2,
                        format: self.format,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                        view_formats: &[],
                        texture_binding_view_dimension: None,
                    });
                    let v = t.create_view(&wgpu::TextureViewDescriptor::default());
                    (t, v)
                });
                self.count(|c| &mut c.textures);
                let depth = self.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("vrm toon depth"),
                    size,
                    mip_level_count: 1,
                    sample_count: self.samples,
                    dimension: wgpu::TextureDimension::D2,
                    format: DEPTH,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                });
                let dview = depth.create_view(&wgpu::TextureViewDescriptor::default());
                *targets = Some(Targets {
                    key,
                    msaa,
                    depth: (depth, dview),
                });
            }
            let t = targets.as_ref().expect("made above");
            let msaa = t.msaa.as_ref().map(|m| m.1.clone());
            let dview = t.depth.1.clone();
            drop(kept);
            let mut enc = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("vrm toon"),
                });
            {
                let [r, g, b, a] = clear.map(f64::from);
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("vrm toon"),
                    // keep: the later pass loads the depth and the multisampled colour and
                    // resolves; otherwise this pass resolves and discards both
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: msaa.as_ref().unwrap_or(tview),
                        resolve_target: if keep {
                            None
                        } else {
                            msaa.as_ref().map(|_| tview)
                        },
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
                            store: if msaa.is_some() && !keep {
                                wgpu::StoreOp::Discard
                            } else {
                                wgpu::StoreOp::Store
                            },
                        },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &dview,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: if keep {
                                wgpu::StoreOp::Store
                            } else {
                                wgpu::StoreOp::Discard
                            },
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                // the outline hulls, then the surfaces (the depth buffer orders them)
                pass.set_pipeline(&self.outline_pipeline);
                for (vbuf, vn, ibuf, inn, bind, count, outlined, _, _) in &uploads {
                    if *outlined {
                        pass.set_bind_group(0, bind, &[]);
                        pass.set_vertex_buffer(0, vbuf.slice(..*vn));
                        pass.set_index_buffer(ibuf.slice(..*inn), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(0..*count, 0, 0..1);
                    }
                }
                // the solid parts, then the blended ones in their order over them
                for want_blend in [false, true] {
                    for (vbuf, vn, ibuf, inn, bind, count, _, blended, cull) in &uploads {
                        if *blended != want_blend {
                            continue;
                        }
                        pass.set_pipeline(match (want_blend, *cull) {
                            (false, false) => &self.pipeline,
                            (true, false) => &self.blend_pipeline,
                            (false, true) => &self.cull_pipeline,
                            (true, true) => &self.cull_blend_pipeline,
                        });
                        pass.set_bind_group(0, bind, &[]);
                        pass.set_vertex_buffer(0, vbuf.slice(..*vn));
                        pass.set_index_buffer(ibuf.slice(..*inn), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(0..*count, 0, 0..1);
                    }
                }
            }
            Ok(enc)
        }
    }
}
