//! Oracle for `humanoid_muscle`: bone rotations Unity produced for a rig the law was not
//! fitted on.
//!
//! Data: `tests/data/humanoid_muscle_seed_san.json`, measured in Unity 6000.6.3f1 with
//! UniVRM v0.131.4 on Seed-san.vrm ((c) VirtualCast, Inc., VRM Public License 1.0, credit
//! required; vrm-c/vrm-specification 837f156d, sha256 624d0d55…). The file holds only bone
//! positions and rotations: the rest pose, the axes measured on this rig for the per-rig
//! muscles (spine chain, hands), and seven whole-body poses (all muscles 0, then six with
//! every muscle set at once from a fixed seed).
//!
//! The law's constants were fitted on two other rigs, so this rig is held out.
//!
//! Tolerances per bone group (degrees), from the held-out maxima over three rigs with about
//! 1.3x headroom: neck/head 4.7 → 6.0, shoulders 2.4 → 3.2, arms 2.8 → 3.6, legs 3.0 → 3.9,
//! feet 0.9 → 1.2. The spine chain and the hands use this rig's measured axes; their
//! measured-rig maxima were 6.1° (spine, worst rig) and 3.7° (hands) → 8.0 / 5.0.

use std::collections::BTreeMap;

use alice_game_engine::humanoid::HumanoidBone as H;
use alice_game_engine::humanoid_muscle::{self as hm, MeasuredAxis, MuscleError, RigInput};
use glam::DQuat;
use serde_json::Value;

const DATA: &str = include_str!("data/humanoid_muscle_seed_san.json");

fn q4(v: &Value) -> [f64; 4] {
    let a = v.as_array().expect("quaternion array");
    [0, 1, 2, 3].map(|i| a[i].as_f64().expect("number"))
}

fn q3(v: &Value) -> [f64; 3] {
    let a = v.as_array().expect("vector array");
    [0, 1, 2].map(|i| a[i].as_f64().expect("number"))
}

fn dq(v: [f64; 4]) -> DQuat {
    DQuat::from_xyzw(v[0], v[1], v[2], v[3])
}

fn angle_deg(a: DQuat, b: DQuat) -> f64 {
    2.0 * a.dot(b).abs().min(1.0).acos().to_degrees()
}

/// One measured pose: muscle values by name, bone world rotations by Unity bone name.
type Pose = (BTreeMap<String, f64>, BTreeMap<String, [f64; 4]>);

struct Oracle {
    rig: RigInput,
    rest_by_name: BTreeMap<String, [f64; 4]>,
    poses: Vec<Pose>,
}

fn load() -> Oracle {
    let j: Value = serde_json::from_str(DATA).expect("oracle json");
    let mut rig = RigInput::default();
    for (k, v) in j["rest_pos"].as_object().expect("rest_pos") {
        if let Some(b) = hm::bone_from_unity_name(k) {
            rig.rest_pos.insert(b, q3(v));
        }
    }
    let mut rest_by_name = BTreeMap::new();
    for (k, v) in j["rest"].as_object().expect("rest") {
        rest_by_name.insert(k.clone(), q4(v));
        if let Some(b) = hm::bone_from_unity_name(k) {
            rig.rest_rot.insert(b, q4(v));
        }
    }
    for (k, v) in j["measured"].as_object().expect("measured") {
        rig.measured.insert(
            k.clone(),
            MeasuredAxis {
                axis: q3(&v["axis"]),
                neutral: q4(&v["neutral"]),
            },
        );
    }
    let poses = j["poses"]
        .as_array()
        .expect("poses")
        .iter()
        .map(|p| {
            let m = p["muscles"]
                .as_object()
                .expect("muscles")
                .iter()
                .map(|(k, v)| (k.clone(), v.as_f64().expect("value")))
                .collect();
            let b = p["bones"]
                .as_object()
                .expect("bones")
                .iter()
                .map(|(k, v)| (k.clone(), q4(v)))
                .collect();
            (m, b)
        })
        .collect();
    Oracle {
        rig,
        rest_by_name,
        poses,
    }
}

/// Unity bone name of a humanoid bone, as the probe wrote it.
fn unity_name(b: H) -> String {
    let s = format!("{b:?}");
    s.split('_')
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_ascii_uppercase().to_string() + c.as_str())
                .unwrap_or_default()
        })
        .collect()
}

fn parent_name(b: H, has_upper_chest: bool) -> &'static str {
    match b {
        H::spine => "Hips",
        H::chest => "Spine",
        H::upper_chest => "Chest",
        H::neck | H::left_shoulder | H::right_shoulder => {
            if has_upper_chest {
                "UpperChest"
            } else {
                "Chest"
            }
        }
        H::head => "Neck",
        H::left_upper_arm => "LeftShoulder",
        H::left_lower_arm => "LeftUpperArm",
        H::left_hand => "LeftLowerArm",
        H::right_upper_arm => "RightShoulder",
        H::right_lower_arm => "RightUpperArm",
        H::right_hand => "RightLowerArm",
        H::left_upper_leg | H::right_upper_leg => "Hips",
        H::left_lower_leg => "LeftUpperLeg",
        H::left_foot => "LeftLowerLeg",
        H::right_lower_leg => "RightUpperLeg",
        H::right_foot => "RightLowerLeg",
        _ => unreachable!("not a covered bone: {b:?}"),
    }
}

/// Only the muscles the law covers (fingers, toes, eyes, jaw dropped by the test, not by the law).
fn covered(values: &BTreeMap<String, f64>, has_upper_chest: bool) -> BTreeMap<String, f64> {
    values
        .iter()
        .filter(|(k, _)| {
            hm::muscles().iter().any(|m| m.name == k.as_str())
                || (k.starts_with("UpperChest ") && !has_upper_chest)
        })
        .map(|(k, v)| (k.clone(), *v))
        .collect()
}

fn group(b: H) -> (&'static str, f64) {
    match b {
        H::neck | H::head => ("neck/head", 6.0),
        H::left_shoulder | H::right_shoulder => ("shoulders", 3.2),
        H::left_upper_arm | H::right_upper_arm | H::left_lower_arm | H::right_lower_arm => {
            ("arms", 3.6)
        }
        H::left_upper_leg | H::right_upper_leg | H::left_lower_leg | H::right_lower_leg => {
            ("legs", 3.9)
        }
        H::left_foot | H::right_foot => ("feet", 1.2),
        H::spine | H::chest | H::upper_chest => ("spine (measured)", 8.0),
        H::left_hand | H::right_hand => ("hands (measured)", 5.0),
        _ => unreachable!(),
    }
}

/// The actual `G` of a bone in a pose: R_parent · W_parent⁻¹ · W_bone · R_bone⁻¹.
fn actual_g(o: &Oracle, bones: &BTreeMap<String, [f64; 4]>, b: H) -> DQuat {
    let has_uc = o.rig.rest_pos.contains_key(&H::upper_chest);
    let (bn, pn) = (unity_name(b), parent_name(b, has_uc).to_string());
    let rp = dq(o.rest_by_name[&pn]);
    let rb = dq(o.rest_by_name[&bn]);
    rp * dq(bones[&pn]).inverse() * dq(bones[&bn]) * rb.inverse()
}

#[test]
fn held_out_rig_matches_unity_within_group_tolerances() {
    let o = load();
    let has_uc = o.rig.rest_pos.contains_key(&H::upper_chest);
    let mut compared = 0usize;
    let mut worst: BTreeMap<&str, f64> = BTreeMap::new();
    let mut fails = Vec::new();
    for (i, (muscles, bones)) in o.poses.iter().enumerate() {
        let g = hm::muscle_rotations(&o.rig, &covered(muscles, has_uc))
            .expect("covered muscles convert");
        for (b, q) in &g {
            let (name, tol) = group(*b);
            let e = angle_deg(dq(*q), actual_g(&o, bones, *b));
            compared += 1;
            let w = worst.entry(name).or_insert(0.0);
            *w = w.max(e);
            if e > tol {
                fails.push(format!("pose {i} {b:?}: {e:.2}° > {tol}°"));
            }
        }
    }
    eprintln!("compared {compared}, worst per group: {worst:?}");
    assert!(compared >= 7 * 15, "too few bones compared: {compared}");
    assert!(fails.is_empty(), "{}", fails.join("; "));
}

#[test]
fn a_rig_without_measured_spine_axes_is_refused() {
    let mut o = load();
    o.rig.measured.clear();
    let r = hm::muscle_rotations(&o.rig, &BTreeMap::new());
    assert!(
        matches!(r, Err(MuscleError::MissingMeasuredAxis(_))),
        "{r:?}"
    );
}

#[test]
fn values_on_uncovered_muscles_are_refused() {
    let o = load();
    let v = BTreeMap::from([("Left Thumb 1 Stretched".to_string(), 0.3)]);
    assert_eq!(
        hm::muscle_rotations(&o.rig, &v),
        Err(MuscleError::Uncovered(
            vec!["Left Thumb 1 Stretched".into()]
        ))
    );
    let nan = BTreeMap::from([("Left Arm Down-Up".to_string(), f64::NAN)]);
    assert!(matches!(
        hm::muscle_rotations(&o.rig, &nan),
        Err(MuscleError::NotFinite(_))
    ));
}

#[test]
fn single_muscle_angle_follows_the_limits() {
    // with every other muscle 0, the angle between the m = +1 and m = 0 rotations of a
    // single-axis bone is the muscle's max limit (Neck Nod Down-Up: 40°), and m = -0.5 gives half the min
    let o = load();
    let zero = hm::muscle_rotations(&o.rig, &BTreeMap::new()).expect("zero");
    let one = hm::muscle_rotations(
        &o.rig,
        &BTreeMap::from([("Neck Nod Down-Up".to_string(), 1.0)]),
    )
    .expect("one");
    let half = hm::muscle_rotations(
        &o.rig,
        &BTreeMap::from([("Neck Nod Down-Up".to_string(), -0.5)]),
    )
    .expect("half");
    let a1 = angle_deg(dq(one[&H::neck]), dq(zero[&H::neck]));
    let a2 = angle_deg(dq(half[&H::neck]), dq(zero[&H::neck]));
    assert!((a1 - 40.0).abs() < 1e-9, "{a1}");
    assert!((a2 - 20.0).abs() < 1e-9, "{a2}");
}
