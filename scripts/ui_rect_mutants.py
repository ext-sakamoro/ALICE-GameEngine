#!/usr/bin/env python3
"""Mutants of Rect::contains in src/ui.rs; each must turn one of the module's rect tests red. The
mutants are made in a separate checkout of HEAD, never in the tree this is run from, and that
checkout is removed at the end. Run from the repository root with the file committed:
    python3 scripts/ui_rect_mutants.py
The base run must pass 4 tests; every mutant must make one of them fail."""
import hashlib, os, pathlib, re, shutil, subprocess, sys, tempfile

SRC = "src/ui.rs"
FILES = [SRC]
RULE = "px >= self.x && px < self.x + self.width && py >= self.y && py < self.y + self.height"
M = [
    ("all four edges in", RULE, RULE.replace("px < ", "px <= ").replace("py < ", "py <= ")),
    ("the right edge in", RULE, RULE.replace("px < ", "px <= ")),
    ("the bottom edge in", RULE, RULE.replace("py < ", "py <= ")),
    ("the left edge out", RULE, RULE.replace("px >= ", "px > ")),
    ("the top edge out", RULE, RULE.replace("py >= ", "py > ")),
]
BASE = 4


def run(tree, env):
    total, failed, cerr = 0, set(), False
    for args in (["--lib", "ui::tests::rect_"],):
        r = subprocess.run(["cargo", "test", "--features", "ui", *args], cwd=tree, env=env,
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
    tmp = pathlib.Path(tempfile.mkdtemp(prefix="ui-rect-mutants-"))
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
