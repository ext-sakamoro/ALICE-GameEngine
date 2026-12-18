#!/usr/bin/env python3
"""Mutants of the choice of src/window_surface.rs (what is done with each of the seven answers of
a surface); each must turn a unit test of the module red. The mutants are made in a separate
checkout of HEAD, never in the tree this is run from, and that checkout is removed at the end. Run
from the repository root with the file committed:
    python3 scripts/window_surface_mutants.py
The base run must pass 5 tests; every mutant must make one of them fail. The mapping from wgpu's
own enum (Got::of) needs a surface and has no mutant here."""
import hashlib, os, pathlib, re, shutil, subprocess, sys, tempfile

SRC = "src/window_surface.rs"
FILES = [SRC]
M = [
    ("an image that fits skipped", "self.counts.good += 1;\n                Step::Draw(t)",
     "self.counts.good += 1;\n                drop(t);\n                Step::Skip"),
    ("a suboptimal image skipped", "self.stale = true;\n                Step::Draw(t)",
     "self.stale = true;\n                drop(t);\n                Step::Skip"),
    ("a suboptimal image not configured again", "self.counts.suboptimal += 1;\n                self.stale = true;",
     "self.counts.suboptimal += 1;"),
    ("an outdated surface not configured again", "self.counts.outdated += 1;\n                self.stale = true;",
     "self.counts.outdated += 1;"),
    ("a lost surface skipped, not remade", "                self.stale = true;\n                Step::Remake",
     "                self.stale = true;\n                Step::Skip"),
    ("a lost device remade", "if let Some(reason) = device_lost {\n                    return Step::Fail(reason.to_string());\n                }",
     ""),
    ("remakes without a limit", "if self.remakes_in_a_row > MOST_REMAKES {", "if false {"),
    ("the remakes not started again", "        if !matches!(got, Got::Lost) {\n            self.remakes_in_a_row = 0;\n        }\n", ""),
    ("a validation error skipped", "Step::Fail(device_lost.map_or_else(|| invalid(error.as_deref()), str::to_string))",
     "{\n                drop(error);\n                Step::Skip\n            }"),
    ("a timeout counted as occluded", "self.counts.timeout += 1;", "self.counts.occluded += 1;"),
    ("a lost surface not counted", "                self.counts.lost += 1;\n", ""),
    ("a one-image caller given a suboptimal image as an error", "Got::Success(t) | Got::Suboptimal(t) => return Ok(t),",
     "Got::Success(t) => return Ok(t),\n        Got::Suboptimal(_) => \"surface: suboptimal\".into(),"),
    ("a one-image outdated named as a timeout", 'Got::Outdated => "surface: outdated, configure it again".into(),',
     'Got::Outdated => "surface: timeout".into(),'),
]
BASE = 5


def run(tree, env):
    total, failed, cerr = 0, set(), False
    r = subprocess.run(["cargo", "test", "--features", "window", "--lib", "window_surface::"], cwd=tree,
                       env=env, capture_output=True, text=True, encoding="utf-8", errors="replace")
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
    tmp = pathlib.Path(tempfile.mkdtemp(prefix="window-surface-mutants-"))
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
