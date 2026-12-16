#!/usr/bin/env python3
"""Mutants of the walled-field path (collision::mesh_vs_sdf_field, physics3d::sdf_ccd_field);
each must turn a test of tests/walled_field.rs red. Run from the repository root with the
working tree committed (each mutant restores the file it changed):
    python3 scripts/walled_field_mutants.py
The base run must pass 3 tests; every mutant must fail at least one."""
import pathlib, re, subprocess, sys

CO, PH = "src/collision.rs", "src/physics3d.rs"
SHIM = ("&alice_physics::sdf_collider::ClosureSdfQuery::new("
        "|x: f32, y: f32, z: f32| alice_physics::sdf_collider::SdfQuery::query_distance(field, x, y, z), "
        "|x: f32, y: f32, z: f32| alice_physics::sdf_collider::SdfQuery::query_normal(field, x, y, z))")
M = [
    ("mesh: refusal read as no contact", CO,
     ".map_err(GameEngineError::WalledField)?;", ".unwrap_or(None);"),
    ("ccd: refusal read as no hit", PH,
     ".map_err(crate::ecs::GameEngineError::WalledField)?;", ".unwrap_or(None);"),
    ("mesh: clearance ignored", CO,
     "collide_point_sdf_field(to_fix(v.0), field, &frame)",
     f"collide_point_sdf_field(to_fix(v.0), {SHIM}, &frame)"),
    ("ccd: clearance ignored", PH,
     "        field,\n        &alice_physics::sdf_collider::SdfFrame::IDENTITY,",
     f"        {SHIM},\n        &alice_physics::sdf_collider::SdfFrame::IDENTITY,"),
]


def run():
    r = subprocess.run(["cargo", "test", "--features", "physics", "--test", "walled_field"],
                       capture_output=True, text=True)
    out = r.stdout + r.stderr
    passed = sum(int(x) for x in re.findall(r"test result: \w+\. (\d+) passed", out))
    failed = sorted(set(re.findall(r"^test (\S+) \.\.\. FAILED", out, re.M)))
    return r.returncode, passed, failed, ("error[" in out or "could not compile" in out)


def main():
    if subprocess.run(["git", "status", "--porcelain", "--", "src"], capture_output=True, text=True).stdout.strip():
        print("uncommitted changes under src; commit them first (each mutant restores the file)")
        return 1
    missing = [n for n, p, o, _ in M if pathlib.Path(p).read_text(encoding="utf-8").count(o) != 1]
    if missing:
        print(f"NOT APPLIED (anchor not found exactly once): {', '.join(missing)}")
        return 1
    rc, passed, failed, _ = run()
    print(f"BASE rc={rc} passed={passed} failed={failed}", flush=True)
    if rc != 0 or passed != 3:
        return 1
    survived = 0
    for name, path, old, new in M:
        p = pathlib.Path(path)
        src = p.read_text(encoding="utf-8")
        p.write_text(src.replace(old, new), encoding="utf-8")
        try:
            rc, passed, failed, cerr = run()
        finally:
            p.write_text(src, encoding="utf-8")
        verdict = "RED" if failed else ("BUILD FAILED (not red)" if cerr else "SURVIVED")
        survived += verdict != "RED"
        print(f"MUT {verdict} {name}: {failed}", flush=True)
    print(f"{len(M)} mutants, {survived} not red")
    return 1 if survived else 0


if __name__ == "__main__":
    sys.exit(main())
