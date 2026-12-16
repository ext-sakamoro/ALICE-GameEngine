//! Fields with walls through the GameEngine entry points (ALICE-Physics 6 refuses a field
//! whose distance is not trusted at the reach asked for):
//! - `mesh_vs_sdf_field` with clearance 0 is an error, not "no contact";
//! - `sdf_ccd_field` with clearance 0, and with a radius over the clearance, is an error;
//!   a radius within the clearance traces as before;
//! - a field without walls gives what the closure entry points gave on ALICE-Physics 5
//!   (the values of the unit tests in collision.rs / physics3d.rs), bit for bit the same
//!   through the closure and the field entries.
#![cfg(feature = "physics")]

use alice_game_engine::collision::{mesh_vs_sdf, mesh_vs_sdf_field};
use alice_game_engine::ecs::GameEngineError;
use alice_game_engine::math::Vec3 as MVec3;
use alice_game_engine::physics3d::{sdf_ccd, sdf_ccd_field, SdfQuery, WalledFieldRefusal};
use glam::Vec3;

/// The unit sphere at the origin, declaring walls with the given clearance.
struct Sphere {
    clearance: f32,
}

impl SdfQuery for Sphere {
    fn query_distance(&self, x: f32, y: f32, z: f32) -> f32 {
        Vec3::new(x, y, z).length() - 1.0
    }
    fn query_normal(&self, x: f32, y: f32, z: f32) -> (f32, f32, f32) {
        let n = Vec3::new(x, y, z).normalize_or(Vec3::Y);
        (n.x, n.y, n.z)
    }
    fn query_wall_clearance(&self) -> f32 {
        self.clearance
    }
}

fn verts() -> Vec<MVec3> {
    vec![
        MVec3::new(0.0, 0.0, 0.0),
        MVec3::new(0.5, 0.0, 0.0),
        MVec3::new(2.0, 0.0, 0.0),
    ]
}

#[test]
fn mesh_against_a_field_without_clearance_is_refused() {
    let got = mesh_vs_sdf_field(&verts(), &Sphere { clearance: 0.0 });
    assert!(
        matches!(
            got,
            Err(GameEngineError::WalledField(
                WalledFieldRefusal::NoClearance { .. }
            ))
        ),
        "{got:?}"
    );
}

#[test]
fn ccd_against_walls_closer_than_the_radius_is_refused() {
    let at = |clearance, radius| {
        sdf_ccd_field(
            &Sphere { clearance },
            Vec3::new(0.0, 0.0, 5.0),
            Vec3::new(0.0, 0.0, -10.0),
            radius,
            1.0,
            64,
        )
    };
    assert!(
        matches!(
            at(0.0, 0.1),
            Err(GameEngineError::WalledField(
                WalledFieldRefusal::NoClearance { .. }
            ))
        ),
        "{:?}",
        at(0.0, 0.1)
    );
    assert!(
        matches!(
            at(0.05, 0.1),
            Err(GameEngineError::WalledField(
                WalledFieldRefusal::ReachOverClearance { .. }
            ))
        ),
        "{:?}",
        at(0.05, 0.1)
    );
    // within the clearance the trace runs: head-on, t* = (5 - 1.1) / 10 = 0.39
    let h = at(0.5, 0.1)
        .expect("radius within the clearance")
        .expect("hits");
    assert!(
        h.time_of_impact <= 0.39 + 1e-6 && h.time_of_impact >= 0.39 - 2e-4,
        "t {}",
        h.time_of_impact
    );
}

#[test]
fn a_field_without_walls_gives_the_old_contacts() {
    let field = Sphere {
        clearance: f32::INFINITY,
    };
    let sdf_eval = |p: MVec3| p.length() - 1.0;
    let sdf_normal = |p: MVec3| p.normalize();
    let a = mesh_vs_sdf_field(&verts(), &field).expect("no walls");
    let b = mesh_vs_sdf(&verts(), &sdf_eval, &sdf_normal).expect("no walls");
    // the values of collision.rs `mesh_vs_sdf_contact` (ALICE-Physics 5)
    assert_eq!(a.len(), 2);
    assert!((a[0].penetration - 1.0).abs() < 1e-6);
    assert!((a[1].penetration - 0.5).abs() < 1e-6);
    assert!((a[1].normal.0 - Vec3::X).length() < 1e-6);
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.point, y.point);
        assert_eq!(x.penetration.to_bits(), y.penetration.to_bits());
    }
    let unit = |p: Vec3| p.length() - 1.0;
    let args = (
        Vec3::new(0.0, 0.0, 5.0),
        Vec3::new(0.0, 0.0, -10.0),
        0.1,
        1.0,
        64,
    );
    let f = sdf_ccd_field(&field, args.0, args.1, args.2, args.3, args.4)
        .expect("no walls")
        .expect("hits");
    let c = sdf_ccd(&unit, args.0, args.1, args.2, args.3, args.4)
        .expect("no walls")
        .expect("hits");
    // physics3d.rs `ccd_time_of_impact_matches_the_closed_form`
    assert!(f.time_of_impact <= 0.39 + 1e-6 && f.time_of_impact >= 0.39 - 2e-4);
    assert!(
        f.distance >= 0.1 - 1e-6 && f.distance <= 0.1 + 1.1e-3,
        "d {}",
        f.distance
    );
    assert_eq!(f.time_of_impact.to_bits(), c.time_of_impact.to_bits());
    assert_eq!(f.position, c.position);
}
