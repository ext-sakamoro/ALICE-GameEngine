#!/usr/bin/env python3
"""Mutants of the depth-sprite path (sprite_render / vrm_render keep path); each must turn a named
test of tests/depth_sprite_scene.rs or tests/depth_sprite_corners.rs red. Needs a GPU adapter
(the scene tests are #[ignore]d without one). Run from the repository root:
    python3 scripts/depth_sprite_mutants.py
The base run must pass 17 tests; every mutant must fail at least one, and the file is restored
after each."""
import pathlib, re, subprocess, sys
SR, VR = "src/sprite_render.rs", "src/vrm_render.rs"
M = [
 ("sprite pass clears depth instead of loading it", SR,
  "                            load: wgpu::LoadOp::Load,\n                            store: wgpu::StoreOp::Discard,",
  "                            load: wgpu::LoadOp::Clear(1.0),\n                            store: wgpu::StoreOp::Discard,"),
 ("3D pass discards its depth when keeping", VR,
  "                            store: if keep {\n                                wgpu::StoreOp::Store\n                            } else {\n                                wgpu::StoreOp::Discard",
  "                            store: if keep {\n                                wgpu::StoreOp::Discard\n                            } else {\n                                wgpu::StoreOp::Discard"),
 ("3D pass discards its multisample colour when keeping", VR,
  "store: if msaa.is_some() && !keep {", "store: if msaa.is_some() {"),
 ("sprite pass clears the 3D colour", SR,
  "                            load: wgpu::LoadOp::Load,\n                            store: if scene.msaa().is_some() {",
  "                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),\n                            store: if scene.msaa().is_some() {"),
 ("cutout writes no depth", SR, 'let cutout = pipeline("fs_cutout", true);', 'let cutout = pipeline("fs_cutout", false);'),
 ("blend pipeline writes depth", SR, 'let blend = pipeline("fs_blend", false);', 'let blend = pipeline("fs_blend", true);'),
 ("cutout threshold 0.01", SR, "if (c.a < 0.5) {", "if (c.a < 0.01) {"),
 ("sample mismatch accepted", SR, "if scene.samples() != self.samples {", "if false && scene.samples() != self.samples {"),
 ("sprite pass does not resolve", SR, "resolve_target: scene.msaa().map(|_| view),", "resolve_target: None,"),
 ("bias ignored", SR, "let b = sprite.billboard_bias;", "let b = 1.0_f32 + 0.0 * sprite.billboard_bias;"),
 ("lerp reversed", SR,
  "        n0[0].mul_add(1.0 - b, n1[0] * b),\n        0.0,\n        n0[2].mul_add(1.0 - b, n1[2] * b),",
  "        n1[0].mul_add(1.0 - b, n0[0] * b),\n        0.0,\n        n1[2].mul_add(1.0 - b, n0[2] * b),"),
 ("no flip behind the plane", SR, "let n0 = if to_cam[2] < 0.0 {", "let n0 = if false && to_cam[2] < 0.0 {"),
]
def run():
    r = subprocess.run(["cargo","test","--features","gpu","--no-fail-fast","--test","depth_sprite_scene","--test","depth_sprite_corners","--","--include-ignored","--test-threads","1"],capture_output=True,text=True)
    out = r.stdout + r.stderr
    ran = sum(int(x) for x in re.findall(r"test result: \w+\. (\d+) passed", out)) + sum(int(x) for x in re.findall(r"(\d+) failed", out))
    failed = sorted(set(re.findall(r"^test (\S+) \.\.\. FAILED", out, re.M)))
    return r.returncode, ran, failed, ("error[" in out or "could not compile" in out)
if "--only" not in sys.argv:
    rc, ran, failed, cerr = run()
    print(f"BASE rc={rc} ran={ran} failed={failed}"); assert rc == 0 and ran == 17, "base must be green with 17 tests"
survived = 0
for name, path, old, new in M:
    p = pathlib.Path(path); src = p.read_text(encoding="utf-8")
    assert src.count(old) == 1, f"anchor not once: {name}"
    p.write_text(src.replace(old, new), encoding="utf-8")
    try:
        rc, ran, failed, cerr = run()
    finally:
        p.write_text(src, encoding="utf-8")
    verdict = "RED" if failed else ("RED(compile)" if cerr else "SURVIVED")
    survived += verdict == "SURVIVED"
    print(f"MUT {verdict:13} ran={ran:2} {name}: {failed}", flush=True)
print(f"{len(M)} mutants, {survived} survived")
sys.exit(1 if survived else 0)

