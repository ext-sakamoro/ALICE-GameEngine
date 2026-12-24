#!/usr/bin/env python3
"""Mutants of the window that shows a finished picture (src/picture_window.rs, the `Run` of
src/app.rs, the digit keys of src/window.rs); each must turn a test red. The mutants are made in a
separate checkout of HEAD, never in the tree this is run from, and that checkout is removed at the
end. Run from the repository root with the files committed, on a machine with a GPU adapter (a
software one will do):
    python3 scripts/picture_window_mutants.py
The base run must pass exactly BASE tests with none ignored. A mutant that does not build is not
red. What needs a real window (winit's events, the surface itself) has no mutant here."""
import hashlib, os, pathlib, re, shutil, subprocess, sys, tempfile

PIC, APP, WIN = "src/picture_window.rs", "src/app.rs", "src/window.rs"
FILES = [PIC, APP, WIN, "tests/picture_window.rs"]
RUNS = [
    ["--features", "window", "--test", "picture_window", "--", "--include-ignored"],
    ["--features", "window,physics", "--lib", "--", "app::run_tests::", "window::tests::map_key"],
]
BASE = [19, 17]
M = [
    # the copy pass
    ("an sRGB view", PIC, "        return Ok((format, twin));", "        return Ok((format, format));"),
    ("red and blue swapped", PIC, "return vec4<f32>(colour, 1.0);", "return vec4<f32>(colour.bgr, 1.0);"),
    ("alpha passed through", PIC, "colour = textureLoad(picture, q / (place.size / place.picture), 0).rgb;\n    } else {",
     "return textureLoad(picture, q / (place.size / place.picture), 0);\n    } else {"),
    ("the rest not black", PIC, "return vec4<f32>(0.0, 0.0, 0.0, 1.0);", "return vec4<f32>(0.01, 0.0, 0.0, 1.0);"),
    ("the shrunk picture taken from its corner", PIC,
     "colour = textureSampleLevel(picture, smooth_sampler, uv, 0.0).rgb;", "colour = vec3<f32>(uv, 0.0);"),
    ("a new picture never sent", PIC, "        queue.write_texture(\n", "        if rgba.is_empty() {\n            return Ok(());\n        }\n        #[cfg(any())]\n        queue.write_texture(\n"),
    # where it lies
    ("the multiple rounded up", PIC, "let times = (window.0 / picture.0).min(window.1 / picture.1);",
     "let times = window.0.div_ceil(picture.0).min(window.1.div_ceil(picture.1));"),
    ("the larger multiple", PIC, "let times = (window.0 / picture.0).min(window.1 / picture.1);",
     "let times = (window.0 / picture.0).max(window.1 / picture.1);"),
    ("not in the middle", PIC, "            x: (window.0 - width) / 2,", "            x: window.0 - width,"),
    ("the mouse in window pixels", PIC, "((at - f64::from(from)) * f64::from(picture) / f64::from(long)) as f32",
     "((at - f64::from(from)) + 0.0 * f64::from(picture) * f64::from(long)) as f32"),
    ("the mouse without the corner", PIC, "((at - f64::from(from)) * f64::from(picture)", "((at - 0.0 * f64::from(from)) * f64::from(picture)"),
    ("the border forgotten", PIC, "s.1.saturating_sub(border.1)", "s.1.saturating_sub(0 * border.1)"),
    # input
    ("all presses in one frame", PIC, "InputEvent::KeyDown(_) | InputEvent::ButtonDown(_) | InputEvent::Scroll(_)", "InputEvent::Scroll(_)"),
    ("only buttons end a frame", PIC, "InputEvent::KeyDown(_) | InputEvent::ButtonDown(_) | InputEvent::Scroll(_)", "InputEvent::ButtonDown(_) | InputEvent::Scroll(_)"),
    ("a move after the press in the same frame", PIC, "InputEvent::KeyDown(_) | InputEvent::ButtonDown(_) | InputEvent::Scroll(_)", "InputEvent::KeyDown(_) | InputEvent::Scroll(_)"),
    ("several wheel steps in one frame", PIC, "InputEvent::KeyDown(_) | InputEvent::ButtonDown(_) | InputEvent::Scroll(_)", "InputEvent::KeyDown(_) | InputEvent::ButtonDown(_)"),
    ("repeats queued", PIC, "        } else if !repeat {", "        } else if !repeat || down {"),
    ("nothing let go with the focus", PIC, "        for key in std::mem::take(&mut self.keys) {", "        for key in Vec::<Key>::new() {"),
    ("a button held after the focus went", PIC, "        for button in std::mem::take(&mut self.buttons) {", "        for button in Vec::<MouseButton>::new() {"),
    ("the wheel's own amount", PIC, "InputEvent::Scroll(lines.signum() as f32)", "InputEvent::Scroll(lines as f32)"),
    ("sideways a step", PIC, "if lines.is_finite() && lines != 0.0 {", "if lines.is_finite() {"),
    ("the pixels kept across a step in lines", PIC, "if lines.is_finite() && lines != 0.0 {\n            self.wheel = 0.0;", "if lines.is_finite() && lines != 0.0 {"),
    ("each small movement a step", PIC, "let steps = (self.wheel / WHEEL_STEP).trunc();", "let steps = self.wheel.signum();"),
    ("the rest of the sum lost", PIC, "        self.wheel -= steps * WHEEL_STEP;", "        self.wheel = 0.0 * steps;"),
    ("the rest kept when the wheel turns back", PIC, "if self.wheel * pixels < 0.0 {", "if self.wheel * pixels < f64::NEG_INFINITY {"),
    ("only the last movement of a frame", PIC, "        input.mouse_move(to, to - from);", "        input.mouse_move(to, (to - from) * 0.0);"),
    # programs without a picture
    ("another format without a picture", PIC, "    if !picture {\n        return Ok((format, format));\n    }\n", "    let _ = picture;\n"),
    ("Escape off by default", APP, "    fn escape_closes(&self) -> bool {\n        true", "    fn escape_closes(&self) -> bool {\n        false"),
    ("presses queued without a picture", APP, "        if self.picture_size.is_some() {\n            self.queue.key(key, down, repeat);", "        if true {\n            self.queue.key(key, down, repeat);"),
    ("physical pixels without a picture", APP, "attrs.with_inner_size(winit::dpi::LogicalSize::new(config.width, config.height))", "attrs.with_inner_size(winit::dpi::PhysicalSize::new(config.width, config.height))"),
    ("a rest without a picture", APP, "if self.picture_size.is_some() && !shown {", "if !shown {"),
    ("no rest while hidden", APP, "if self.picture_size.is_some() && !shown {", "if self.picture_size.is_some() && !shown && REST.is_zero() {"),
    ("digit keys one off", WIN, '"Digit4" | "Numpad4" => Some(Key::Num4)', '"Digit4" | "Numpad4" => Some(Key::Num5)'),
    # the picture and the failures
    ("the size of a picture not looked at", PIC, "if rgba.len() as u64 == wanted {", "if rgba.len() as u64 <= wanted {"),
    ("the same before the first", PIC, "            Self::Same if held => Ok(()),", "            Self::Same if held || !held => Ok(()),"),
    ("a new picture dropped", APP, "Picture::New(rgba) => keep(rgba),", "Picture::New(rgba) if rgba.is_empty() => keep(rgba),"),
    ("a failure returned as Ok", APP, "self.failure.map_or(ended, Err)", "self.failure.map_or(ended, |_| Ok(()))"),
    ("the last failure instead of the first", APP, "self.failure.get_or_insert(reason);", "self.failure = Some(reason);"),
    ("the loop's own error lost", APP, "self.failure.map_or(ended, Err)", "self.failure.map_or_else(|| ended.or(Ok(())), Err)"),
    ("the engine's error not looked at", APP, "if let Some(error) = engine.error() {", "if let Some(error) = engine.error().filter(|_| false) {"),
    ("the end of the images not a failure", APP, '            self.fail(format!("no more images: {reason}"));\n', "            drop(reason);\n"),
    ("the end not told", APP, "            self.callbacks.exiting();\n", ""),
    ("the end told twice", APP, "if self.engine.take().is_some() {", "if self.engine.is_some() {"),
    ("the end told to one that never started", APP, "if self.engine.take().is_some() {", "if self.engine.take().is_some() || self.failure.is_some() {"),
    ("frames after a failure", APP, "        self.state = AppState::Exiting;\n        self.failure", "        self.failure"),
]


def run(tree, env):
    """passed per run, names of the failed tests, whether a build failed"""
    totals, failed, cerr = [], set(), False
    for args in RUNS:
        r = subprocess.run(["cargo", "test", *args], cwd=tree, env=env, capture_output=True, text=True,
                           encoding="utf-8", errors="replace")
        out = r.stdout + r.stderr
        totals.append(sum(int(x) for x in re.findall(r"test result: \w+\. (\d+) passed", out)))
        failed |= set(re.findall(r"^test (.+?) \.\.\. FAILED", out, re.M))
        cerr |= "error[" in out or "could not compile" in out
        if failed or cerr:
            break
    return totals, sorted(failed), cerr


def sha(p):
    return hashlib.sha256(pathlib.Path(p).read_bytes()).hexdigest()


def main():
    dirty = subprocess.run(["git", "status", "--porcelain", "--", *FILES], capture_output=True,
                           text=True, encoding="utf-8", errors="replace").stdout.strip()
    if dirty:
        print(f"these differ from HEAD, commit them first (the mutants are made from HEAD):\n{dirty}")
        return 1
    tmp = pathlib.Path(tempfile.mkdtemp(prefix="picture-window-mutants-"))
    tree = tmp / "tree"
    subprocess.run(["git", "worktree", "add", "--detach", "-q", str(tree), "HEAD"], check=True)
    env = dict(os.environ)
    env.setdefault("CARGO_TARGET_DIR", str(pathlib.Path.cwd() / "target"))
    try:
        heads = {f: (tree / f).read_text(encoding="utf-8") for f in FILES}
        shas = {f: sha(tree / f) for f in FILES}
        missing = [n for n, f, old, _ in M if heads[f].count(old) != 1]
        if missing:
            print(f"NOT APPLIED (anchor not found exactly once): {', '.join(missing)}")
            return 1
        totals, failed, _ = run(tree, env)
        print(f"BASE passed={totals} failed={failed}", flush=True)
        if failed or totals != BASE:
            print(f"the base run must pass {BASE} tests")
            return 1
        survived = 0
        for name, file, old, new in M:
            src = tree / file
            src.write_text(heads[file].replace(old, new), encoding="utf-8")
            try:
                _, failed, cerr = run(tree, env)
            finally:
                src.write_text(heads[file], encoding="utf-8")
            if sha(src) != shas[file]:
                print(f"{file} was not restored after {name!r}; stopping")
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
