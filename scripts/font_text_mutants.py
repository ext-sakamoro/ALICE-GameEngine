#!/usr/bin/env python3
"""Mutants of src/font_text.rs and of the coverage painting in src/ui_canvas.rs; each must turn a
test of tests/font_text.rs (or the module's doc example) red. The mutants are made in a separate checkout of HEAD, never in the tree this is
run from, and that checkout is removed at the end. Run from the repository root with the
files committed:
    python3 scripts/font_text_mutants.py
The base run must pass 13 tests (12 in tests/font_text.rs, 1 doc example); every mutant must make
one of them fail."""
import hashlib, os, pathlib, re, shutil, subprocess, sys, tempfile

SRCS = ["src/font_text.rs", "src/ui_canvas.rs"]
FILES = [*SRCS, "tests/font_text.rs", "tests/fonts"]
M = [
    ("the pixel's corner measured, not its centre (rows)", "let y = (-(f64::from(row) + 0.5) - up) / size;", "let y = (-f64::from(row) - up) / size;"),
    ("the pixel's corner measured, not its centre (columns)", "[(f64::from(column) + 0.5 - right) / size, y]", "[(f64::from(column) - right) / size, y]"),
    ("the edge not moved outward", "reach - d * size", "0.5 - d * size"),
    ("the edge moved 0.005 pixels more", "reach - d * size", "reach + 0.005 - d * size"),
    ("the coverage cut, not rounded", "nearest(min64(max64(reach - d * size, 0.0), 1.0) * 255.0) as u8", "floor64(min64(max64(reach - d * size, 0.0), 1.0) * 255.0) as u8"),
    ("the coverage scaled to 256", "1.0) * 255.0) as u8", "1.0) * 256.0) as u8"),
    ("the box without the grown edge", "let reach = style.grow + 0.5;\n    let ((x0", "let reach = 0.5;\n    let ((x0"),
    ("the last column lost", "as i32..floor64(x1 * size + right + reach) as i32 + 1", "as i32..floor64(x1 * size + right + reach) as i32"),
    ("the last row lost", "floor64(-(y0 * size + up) + reach) as i32 + 1", "floor64(-(y0 * size + up) + reach) as i32"),
    ("a glyph's column not rounded", "nearest(start + pen) as i64", "floor64(start + pen) as i64"),
    ("a half goes left", "floor64(v + 0.5)\n", "-floor64(-v + 0.5)\n"),
    ("the rounding adds up along the line", "pen += g.advance + s.style.spacing;", "pen += nearest(g.advance + s.style.spacing);"),
    ("the spacing left out", "pen += g.advance + s.style.spacing;", "pen += g.advance;"),
    ("a dot line not started on a pixel", "style.dot_pitch.is_some() {\n            nearest(x)", "style.dot_pitch.is_some() {\n            x"),
    ("the dots not moved", "let (right, up) = style.dot_pitch.map_or(", "let (right, up) = None::<f64>.map_or("),
    ("the dots half a dot off", "(edge + 0.5) * pitch", "edge * pitch"),
    ("a contour's repeated first point counted once", ".contours\n            .iter()\n            .flatten()\n", ".contours\n            .iter()\n            .flat_map(|c| &c[usize::from(c.len() > 1 && c.first() == c.last())..])\n"),
    ("the dots moved down, not up", "pitch, size, -0.25)", "pitch, size, -0.75)"),
    ("the dots moved right, not left", "pitch, size, -0.75)", "pitch, size, -0.25)"),
    ("the dot at the origin put on a pixel", "nearest((0.5 - middle) / pitch)", "nearest((0.0 - middle) / pitch)"),
    ("the smaller coverage counts where glyphs meet", "*at = (*at).max(*v);", "*at = (*at).min(*v);"),
    ("the later glyph replaces the earlier", "*at = (*at).max(*v);", "*at = *v;"),
    ("a cut glyph starts at its own column", "if c >= left && c < right {", "if c < right {"),
    ("a glyph half off the left dropped", "*column > -(g.width as i64)", "*column >= 0"),
    ("a glyph half off the top dropped", "*row > -rows", "*row >= 0"),
    ("an unplanned character skipped", "            let g = s\n                .glyphs\n                .get(&ch)\n                .ok_or(TextError::NotPlanned { style: id, ch })?;", "            let Some(g) = s.glyphs.get(&ch) else {\n                continue;\n            };"),
    ("a place that is no number taken", "if !x.is_finite() {", "if false {"),
    ("a style out of range drawn", "if !style.is_usable() {", "if false {"),
    ("the coverage not scaling the alpha", "[ink[0], ink[1], ink[2], alpha]", "[ink[0], ink[1], ink[2], if v == 0 { 0 } else { ink[3] }]"),
    ("the ink's own alpha ignored", "nearest(u32::from(ink[3]) * u32::from(v), 255) as u8", "v"),
]
BASE = 13


def run(tree, env):
    total, failed, cerr = 0, set(), False
    for args in (["--test", "font_text"], ["--doc", "font_text"]):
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
    tmp = pathlib.Path(tempfile.mkdtemp(prefix="font-text-mutants-"))
    tree = tmp / "tree"
    subprocess.run(["git", "worktree", "add", "--detach", "-q", str(tree), "HEAD"], check=True)
    env = dict(os.environ)
    env.setdefault("CARGO_TARGET_DIR", str(pathlib.Path.cwd() / "target"))
    try:
        heads = {tree / s: (tree / s).read_text(encoding="utf-8") for s in SRCS}
        shas = {p: sha(p) for p in heads}
        missing = [n for n, o, _ in M if sum(h.count(o) for h in heads.values()) != 1]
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
            src = next(p for p, h in heads.items() if old in h)
            head = heads[src]
            src.write_text(head.replace(old, new), encoding="utf-8")
            try:
                total, failed, cerr = run(tree, env)
            finally:
                src.write_text(head, encoding="utf-8")
            if sha(src) != shas[src]:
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
