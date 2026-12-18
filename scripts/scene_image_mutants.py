#!/usr/bin/env python3
"""Mutants of src/scene_image.rs; each must turn a test of tests/scene_image.rs or the device
error tests in the module red. Needs a GPU adapter (the tests are #[ignore]d without one). Run from
the repository root:
    python3 scripts/scene_image_mutants.py
The base run must pass 14 tests. A mutant that does not compile, or whose run is not 14 tests, is an
error and not a catch. The file is restored after each."""
import pathlib
import re
import subprocess
import sys

TARGET = pathlib.Path("src/scene_image.rs")
TESTS = 14
MUTANTS = [
    # the implementation
    ("aspect ignored", "camera.view_proj(self.width as f32 / self.height as f32)", "camera.view_proj(1.0)"),
    ("near and far not ordered", "self.far > self.near && ", ""),
    ("rows read without padding", ".chunks_exact(self.stride as usize)", ".chunks_exact(row)"),
    ("1 sample per pixel", "const SAMPLES: u32 = 4;", "const SAMPLES: u32 = 1;"),
    ("device error dropped", "match loss(lost).or(reported) {", "match loss(lost).and(reported) {"),
    ("a lost device still used", "if let Some(e) = loss(lost) {", "if let Some(e) = loss(lost).filter(|_| false) {"),
    ("no poll before the call", "    // a destroyed device says so only through the lost callback, which runs at a poll\n    if let Err(e) = poll_due(device) {\n        return Err(SceneImageError::Device(e));\n    }\n", "    // a destroyed device says so only through the lost callback, which runs at a poll\n"),
    ("no poll after the call", "    let reported = validation.or(memory).map(|e| e.to_string());\n    if let Err(e) = poll_due(device) {\n        return Err(SceneImageError::Device(e));\n    }\n", "    let reported = validation.or(memory).map(|e| e.to_string());\n"),
    ("a failed draw's objects kept", "self.toon.forget_kept();", ""),
    ("a software adapter called hardware", "wgpu::DeviceType::Cpu => SceneAdapterKind::Software,", "wgpu::DeviceType::Cpu => SceneAdapterKind::Hardware,"),
    ("an unknown adapter called hardware", "wgpu::DeviceType::VirtualGpu | wgpu::DeviceType::Other => SceneAdapterKind::Unknown,", "wgpu::DeviceType::VirtualGpu | wgpu::DeviceType::Other => SceneAdapterKind::Hardware,"),
    # the wiring
    ("the part's own matrix kept", "p.params.view_proj = view_proj;", ""),
    ("sprites face the target, not the eye", "camera.eye.0.to_array(),", "camera.target.0.to_array(),"),
    ("no sprite passed on", "                sprites,\n                &images,", "                &sprites[..0],\n                &images,"),
    ("images in the wrong order", "self.images.iter().collect();", "self.images.iter().rev().collect();"),
    ("clear colour not passed on", "&seen, &[], clear, &self.view", "&seen, &[], [0.0; 4], &self.view"),
]


def run() -> tuple[int, int, list[str], str]:
    """Return code, tests run, the failed tests and the output of both test binaries."""
    code, ran, failed, out = 0, 0, [], ""
    for target in (["--lib", "scene_image"], ["--test", "scene_image"]):
        r = subprocess.run(
            ["cargo", "test", "--features", "gpu", *target, "--", "--include-ignored", "--test-threads", "1"],
            capture_output=True, encoding="utf-8", errors="replace", check=False,
        )
        text = r.stdout + r.stderr
        code |= r.returncode
        for ok, bad in re.findall(r"test result: \w+\. (\d+) passed; (\d+) failed", text):
            ran += int(ok) + int(bad)
        failed += re.findall(r"^test (\S+)(?: - should panic)? \.\.\. FAILED", text, re.M)
        out += text
    return code, ran, sorted(set(failed)), out


def main() -> int:
    source = TARGET.read_text(encoding="utf-8")
    for name, old, _ in MUTANTS:
        if source.count(old) != 1:
            sys.exit(f"anchor found {source.count(old)} times: {name}")
    code, ran, failed, out = run()
    print(f"BASE rc={code} ran={ran} failed={failed}", flush=True)
    if code != 0 or ran != TESTS:
        print(out[-4000:])
        return 1
    red = 0
    for name, old, new in MUTANTS:
        TARGET.write_text(source.replace(old, new), encoding="utf-8")
        try:
            code, ran, failed, out = run()
        finally:
            TARGET.write_text(source, encoding="utf-8")
        verdict = "ERROR" if ran != TESTS else ("RED" if failed else "SURVIVED")
        red += verdict == "RED"
        print(f"MUTANT {verdict:8} ran={ran} {name}: {failed}", flush=True)
        if verdict == "ERROR":
            print(out[-2000:])
    print(f"scene_image mutants: {red} of {len(MUTANTS)} red")
    return 0 if red == len(MUTANTS) else 1


if __name__ == "__main__":
    sys.exit(main())
