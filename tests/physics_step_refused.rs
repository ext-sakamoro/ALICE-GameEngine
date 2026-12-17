//! A physics step that goes wrong reaches the caller as an error, through
//! `PhysicsWorld::step_fixed` / `update` and through `Engine::frame`; the
//! engine does not go on as if the step had run.
//!
//! The scene is the one ALICE-Physics uses for its own overflow flag: gravity
//! −2³⁰ m/s² and a fixed step of 2²⁰ s. The XPBD velocity `v + g·h` is then
//! −2⁵⁰ m/s after one step and the position prediction `x + v·h` is −2⁷⁰ m,
//! past the integer range of `Fix128` (|x| < 2⁶³), so the inner world raises
//! its sticky overflow flag in the first step. With `s` substeps the substep
//! is 2²⁰/s and the first prediction is −2⁷⁰/s², still out of range for every
//! `s ≤ 2³` (−2⁶⁴ at s = 8), which covers the default. ALICE-Physics returns
//! `Ok` from that step (no participant is registered), so only the engine's
//! own read of the flag turns it into an error.

#![cfg(feature = "physics")]

use alice_game_engine::ecs::GameEngineError;
use alice_game_engine::engine::{Engine, EngineConfig, EngineContext, System};
use alice_game_engine::physics3d::{BodyDesc, Broadphase, PhysicsConfig, PhysicsWorld};
use glam::Vec3;

const G: f32 = -1_073_741_824.0; // −2³⁰
const DT: f32 = 1_048_576.0; // 2²⁰
/// Upper bound on fixed steps per call; the error is expected in the first.
const MAX_STEPS: u32 = 4;

fn overflow_config() -> PhysicsConfig {
    PhysicsConfig {
        gravity: Vec3::new(0.0, G, 0.0),
        fixed_dt: DT,
        max_steps_per_update: MAX_STEPS,
        substeps: 1,
        broadphase: Broadphase::DynamicTree,
    }
}

#[test]
fn an_overflowing_step_is_an_error_and_later_steps_do_not_run() {
    let mut w = PhysicsWorld::new(overflow_config());
    let h = w.add_body(BodyDesc::dynamic(Vec3::ZERO, 1.0, 1.0));
    let mut ok_steps = 0;
    let err = loop {
        match w.step_fixed() {
            Ok(()) => {
                ok_steps += 1;
                assert!(ok_steps < MAX_STEPS, "no error after {ok_steps} steps");
            }
            Err(e) => break e,
        }
    };
    assert!(
        matches!(err, GameEngineError::PhysicsOverflow),
        "got {err:?}"
    );
    assert_eq!(
        ok_steps, 0,
        "the step that leaves the range is itself the error"
    );
    // Position and velocity as bits: the position saturates once it is out
    // of range, but each further step would still add g·h = −2⁵⁰ m/s to the
    // velocity, so a step that runs shows in it.
    let bits = |w: &PhysicsWorld| {
        (
            w.position(h).expect("body").to_array().map(f32::to_bits),
            w.velocity(h).expect("body").to_array().map(f32::to_bits),
        )
    };
    let after = bits(&w);
    for _ in 0..3 {
        assert!(matches!(
            w.step_fixed(),
            Err(GameEngineError::PhysicsOverflow)
        ));
    }
    assert_eq!(bits(&w), after, "a refused step leaves the world as it was");
}

#[test]
fn update_stops_at_the_first_bad_step() {
    let mut w = PhysicsWorld::new(overflow_config());
    w.add_body(BodyDesc::dynamic(Vec3::ZERO, 1.0, 1.0));
    let r = w.update(DT * MAX_STEPS as f32);
    assert!(
        matches!(r, Err(GameEngineError::PhysicsOverflow)),
        "got {r:?}"
    );
    // the left-over time was dropped, so a zero frame runs nothing
    assert_eq!(w.update(0.0).expect("no step runs"), 0);
}

#[test]
fn a_normal_world_steps_without_error() {
    let mut w = PhysicsWorld::new(PhysicsConfig::default());
    w.add_body(BodyDesc::dynamic(Vec3::new(0.0, 10.0, 0.0), 1.0, 0.5));
    for _ in 0..120 {
        w.step_fixed().expect("a normal step");
    }
}

struct Counter {
    updates: u32,
}

impl System for Counter {
    fn update(&mut self, _ctx: &mut EngineContext, _dt: f32) {
        self.updates += 1;
    }
}

#[test]
fn the_engine_stops_and_keeps_the_error() {
    let mut engine = Engine::new(EngineConfig {
        fixed_timestep: DT,
        max_fixed_steps_per_frame: MAX_STEPS,
        gravity: alice_game_engine::Vec3(Vec3::new(0.0, G, 0.0)),
        ..EngineConfig::default()
    });
    engine
        .context
        .physics
        .add_body(BodyDesc::dynamic(Vec3::ZERO, 1.0, 1.0));
    let mut sys = Counter { updates: 0 };
    engine.init(&mut sys);

    let mut frames = 0;
    while engine.frame(DT, &mut sys) {
        frames += 1;
        assert!(
            frames < MAX_STEPS,
            "the engine ran {frames} frames without stopping"
        );
    }
    assert_eq!(frames, 0, "the first frame's step leaves the range");
    assert!(!engine.is_running());
    assert_eq!(
        sys.updates, frames,
        "no user update in the frame that stopped"
    );
    assert!(
        matches!(engine.error(), Some(GameEngineError::PhysicsOverflow)),
        "got {:?}",
        engine.error()
    );
    assert!(
        !engine.frame(DT, &mut sys),
        "a stopped engine runs no more frames"
    );
    assert_eq!(sys.updates, frames);
}
