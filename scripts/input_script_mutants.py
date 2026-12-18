#!/usr/bin/env python3
"""Mutants of src/input_script.rs; each must turn a test of tests/input_script.rs (or the
module's own unit test) red. The mutants are made in a separate checkout of HEAD, never in the
tree this is run from, and that checkout is removed at the end. Run from the repository root
with the two files committed:
    python3 scripts/input_script_mutants.py
The base run must pass 10 tests (9 in tests/input_script.rs, 1 in the module); every mutant must
make one of them fail."""
import hashlib, os, pathlib, re, shutil, subprocess, sys, tempfile

SRC = "src/input_script.rs"
FILES = [SRC, "tests/input_script.rs"]
M = [
    ("a frame going back is let through", "if frame < previous {", "if frame < previous && false {"),
    ("frames in any form", 'if n.to_string() != word {\n        return Err("the frame',
     'if false {\n        return Err("the frame'),
    ("numbers in any form", 'if v.to_string() != word {', 'if false {'),
    ("numbers not finite let through", "if !v.is_finite() {", "if false {"),
    ("a last line without its newline is dropped", 'return Err(bad("the last line has no newline"));',
     "break;"),
    ("an empty line is skipped", 'return Err(bad("an empty line"));', "continue;"),
    ("an empty script is read", "        if events.is_empty() {\n            return Err(ScriptError::Empty);\n        }\n        Ok(Self { events })",
     "        Ok(Self { events })"),
    ("a recorder with nothing gives a script", "        if self.events.is_empty() {\n            return Err(ScriptError::Empty);\n        }\n        Ok(InputScript {",
     "        Ok(InputScript {"),
    ("move written y then x", 'writeln!(out, "move {x} {y}")', 'writeln!(out, "move {y} {x}")'),
    ("replay does not clear the frame", "    pub fn step(&mut self, input: &mut InputState) -> u64 {\n        input.begin_frame();",
     "    pub fn step(&mut self, input: &mut InputState) -> u64 {"),
    ("replay applies the next frame early", "if e.frame != now {", "if e.frame > now + 1 {"),
    ("a move has no movement", "let delta = to - input.mouse_position();", "let delta = Vec2::ZERO;"),
    ("the recorder does not clear the frame", "    pub fn begin(&mut self, input: &mut InputState) {\n        input.begin_frame();",
     "    pub fn begin(&mut self, input: &mut InputState) {"),
    ("the recorder keeps every event in frame 0", "self.frame = Some(self.frame.map_or(0, |f| f + 1));",
     "self.frame = Some(0);"),
    ("a record before the first frame is kept in frame 0", "let frame = self.frame.ok_or(ScriptError::NotBegun)?;",
     "let frame = self.frame.unwrap_or(0);"),
    ("key-up read as key-down", '"key-up" => Ok(InputEvent::KeyUp(', '"key-up" => Ok(InputEvent::KeyDown('),
    ("button-up applied as a press", "Self::ButtonUp(b) => input.mouse_button_release(b),",
     "Self::ButtonUp(b) => input.mouse_button_press(b),"),
    ("too many words read as one", '        _ => Err("too many words"),\n    }\n}', '        [x, ..] => Ok(x),\n    }\n}'),
]
BASE = 10


def run(tree, env):
    total, failed, cerr = 0, set(), False
    for args in (["--test", "input_script"], ["--lib", "input_script::"]):
        r = subprocess.run(["cargo", "test", *args], cwd=tree, env=env, capture_output=True, text=True, encoding="utf-8", errors="replace")
        out = r.stdout + r.stderr
        total += sum(int(x) for x in re.findall(r"test result: \w+\. (\d+) passed", out))
        failed |= set(re.findall(r"^test (\S+) \.\.\. FAILED", out, re.M))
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
    tmp = pathlib.Path(tempfile.mkdtemp(prefix="input-script-mutants-"))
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
