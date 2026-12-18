#!/usr/bin/env python3
"""Mutants of src/text_atlas.rs; each must turn a test of tests/text_atlas.rs, tests/text_line_image.rs
(or the module's doc example) red. The mutants are made in a separate checkout of HEAD, never in the tree this is
run from, and that checkout is removed at the end. Run from the repository root with the two
files committed:
    python3 scripts/text_atlas_mutants.py
The base run must pass 11 tests (7 in tests/text_atlas.rs, 3 in tests/text_line_image.rs,
1 doc example); every mutant must make
one of them fail. Dropping the clamp in byte_of is left out: `as u8` saturates, so it changes
nothing."""
import hashlib, os, pathlib, re, shutil, subprocess, sys, tempfile

SRC = "src/text_atlas.rs"
FILES = [SRC, "tests/text_atlas.rs", "tests/text_line_image.rs"]
M = [
    ("rows bottom first", "let row = n - 1 - top_row;", "let row = top_row;"),
    ("the distance sign turned", "coverage_edge_value(distance)", "coverage_edge_value(-distance)"),
    ("coverage truncated, not rounded", "(c * 255.0).round() as u8", "(c * 255.0) as u8"),
    ("a missing glyph drawn as a blank",
     ".map_err(|_| AtlasError::GlyphMissing(ch))?;",
     ".unwrap_or_else(|_| glyph_dispatcher::generate(' ', &params).expect(\"space\"));"),
    ("a char the atlas lacks skipped in a layout",
     "let p = self.glyphs.get(&ch).ok_or(AtlasError::GlyphMissing(ch))?;",
     "let Some(p) = self.glyphs.get(&ch) else { continue };"),
    ("a space given a quad", "drawn: f.data.iter().any(|d| *d < 0.0),", "drawn: true,"),
    ("every glyph in the first cell", "let cell = ((i % columns) * CELL, (i / columns) * CELL);",
     "let cell = (0, 0);"),
    ("the empty set built", "        if set.is_empty() {\n            return Err(AtlasError::Empty);\n", "        if set.is_empty() {\n"),
    ("advance ignored", "pen = p.advance.mul_add(size, pen);", "pen += size;"),
    ("y not flipped", "y0: -p.bbox_max[1] * size,", "y0: p.bbox_min[1] * size,"),
    ("x from the box max", "x0: p.bbox_min[0].mul_add(size, pen),", "x0: p.bbox_max[0].mul_add(size, pen),"),
    ("uv over the whole cell (no half-texel inset)",
     "u0: (p.cell.0 as f32 + 0.5) / w,\n                    v0: (p.cell.1 as f32 + 0.5) / h,\n                    u1: ((p.cell.0 + CELL) as f32 - 0.5) / w,\n                    v1: ((p.cell.1 + CELL) as f32 - 0.5) / h,",
     "u0: p.cell.0 as f32 / w,\n                    v0: p.cell.1 as f32 / h,\n                    u1: (p.cell.0 + CELL) as f32 / w,\n                    v1: (p.cell.1 + CELL) as f32 / h,"),
    ("v from the cell bottom", "v0: (p.cell.1 as f32 + 0.5) / h,", "v0: ((p.cell.1 + CELL) as f32 - 0.5) / h,"),
    ("u from the next cell", "u1: ((p.cell.0 + CELL) as f32 - 0.5) / w,", "u1: (p.cell.0 as f32 + 0.5) / w,"),
    ("inset only on u", "v0: (p.cell.1 as f32 + 0.5) / h,", "v0: p.cell.1 as f32 / h,"),
    ("line: rows from the bottom", "let t = ((y - q.y0) / h * last).round() as usize;",
     "let t = ((q.y1 - y) / h * last).round() as usize;"),
    ("line: columns mirrored", "let k = ((x - q.x0) / w * last).round() as usize;",
     "let k = ((q.x1 - x) / w * last).round() as usize;"),
    ("line: inked below the contour", "if tile[t * CELL as usize + k] >= 128 {",
     "if tile[t * CELL as usize + k] >= 64 {"),
    ("line: origin dropped", "origin: (-left as i32, -top as i32),", "origin: (0, 0),"),
    ("line: a size of 0 or less taken", "if !size.is_finite() || size <= 0.0 {", "if !size.is_finite() {"),
    ("line: pixel corners, not centres", "let x = left + col as f32 + 0.5;", "let x = left + col as f32;"),
    ("line: an image that inks nothing returned", "        if inked == 0 {\n            return Err(AtlasError::Empty);\n        }\n", ""),
    ("line: the size cap removed", "if span_x.is_nan() || span_y.is_nan() || span_x > side || span_y > side {", "if false {"),
]
BASE = 11


def run(tree, env):
    total, failed, cerr = 0, set(), False
    for args in (["--test", "text_atlas"], ["--test", "text_line_image"], ["--doc", "text_atlas"]):
        r = subprocess.run(["cargo", "test", "--features", "font", *args], cwd=tree, env=env,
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
    tmp = pathlib.Path(tempfile.mkdtemp(prefix="text-atlas-mutants-"))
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
