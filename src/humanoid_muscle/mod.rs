//! Unity Humanoid muscle values → humanoid bone rotations.
//!
//! A Unity `.anim` clip for a humanoid stores *muscle* values (about -1 ..= 1), not bone
//! rotations. This module turns a set of muscle values into the rotation of each bone, for
//! a rig given by its rest pose (VRM T-pose).
//!
//! # The law (measured, not assumed)
//!
//! Measured in Unity 6000.6.3f1 (`HumanPoseHandler.SetHumanPose`) on three VRM rigs of
//! different proportions, one muscle at a time and in six whole-body poses:
//!
//! * angle = `m * max_deg` for `m >= 0` and `m * |min_deg|` for `m < 0`, with the
//!   `HumanTrait` default limits (the table below); linear to the 0.001 rounding of the
//!   measurement.
//! * The arm, forearm, upper-leg and lower-leg twist muscles turn their own bone by half the
//!   angle and the child bone by the other half ([`TWIST_SHARE`]).
//! * Per bone: `G = R_parent_twist · Swing · Twist · N`, where `Twist` is the twist muscle
//!   (`dof` 0) about its axis, `Swing` is the two other muscles combined as one rotation
//!   (exponential map of `Σ angle·axis`), and `N` is the bone's neutral rotation (Unity's
//!   all-muscles-zero pose is not the T-pose: e.g. the upper legs sit 30° forward).
//! * Each muscle axis and each `N` are constant in a frame built from the rest bone
//!   direction (X = bone → child, Z = forward made orthogonal), so a law fitted on two rigs
//!   predicts the third ([`AxisSource::Law`]).
//!
//! `G` is a rotation in rest-world axes relative to the parent:
//! `W_bone = W_parent · R_parent⁻¹ · G · R_bone` (see [`local_rotation`]).
//!
//! # Coordinate space
//!
//! Every position, rotation and axis here is in **Unity's world space** as Unity sees the
//! imported rig: left-handed, Y up, the character facing +Z. A glTF / VRM file is
//! right-handed, so a caller reading one converts its rest pose into this space first and
//! converts the resulting rotations back.
//!
//! # Accuracy and limits (held-out rig, whole-body poses)
//!
//! Fitted on two rigs and judged on the third, every rig held out once: neck/head ≤ 4.7°,
//! shoulders ≤ 2.4°, upper/lower arms ≤ 2.8°, upper/lower legs ≤ 3.0°, feet ≤ 0.9°.
//!
//! The spine chain and the hands did not close under the bone-direction frame (held-out
//! error up to 17° for the spine and 12.6° for the hands with four frame definitions), so
//! their axes are **per-rig input** ([`AxisSource::PerRig`], [`MeasuredAxis`]), measured on
//! that rig. A rig without them gets [`MuscleError::MissingMeasuredAxis`]; there is no
//! guessed default. Fingers and toes are not covered: non-zero values on them are refused
//! ([`MuscleError::Uncovered`]).
//!
//! The hips are not driven by muscles: Unity keeps the body (mass-centre) rotation fixed and
//! counter-rotates the hips; a clip carries that rotation separately (`RootQ`).

mod table;

use std::collections::BTreeMap;

use glam::{DQuat, DVec3};

use crate::humanoid::HumanoidBone;

/// Share of a twist muscle's angle that its own bone takes; the child bone takes the rest.
/// Measured: the same 0.5 on all three rigs (Unity's default twist distribution).
pub const TWIST_SHARE: f64 = 0.5;

/// The `UpperChest` muscles' limit (degrees) folded into the chest when a rig has no upper
/// chest. **Additive approximation**: the folded angle is added to the chest muscle on the
/// chest's own axis. Measured residual on the chest with the fold: ≤ 4.9° (one rig) and
/// ≤ 3.0° (another) over the whole-body poses, against 19.7° / 17.9° without it.
pub const UPPER_CHEST_FOLD_DEG: f64 = 20.0;

/// Where a muscle's axis comes from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AxisSource {
    /// Constant axis in the bone frame built from the rest pose.
    Law([f64; 3]),
    /// Measured on the rig itself and passed in [`RigInput::measured`].
    PerRig,
}

/// One Unity humanoid muscle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MuscleDef {
    /// Unity's muscle name (`HumanTrait.MuscleName`), e.g. `"Left Arm Down-Up"`.
    pub name: &'static str,
    /// The bone the muscle turns.
    pub bone: HumanoidBone,
    /// 0 = twist, 1 and 2 = the two swing axes.
    pub dof: u8,
    /// `HumanTrait.GetMuscleDefaultMin` (degrees).
    pub min_deg: f64,
    /// `HumanTrait.GetMuscleDefaultMax` (degrees).
    pub max_deg: f64,
    /// Where the axis comes from.
    pub axis: AxisSource,
}

/// Every muscle the law covers.
#[must_use]
pub const fn muscles() -> &'static [MuscleDef] {
    table::MUSCLES
}

/// An axis measured on one rig, for a [`AxisSource::PerRig`] muscle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeasuredAxis {
    /// The muscle's axis in rest-world axes relative to the parent (unit vector).
    pub axis: [f64; 3],
    /// The bone's neutral rotation `N` ([x, y, z, w]).
    pub neutral: [f64; 4],
}

/// A rig: its rest pose and the axes measured on it.
#[derive(Debug, Clone, Default)]
pub struct RigInput {
    /// Rest (T-pose) world positions of the bones.
    pub rest_pos: BTreeMap<HumanoidBone, [f64; 3]>,
    /// Rest world rotations of the bones ([x, y, z, w]); identity for a normalised VRM.
    pub rest_rot: BTreeMap<HumanoidBone, [f64; 4]>,
    /// Axes for the [`AxisSource::PerRig`] muscles, by muscle name.
    pub measured: BTreeMap<String, MeasuredAxis>,
}

/// Why muscle values could not be turned into rotations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MuscleError {
    /// A per-rig muscle has no measured axis in [`RigInput::measured`].
    MissingMeasuredAxis(String),
    /// A bone the law needs is missing from the rest pose.
    MissingRestBone(HumanoidBone),
    /// Muscles with a non-zero value that the law does not cover (fingers, toes, unknown).
    Uncovered(Vec<String>),
    /// A muscle value or a rest input is not finite.
    NotFinite(String),
}

impl std::fmt::Display for MuscleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingMeasuredAxis(m) => {
                write!(f, "no measured axis for the per-rig muscle {m:?}")
            }
            Self::MissingRestBone(b) => write!(f, "the rest pose has no {b:?}"),
            Self::Uncovered(v) => write!(
                f,
                "muscles not covered by the law have values: {}",
                v.join(", ")
            ),
            Self::NotFinite(w) => write!(f, "not finite: {w}"),
        }
    }
}

impl std::error::Error for MuscleError {}

const fn q(v: [f64; 4]) -> DQuat {
    DQuat::from_xyzw(v[0], v[1], v[2], v[3])
}

const fn v3(v: [f64; 3]) -> DVec3 {
    DVec3::new(v[0], v[1], v[2])
}

const fn twist_bone(b: HumanoidBone) -> bool {
    use HumanoidBone as H;
    matches!(
        b,
        H::left_upper_arm
            | H::right_upper_arm
            | H::left_lower_arm
            | H::right_lower_arm
            | H::left_upper_leg
            | H::right_upper_leg
            | H::left_lower_leg
            | H::right_lower_leg
    )
}

/// The humanoid parent of `b` present in the rig (upper chest falls back to chest).
fn parent(rig: &RigInput, b: HumanoidBone) -> Option<HumanoidBone> {
    use HumanoidBone as H;
    let chest_top = if rig.rest_pos.contains_key(&H::upper_chest) {
        H::upper_chest
    } else {
        H::chest
    };
    Some(match b {
        H::spine | H::left_upper_leg | H::right_upper_leg => H::hips,
        H::chest => H::spine,
        H::upper_chest => H::chest,
        H::neck | H::left_shoulder | H::right_shoulder => chest_top,
        H::head => H::neck,
        H::left_upper_arm => H::left_shoulder,
        H::left_lower_arm => H::left_upper_arm,
        H::left_hand => H::left_lower_arm,
        H::right_upper_arm => H::right_shoulder,
        H::right_lower_arm => H::right_upper_arm,
        H::right_hand => H::right_lower_arm,
        H::left_lower_leg => H::left_upper_leg,
        H::left_foot => H::left_lower_leg,
        H::right_lower_leg => H::right_upper_leg,
        H::right_foot => H::right_lower_leg,
        _ => return None,
    })
}

fn pos(rig: &RigInput, b: HumanoidBone) -> Result<DVec3, MuscleError> {
    rig.rest_pos
        .get(&b)
        .map(|p| v3(*p))
        .ok_or(MuscleError::MissingRestBone(b))
}

/// The direction the bone frame's X axis follows, from rest positions.
fn bone_dir(rig: &RigInput, b: HumanoidBone) -> Result<DVec3, MuscleError> {
    use HumanoidBone as H;
    let to = |a: HumanoidBone, c: HumanoidBone| -> Result<DVec3, MuscleError> {
        Ok((pos(rig, c)? - pos(rig, a)?).normalize())
    };
    match b {
        // feet: towards the toes, flattened onto the ground plane
        H::left_foot | H::right_foot => {
            let t = if b == H::left_foot {
                H::left_toes
            } else {
                H::right_toes
            };
            let mut d = pos(rig, t)? - pos(rig, b)?;
            d.y = 0.0;
            Ok(d.normalize())
        }
        // the head has no child bone: it continues the neck
        H::head | H::neck => to(H::neck, H::head),
        H::left_shoulder => to(b, H::left_upper_arm),
        H::right_shoulder => to(b, H::right_upper_arm),
        H::left_upper_arm => to(b, H::left_lower_arm),
        H::right_upper_arm => to(b, H::right_lower_arm),
        H::left_lower_arm => to(b, H::left_hand),
        H::right_lower_arm => to(b, H::right_hand),
        H::left_upper_leg => to(b, H::left_lower_leg),
        H::right_upper_leg => to(b, H::right_lower_leg),
        H::left_lower_leg => to(b, H::left_foot),
        H::right_lower_leg => to(b, H::right_foot),
        _ => Err(MuscleError::MissingRestBone(b)),
    }
}

/// The bone frame: X along the bone, Z forward made orthogonal (up when the bone points forward).
fn frame(d: DVec3) -> DQuat {
    let r = if d.dot(DVec3::Z).abs() < 0.9 {
        DVec3::Z
    } else {
        DVec3::Y
    };
    let z = (r - d * r.dot(d)).normalize();
    let y = z.cross(d);
    DQuat::from_mat3(&glam::DMat3::from_cols(d, y, z))
}

fn neutral_law(b: HumanoidBone) -> Option<DQuat> {
    table::NEUTRAL
        .iter()
        .find(|(x, _)| *x == b)
        .map(|(_, n)| q(*n))
}

struct BoneAxes {
    axis: DVec3,
    neutral: DQuat,
}

fn axes_of(rig: &RigInput, m: &MuscleDef) -> Result<BoneAxes, MuscleError> {
    match m.axis {
        AxisSource::PerRig => {
            let a = rig
                .measured
                .get(m.name)
                .ok_or_else(|| MuscleError::MissingMeasuredAxis(m.name.to_string()))?;
            Ok(BoneAxes {
                axis: v3(a.axis).normalize(),
                neutral: q(a.neutral).normalize(),
            })
        }
        AxisSource::Law(af) => {
            let f = frame(bone_dir(rig, m.bone)?);
            let n = neutral_law(m.bone).ok_or(MuscleError::MissingRestBone(m.bone))?;
            Ok(BoneAxes {
                axis: f * v3(af),
                neutral: f * n * f.inverse(),
            })
        }
    }
}

fn angle_deg(m: &MuscleDef, v: f64) -> f64 {
    if v >= 0.0 {
        v * m.max_deg
    } else {
        v * -m.min_deg
    }
}

fn axis_rot(axis: DVec3, deg: f64) -> DQuat {
    DQuat::from_axis_angle(axis.normalize(), deg.to_radians())
}

/// Turn muscle values (Unity names, about -1 ..= 1) into each covered bone's rotation `G`
/// (rest-world axes, relative to the parent; see the module doc). Bones whose muscles are
/// all absent still get their neutral rotation. Missing names count as 0.
///
/// # Errors
///
/// [`MuscleError::NotFinite`] for a non-finite value or rest position,
/// [`MuscleError::Uncovered`] for non-zero values on muscles the law does not cover,
/// [`MuscleError::MissingMeasuredAxis`] when a per-rig muscle has no measured axis, and
/// [`MuscleError::MissingRestBone`] when a bone the law needs is not in the rest pose.
pub fn muscle_rotations(
    rig: &RigInput,
    values: &BTreeMap<String, f64>,
) -> Result<BTreeMap<HumanoidBone, [f64; 4]>, MuscleError> {
    for (k, v) in values {
        if !v.is_finite() {
            return Err(MuscleError::NotFinite(k.clone()));
        }
    }
    for (b, p) in &rig.rest_pos {
        if p.iter().any(|x| !x.is_finite()) {
            return Err(MuscleError::NotFinite(format!("rest position of {b:?}")));
        }
    }
    let has_upper_chest = rig.rest_pos.contains_key(&HumanoidBone::upper_chest);
    let table = muscles();
    let mut uncovered: Vec<String> = values
        .iter()
        .filter(|(k, v)| **v != 0.0 && !table.iter().any(|m| m.name == k.as_str()))
        .filter(|(k, _)| has_upper_chest || !k.starts_with("UpperChest "))
        .map(|(k, _)| k.clone())
        .collect();
    uncovered.sort();
    if !uncovered.is_empty() {
        return Err(MuscleError::Uncovered(uncovered));
    }
    let val = |name: &str| values.get(name).copied().unwrap_or(0.0);

    // muscles grouped by bone, in table order
    let mut by_bone: BTreeMap<HumanoidBone, Vec<&MuscleDef>> = BTreeMap::new();
    for m in table {
        if m.bone == HumanoidBone::upper_chest && !has_upper_chest {
            continue;
        }
        by_bone.entry(m.bone).or_default().push(m);
    }

    let mut neutral_of: BTreeMap<HumanoidBone, DQuat> = BTreeMap::new();
    let mut out = BTreeMap::new();
    // parents before children: the received twist needs the parent's neutral rotation
    let order = [
        HumanoidBone::spine,
        HumanoidBone::chest,
        HumanoidBone::upper_chest,
        HumanoidBone::neck,
        HumanoidBone::head,
        HumanoidBone::left_shoulder,
        HumanoidBone::right_shoulder,
        HumanoidBone::left_upper_arm,
        HumanoidBone::right_upper_arm,
        HumanoidBone::left_lower_arm,
        HumanoidBone::right_lower_arm,
        HumanoidBone::left_hand,
        HumanoidBone::right_hand,
        HumanoidBone::left_upper_leg,
        HumanoidBone::right_upper_leg,
        HumanoidBone::left_lower_leg,
        HumanoidBone::right_lower_leg,
        HumanoidBone::left_foot,
        HumanoidBone::right_foot,
    ];
    for b in order {
        let Some(ms) = by_bone.get(&b) else { continue };
        let mut twist = DQuat::IDENTITY;
        let mut swing = DVec3::ZERO;
        let mut neutral = None;
        for m in ms {
            let ax = axes_of(rig, m)?;
            neutral.get_or_insert(ax.neutral);
            let mut a = angle_deg(m, val(m.name));
            if b == HumanoidBone::chest && !has_upper_chest {
                let uc = m.name.replacen("Chest", "UpperChest", 1);
                a += val(&uc) * UPPER_CHEST_FOLD_DEG;
            }
            if m.dof == 0 && twist_bone(b) {
                a *= TWIST_SHARE;
            }
            if m.dof == 0 {
                twist = axis_rot(ax.axis, a);
            } else {
                swing += ax.axis * a.to_radians();
            }
        }
        let swing_q = if swing.length() < 1e-15 {
            DQuat::IDENTITY
        } else {
            DQuat::from_axis_angle(swing.normalize(), swing.length())
        };
        let mut g = swing_q * twist;
        // the half of the parent's twist that this bone receives, about the parent's bone axis
        if let Some(p) = parent(rig, b).filter(|p| twist_bone(*p)) {
            if let Some(pm) = by_bone.get(&p).and_then(|v| v.iter().find(|m| m.dof == 0)) {
                let pax = axes_of(rig, pm)?;
                let np = neutral_of.get(&p).copied().unwrap_or(pax.neutral);
                let a = (1.0 - TWIST_SHARE) * angle_deg(pm, val(pm.name));
                g = axis_rot(np.inverse() * pax.axis, a) * g;
            }
        }
        let n = neutral.unwrap_or(DQuat::IDENTITY);
        neutral_of.insert(b, n);
        let r = (g * n).normalize();
        out.insert(b, [r.x, r.y, r.z, r.w]);
    }
    Ok(out)
}

/// The bone's local (parent-relative) rotation for a rotation `g` from [`muscle_rotations`]:
/// `inverse(R_parent) · g · R_bone` with the rest world rotations. Identity rest rotations
/// (a normalised VRM) give `g` itself.
///
/// # Errors
///
/// [`MuscleError::MissingRestBone`] when `bone` has no humanoid parent the law knows.
pub fn local_rotation(
    rig: &RigInput,
    bone: HumanoidBone,
    g: [f64; 4],
) -> Result<[f64; 4], MuscleError> {
    let p = parent(rig, bone).ok_or(MuscleError::MissingRestBone(bone))?;
    let rp = rig.rest_rot.get(&p).map_or(DQuat::IDENTITY, |x| q(*x));
    let rb = rig.rest_rot.get(&bone).map_or(DQuat::IDENTITY, |x| q(*x));
    let l = (rp.inverse() * q(g) * rb).normalize();
    Ok([l.x, l.y, l.z, l.w])
}

/// The humanoid bone for a Unity bone name (`HumanTrait.BoneName`, e.g. `"LeftUpperArm"`,
/// `"Left Middle Proximal"`).
#[must_use]
pub fn bone_from_unity_name(name: &str) -> Option<HumanoidBone> {
    let mut snake = String::new();
    for (i, c) in name.chars().filter(|c| *c != ' ').enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            snake.push('_');
        }
        snake.push(c.to_ascii_lowercase());
    }
    HumanoidBone::all()
        .iter()
        .copied()
        .find(|b| format!("{b:?}") == snake)
}
