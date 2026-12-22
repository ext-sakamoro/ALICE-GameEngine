#!/usr/bin/env python3
"""Mutants of src/ui_canvas.rs; each must turn a test of tests/ui_canvas.rs
(or the module's doc example) red. The mutants are made in a separate checkout of HEAD, never in the tree this is
run from, and that checkout is removed at the end. Run from the repository root with the two
files committed:
    python3 scripts/ui_canvas_mutants.py
The base run must pass 12 tests (11 in tests/ui_canvas.rs, 1 doc example); every mutant must make
one of them fail."""
import hashlib, os, pathlib, re, shutil, subprocess, sys, tempfile

SRC = "src/ui_canvas.rs"
FILES = [SRC, "tests/ui_canvas.rs"]
M = [
    ("the alpha of the source ignored", "let (ws, wd) = (sa * 255, da * (255 - sa));", "let (ws, wd) = (255 * 255, da * (255 - sa));"),
    ("the alpha under it ignored", "let (ws, wd) = (sa * 255, da * (255 - sa));", "let (ws, wd) = (sa * 255, 255 * (255 - sa));"),
    ("source and destination swapped", "u32::from(s[i]) * ws + u32::from(d[i]) * wd", "u32::from(d[i]) * ws + u32::from(s[i]) * wd"),
    ("a blend cut, not rounded", "(2 * n + d) / (2 * d)", "n / d"),
    ("a half goes down", "(2 * n + d) / (2 * d)", "(2 * n + d - 1) / (2 * d)"),
    ("the new alpha left opaque", "nearest(a, 255) as u8]", "255]"),
    ("translucent paint made opaque", "        self.paint(r, |_, _| colour);", "        self.paint(r, |_, _| [colour[0], colour[1], colour[2], 255]);"),
    ("the border's corners painted twice", "(0, thickness, thickness, inner_h),", "(0, 0, thickness, r.height),"),
    ("the border one pixel thinner", "        let t = u64::from(thickness);", "        let thickness = thickness.saturating_sub(1);\n        let t = u64::from(thickness);"),
    ("no right side", "            (right, thickness, thickness, inner_h),\n", ""),
    ("the lower side one row up", "let (low, right) = (r.height - thickness,", "let (low, right) = (r.height - thickness - 1,"),
    ("a thick border not filled", "if 2 * t >= w.min(h) {\n            self.fill(r, colour);\n            return;", "if 2 * t >= w.min(h) {\n            return;"),
    ("the stripes fall to the right", "diagonals[(u64::from(col) + u64::from(row) - start) as usize]", "diagonals[(u64::from(col) + u64::from(r.height - 1 - row)) as usize % diagonals.len()]"),
    ("the stripes from pixel corners", "let n = u128::from(start + i) + 1;", "let n = u128::from(start + i);"),
    ("cut stripes start at the canvas", "let n = u128::from(start + i) + 1;", "let n = u128::from(i) + 1;"),
    ("a diagonal off", "u64::from(row) - start) as usize]", "u64::from(row) - start + 1) as usize]"),
    ("a scaled width cut to 32 bits", "image.width.saturating_mul(scale)", "image.width.wrapping_mul(scale)"),
    ("a scaled height cut to 32 bits", "image.height.saturating_mul(scale)", "image.height.wrapping_mul(scale)"),
    ("a line's bytes not checked", "Self::new(l.width, l.height, &l.rgba)", "Ok(Self { width: l.width, height: l.height, rgba: &l.rgba })"),
    ("the stripes measured along x", "let side = 2 * u128::from(stripe)", "let side = u128::from(stripe)"),
    ("the stripe colours swapped", "if isqrt(n * n / side).is_multiple_of(2) {", "if !isqrt(n * n / side).is_multiple_of(2) {"),
    ("the root one too high", "            return x;", "            return x + 1;"),
    ("the root from below its start", "let mut x = n / 2 + 1;", "let mut x = n / 2;"),
    ("the image never mirrored", "if mirrored { image.width - 1 - c } else { c }", "c"),
    ("the mirror one pixel off", "image.width - 1 - c }", "(image.width - c) % image.width }"),
    ("the scale ignored down the rows", "image.at(c, row / scale)", "image.at(c, row % image.height)"),
    ("the image upside down", "image.at(c, row / scale)", "image.at(c, image.height - 1 - row / scale)"),
    ("one column too many", "let (x0, x1) = cut(left, r.width, self.width);", "let (x0, x1) = cut(left, r.width.saturating_add(1), self.width);"),
    ("one row too few", "let (y0, y1) = cut(top, r.height, self.height);", "let (y0, y1) = cut(top, r.height.saturating_sub(1), self.height);"),
    ("a cut shape starts at its own corner", "(x - left) as u32, (y - top) as u32", "(x - x0) as u32, (y - y0) as u32"),
    ("a side of 0 taken", "        if width == 0 || height == 0 {\n            return Err(CanvasError::Empty);\n        }\n        if width >", "        if width >"),
    ("the size cap removed", "if width > MAX_CANVAS_SIDE || height > MAX_CANVAS_SIDE {", "if false {"),
    ("the length not checked", "if found != expected {", "if found > expected {"),
]
BASE = 12


def run(tree, env):
    total, failed, cerr = 0, set(), False
    for args in (["--test", "ui_canvas"], ["--doc", "ui_canvas"]):
        r = subprocess.run(["cargo", "test", "--features", "ui,font", *args], cwd=tree, env=env,
                           capture_output=True, text=True, encoding="utf-8", errors="replace")
        out = r.stdout + r.stderr
        total += sum(int(x) for x in re.findall(r"test result: \w+\. (\d+) passed", out))
        failed |= set(re.findall(r"^test (.+?) \.\.\. FAILED", out, re.M))
        cerr |= "error[" in out or "could not compile" in out
    return total, sorted(failed), cerr


def sha(p):
    return hashlib.sha256(pathlib.Path(p).read_bytes()).hexdigest()


def main():
    dirty = subprocess.run(["git", "status", "--porcelain", "--", *FILES], capture_output=True,
                           text=True, encoding="utf-8", errors="replace").stdout.strip()
    if dirty:
        print(f"these differ from HEAD, commit them first (the mutants are made from HEAD):\n{dirty}")
        return 1
    tmp = pathlib.Path(tempfile.mkdtemp(prefix="ui-canvas-mutants-"))
    tree = tmp / "tree"
    subprocess.run(["git", "worktree", "add", "--detach", "-q", str(tree), "HEAD"], check=True)
    env = dict(os.environ)
    env.setdefault("CARGO_TARGET_DIR", str(pathlib.Path.cwd() / "target"))
    try:
        src = tree / SRC
        head = src.read_text(encoding="utf-8")
        head_sha = sha(src)
        missing = [n for n, o, _ in M if head.count(o) != 1]
        if missing:
            print(f"NOT APPLIED (anchor not found exactly once): {', '.join(missing)}")
            return 1
        total, failed, _ = run(tree, env)
        print(f"BASE passed={total} failed={failed}", flush=True)
        if failed or total != BASE:
            print(f"the base run must pass {BASE} tests")
            return 1
        survived = 0
        for name, old, new in M:
            src.write_text(head.replace(old, new), encoding="utf-8")
            try:
                total, failed, cerr = run(tree, env)
            finally:
                src.write_text(head, encoding="utf-8")
            if sha(src) != head_sha:
                print(f"the file was not restored after {name!r}; stopping")
                return 1
            verdict = "RED" if failed else ("BUILD FAILED (not red)" if cerr else "SURVIVED")
            survived += verdict != "RED"
            print(f"MUT {verdict} {name}: {failed}", flush=True)
        print(f"{len(M)} mutants, {survived} not red")
        return 1 if survived else 0
    finally:
        subprocess.run(["git", "worktree", "remove", "--force", str(tree)], check=False)
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
