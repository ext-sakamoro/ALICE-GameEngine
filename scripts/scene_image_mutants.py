#!/usr/bin/env python3
"""Mutants of src/scene_image.rs; each must turn a test of tests/scene_image.rs or the device
error tests in the module red. Needs a GPU adapter (the tests are #[ignore]d without one). Run from
the repository root:
    python3 scripts/scene_image_mutants.py                    every mutant
    python3 scripts/scene_image_mutants.py --shard I/N --out F the mutants of shard I of N, verdicts to F
    python3 scripts/scene_image_mutants.py --count DIR --shards N
                                                              every shard file in DIR, one verdict per mutant
The base run must pass every test of the two files, counted from their `#[test]` lines (more than
0). A mutant that does not compile, or whose run is not that many tests, is an error and not a
catch. The file is restored after each.
A shard holds the mutants whose place in MUTANTS is I modulo N, so the shards of one N split the list
with each mutant in exactly one. A shard file starts with `SHARD I/N`, has one `MUTANT <verdict> <name>`
line per mutant and ends with `END`; the count refuses a missing shard, a file without `END` (a job cut
off by its timeout), a mutant in no shard or in two, any verdict but RED, and a count of 0."""
import argparse
import pathlib
import re
import subprocess
import sys

TARGET = pathlib.Path("src/scene_image.rs")
# the files whose tests `run` runs: the module's own tests and the integration tests
TEST_FILES = (TARGET, pathlib.Path("tests/scene_image.rs"))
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


def expected_tests(texts: list[str]) -> int:
    """The number of `#[test]` lines in `texts`."""
    return sum(len(re.findall(r"^\s*#\[test\]", t, re.M)) for t in texts)


def base_ok(code: int, ran: int, expected: int) -> bool:
    """A base run counts when it passed, ran every counted test and counted more than none."""
    return code == 0 and expected > 0 and ran == expected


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


def shard(names: list[str], i: int, n: int) -> list[str]:
    """The names of shard `i` of `n`: the ones whose place in `names` is `i` modulo `n`."""
    if not 0 <= i < n:
        raise ValueError(f"shard {i} of {n}")
    return [name for k, name in enumerate(names) if k % n == i]


def count(names: list[str], found: list[tuple[str, str]], n: int) -> list[str]:
    """What is wrong with the shard files `found` ((path, text) of every matched file) of `n` shards
    over `names`: empty when each file starts with `SHARD i/n` of this `n`, each index has exactly one
    file, every mutant is RED in exactly one shard, each file is whole, and more than 0 were compared."""
    bad, seen, files = [], {}, {}
    for path, text in found:
        first = text.splitlines()[:1]
        m = re.match(r"SHARD (\d+)/(\d+)$", first[0]) if first else None
        if not m or int(m.group(2)) != n or int(m.group(1)) >= n:
            bad.append(f"{path}: first line {first[0] if first else '(empty)'!r} is not SHARD i/{n}")
        elif int(m.group(1)) in files:
            bad.append(f"shard {m.group(1)}/{n}: 2 files: {files[int(m.group(1))][0]}, {path}")
        else:
            files[int(m.group(1))] = (path, text)
    for i in range(n):
        if i not in files:
            bad.append(f"shard {i}/{n}: no file")
            continue
        lines = files[i][1].splitlines()
        if lines[-1] != "END":
            bad.append(f"shard {i}/{n}: no END line (cut off)")
        for line in lines:
            m = re.match(r"MUTANT (\S+) (.+)$", line)
            if m:
                seen.setdefault(m.group(2), []).append((i, m.group(1)))
    if not seen:
        bad.append("0 mutants compared")
    for name in names:
        got = seen.get(name, [])
        if len(got) != 1:
            bad.append(f"{name}: in {len(got)} shards")
        elif got[0][1] != "RED":
            bad.append(f"{name}: {got[0][1]}")
    bad += [f"{name}: not a mutant of the list" for name in seen if name not in names]
    return bad


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--shard", help="I/N: the mutants of shard I of N")
    ap.add_argument("--out", help="the shard file to write")
    ap.add_argument("--count", help="the directory of the shard files")
    ap.add_argument("--shards", type=int, help="N, with --count")
    a = ap.parse_args()
    names = [name for name, _, _ in MUTANTS]
    if a.count:
        files = [(str(f), f.read_text(encoding="utf-8"))
                 for f in sorted(pathlib.Path(a.count).rglob("mutants-shard-*.txt"))]
        bad = count(names, files, a.shards)
        for b in bad:
            print("COUNT", b)
        print(f"scene_image mutants: {len(files)} of {a.shards} shard files, {len(names)} mutants, {len(bad)} problems")
        return 1 if bad else 0
    picked = names
    if a.shard:
        i, n = (int(x) for x in a.shard.split("/"))
        picked = shard(names, i, n)
    # the shard file is written as the run goes, so a job cut off by its timeout leaves it without END
    log = pathlib.Path(a.out) if a.out else None
    if log:
        log.write_text(f"SHARD {a.shard}\n", encoding="utf-8")
    source = TARGET.read_text(encoding="utf-8")
    for name, old, _ in MUTANTS:
        if source.count(old) != 1:
            sys.exit(f"anchor found {source.count(old)} times: {name}")
    tests = expected_tests([f.read_text(encoding="utf-8") for f in TEST_FILES])
    code, ran, failed, text = run()
    print(f"BASE rc={code} ran={ran} counted={tests} failed={failed}", flush=True)
    if not base_ok(code, ran, tests):
        print(text[-4000:])
        return 1
    red = 0
    for name, old, new in MUTANTS:
        if name not in picked:
            continue
        TARGET.write_text(source.replace(old, new), encoding="utf-8")
        try:
            code, ran, failed, text = run()
        finally:
            TARGET.write_text(source, encoding="utf-8")
        verdict = "ERROR" if ran != tests else ("RED" if failed else "SURVIVED")
        red += verdict == "RED"
        print(f"MUTANT {verdict:8} ran={ran} {name}: {failed}", flush=True)
        if log:
            with log.open("a", encoding="utf-8") as f:
                f.write(f"MUTANT {verdict} {name}\n")
        if verdict == "ERROR":
            print(text[-2000:])
    print(f"scene_image mutants: {red} of {len(picked)} red" + (f" (shard {a.shard})" if a.shard else ""))
    if log:
        with log.open("a", encoding="utf-8") as f:
            f.write("END\n")
    return 0 if red == len(picked) and picked else 1


if __name__ == "__main__":
    sys.exit(main())
