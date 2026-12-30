#!/usr/bin/env python3
"""Mutants of src/voices.rs; each must turn a test of tests/voices.rs red. The mutants are made
in a separate checkout of HEAD, never in the tree this is run from, and that checkout is removed at
the end. Run from the repository root with the files committed:
    python3 scripts/voices_mutants.py
The base run must pass exactly BASE tests; a mutant that does not build is not red."""
import hashlib, os, pathlib, re, shutil, subprocess, sys, tempfile

SRC = "src/voices.rs"
FILES = [SRC, "tests/voices.rs"]
M = [
    ("one after another", "            let mut sum = 0.0;\n", "            let mut sum = 0.0f32;\n            let mut first = true;\n"),
    ("the first one gives way", ".min_by_key(|&i| left(&self.on[i]))", ".next()"),
    ("the one with the most left gives way", ".min_by_key(", ".max_by_key("),
    ("no bend", "frame.fill(bend(sum * self.volume))", "frame.fill(sum * self.volume)"),
    ("a cut instead of a bend", "over / (over + room)", "1.0"),
    ("the sign lost", ".copysign(x)", ""),
    ("no number is loud", "    if x.is_nan() {\n        return 0.0;\n    }\n", ""),
    ("the gain not used", "sum += voice.gain * wave[voice.at]", "sum += wave[voice.at]"),
    ("the last sample left out", "if voice.at == wave.len()", "if voice.at + 1 >= wave.len()"),
    ("the volume at once", "step: 1.0 / (VOLUME_S * sample_rate as f32).max(1.0)", "step: 1.0"),
    ("the volume not used", "bend(sum * self.volume)", "bend(sum)"),
    ("the volume only falls", "(self.volume + self.step).min(self.wanted)", "self.volume"),
    ("silence stops the sounds", "                voice.at += 1;\n", "                voice.at += usize::from(self.volume > 0.0);\n"),
    ("a step for every channel", "                voice.at += 1;\n", "                voice.at = (voice.at + channels).min(wave.len());\n"),
    ("only the first channel", "frame.fill(bend(sum * self.volume))", "frame[0] = bend(sum * self.volume)"),
    ("the rest not silent", "        frames.into_remainder().fill(0.0);\n", ""),
    ("no channel stops it", "channels.max(1)", "channels"),
    ("a sound without samples begun", "self.bank.get(sound).is_none_or(Vec::is_empty)", "sound >= self.bank.len()"),
    ("a sound begun at no gain", "gain == 0.0 || ", ""),
    ("a gain above 1", "x.clamp(0.0, 1.0)", "x.max(0.0)"),
]
BASE = 5


def run(tree, env):
    total, failed, cerr = 0, set(), False
    for args in (["--features", "audio", "--test", "voices"],):
        r = subprocess.run(["cargo", "test", *args], cwd=tree, env=env,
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
    tmp = pathlib.Path(tempfile.mkdtemp(prefix="voices-mutants-"))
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
