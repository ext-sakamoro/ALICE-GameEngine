//! The quad corners and draw order of the depth-tested sprites (`sprite_render`), against
//! values worked by hand (the facing rule is documented on `billboard_corners`).
//!
//! oracle: size 2 (half 1) unless said, corners in the order (-x,-y), (+x,-y), (-x,+y), (+x,+y):
//! - bias 0, camera in front (+z): the world XY quad, right = +x;
//! - bias 0, camera behind (-z): the normal flips to -z, right = -x (the quad is mirrored);
//! - bias 1, camera on +x: the quad faces +x, right = -z;
//! - bias 1, camera straight above: no horizontal direction, so the world normal (+z) is kept;
//! - bias 0.25, camera at (3, 0, 3): n = normalize(0.75 (0,0,1) + 0.25 (1,0,1)/sqrt 2)
//!   = (0.187366, 0, 0.982290), right = (0.982290, 0, -0.187366) (reversed lerp:
//!   right (0.827072, 0, -0.562097));
//! - bias 0.25, camera at (1, 0, -3) behind: n0 = -z, n1 = (1, 0, -3)/sqrt 10,
//!   right = (-0.996809, 0, -0.079829) (without the flip: (0.988325, 0, -0.152359));
//! - refused: bias outside 0..=1, size 0, a non-finite position;
//! - order: cutout sprites first, blended after, each far to near, ties by index.

#![cfg(feature = "gpu")]

use alice_game_engine::hd2d_postfx::Sprite3D;
use alice_game_engine::math::{Color, Vec3};
use alice_game_engine::sprite_render::{billboard_corners, depth_sprite_order};

fn sprite(p: [f32; 3], size: f32, bias: f32) -> Sprite3D {
    let mut s = Sprite3D::new(Vec3::new(p[0], p[1], p[2]), size, 0);
    s.billboard_bias = bias;
    s
}

fn close(got: [[f32; 3]; 4], want: [[f32; 3]; 4]) {
    for (g, w) in got.iter().zip(want.iter()) {
        for k in 0..3 {
            assert!((g[k] - w[k]).abs() < 1e-5, "got {got:?}, want {want:?}");
        }
    }
}

/// Corners from a right vector, half size 1, centre `p`
fn from_right(p: [f32; 3], r: [f32; 3]) -> [[f32; 3]; 4] {
    let c = |sx: f32, sy: f32| [p[0] + sx * r[0], p[1] + sy, p[2] + sx * r[2]];
    [c(-1.0, -1.0), c(1.0, -1.0), c(-1.0, 1.0), c(1.0, 1.0)]
}

#[test]
fn flat_quad_seen_from_the_front() {
    let got =
        billboard_corners(&sprite([1.0, 2.0, 3.0], 2.0, 0.0), [1.0, 2.0, 9.0]).expect("corners");
    close(
        got,
        [
            [0.0, 1.0, 3.0],
            [2.0, 1.0, 3.0],
            [0.0, 3.0, 3.0],
            [2.0, 3.0, 3.0],
        ],
    );
}

#[test]
fn flat_quad_seen_from_behind_is_mirrored() {
    let got = billboard_corners(&sprite([0.0; 3], 2.0, 0.0), [0.0, 0.0, -5.0]).expect("corners");
    close(got, from_right([0.0; 3], [-1.0, 0.0, 0.0]));
}

#[test]
fn full_billboard_faces_the_camera() {
    let got = billboard_corners(&sprite([0.0; 3], 2.0, 1.0), [5.0, 0.0, 0.0]).expect("corners");
    close(got, from_right([0.0; 3], [0.0, 0.0, -1.0]));
}

#[test]
fn camera_straight_above_keeps_the_world_normal() {
    let got = billboard_corners(&sprite([0.0; 3], 2.0, 1.0), [0.0, 10.0, 0.0]).expect("corners");
    close(got, from_right([0.0; 3], [1.0, 0.0, 0.0]));
}

#[test]
fn partial_bias_interpolates_from_the_world_normal() {
    let got = billboard_corners(&sprite([0.0; 3], 2.0, 0.25), [3.0, 0.0, 3.0]).expect("corners");
    close(got, from_right([0.0; 3], [0.982_290_3, 0.0, -0.187_365_55]));
}

#[test]
fn partial_bias_from_behind_flips_first() {
    let got = billboard_corners(&sprite([0.0; 3], 2.0, 0.25), [1.0, 0.0, -3.0]).expect("corners");
    close(
        got,
        from_right([0.0; 3], [-0.996_808_6, 0.0, -0.079_828_78]),
    );
}

#[test]
fn bad_sprites_are_refused() {
    assert!(billboard_corners(&sprite([0.0; 3], 2.0, 1.5), [0.0, 0.0, 5.0]).is_none());
    assert!(billboard_corners(&sprite([0.0; 3], 2.0, -0.1), [0.0, 0.0, 5.0]).is_none());
    assert!(billboard_corners(&sprite([0.0; 3], 0.0, 0.5), [0.0, 0.0, 5.0]).is_none());
    assert!(billboard_corners(&sprite([f32::NAN, 0.0, 0.0], 1.0, 0.5), [0.0, 0.0, 5.0]).is_none());
    assert!(billboard_corners(&sprite([0.0; 3], 1.0, 0.5), [0.0, f32::INFINITY, 5.0]).is_none());
}

#[test]
fn draw_order_is_cutout_then_blend_each_far_to_near() {
    let thin = |mut s: Sprite3D| {
        s.tint = Color {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 0.5,
        };
        s
    };
    let cam = [0.0, 0.0, 10.0];
    let sprites = [
        thin(sprite([0.0, 0.0, 5.0], 1.0, 1.0)), // 0 blend, distance 5
        sprite([0.0, 0.0, 2.0], 1.0, 1.0),       // 1 cutout, 8
        thin(sprite([0.0, 0.0, 0.0], 1.0, 1.0)), // 2 blend, 10
        sprite([0.0, 0.0, 6.0], 1.0, 1.0),       // 3 cutout, 4
        sprite([0.0, 0.0, 2.0], 1.0, 1.0),       // 4 cutout, 8 (tie with 1)
    ];
    assert_eq!(
        depth_sprite_order(&sprites, cam),
        vec![(1, false), (4, false), (3, false), (2, true), (0, true)]
    );
}
