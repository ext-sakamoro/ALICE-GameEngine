#!/usr/bin/env python3
"""Mutants of src/save_file.rs; each must turn a test red (tests/save_file.rs, or the module's own
tests). The mutants are made in a separate checkout of HEAD, never in the tree this is
run from, and that checkout is removed at the end. Run from the repository root with the files
committed:
    python3 scripts/save_file_mutants.py
The base run must pass exactly BASE tests; a mutant that does not build is not red.
No test takes the power away, so none can miss a sync alone: the mutants of the syncs change the
order of the steps, which the tests note."""
import hashlib, os, pathlib, re, shutil, subprocess, sys, tempfile

SRC = "src/save_file.rs"
FILES = [SRC, "tests/save_file.rs"]
RENAME = "        fs::rename(&temporary, self.path.join(name))?;\n"
SYNC = "        before(Step::SyncFile)?;\n        file.sync_all()?;\n        drop(file);\n        before(Step::Rename)?;\n" + RENAME
M = [
    ("the name given before the sync", SYNC,
     "        before(Step::Rename)?;\n" + RENAME + "        before(Step::SyncFile)?;\n        file.sync_all()?;\n        drop(file);\n"),
    ("written straight to the file", "let mut file = File::create(&temporary)?;",
     "fs::write(self.path.join(name), bytes)?;\n        let mut file = File::create(&temporary)?;"),
    ("a copy instead of a new name", RENAME, "        fs::copy(&temporary, self.path.join(name))?;\n"),
    ("the folder's sync not a step", "        before(Step::SyncFolder)?;\n", ""),
    ("no lock taken", "        lock.try_lock().map_err(", "        Ok::<(), TryLockError>(()).map_err("),
    ("the lock left to the last handle", "        let _ = self.lock.unlock();\n", ""),
    ("a shared lock", "lock.try_lock()", "lock.try_lock_shared()"),
    ("one in use said to be a failure", "TryLockError::WouldBlock => OpenError::InUse", "TryLockError::WouldBlock => OpenError::Io(io::ErrorKind::WouldBlock.into())"),
    ("what a stopped program left stays", "match fs::remove_file(path.join(TEMPORARY)) {", "match fs::metadata(path.join(TEMPORARY)).map(drop) {"),
    ("the folder not made", "        fs::create_dir_all(path)?;\n", ""),
    ("only the last folder made", "fs::create_dir_all(path)?;", "let _ = fs::create_dir(path);"),
    ("names outside the folder", "if own || !is_plain(name) {", "if own {"),
    ("its own names", "if own || !is_plain(name) {", "if (own && name.is_empty()) || !is_plain(name) {"),
    ("its own names in small letters only", "name.eq_ignore_ascii_case(own)", "name == *own"),
    ("a file too long cut off", "    if bytes.len() > most {\n", "    if false {\n"),
    ("the longest file refused", "    if bytes.len() > most {\n", "    if bytes.len() >= most {\n"),
    ("a file that cannot be read said to be absent", "Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),\n        opened => opened?,",
     "Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),\n        Ok(f) if f.metadata()?.is_dir() => return Ok(None),\n        opened => opened?,"),
    ("a relative folder taken", ".filter(|p| p.is_absolute())", ".filter(|p| !p.as_os_str().is_empty())"),
    ("the folder of the data itself", "is_plain(app).then(|| parent.join(app))", "is_plain(app).then_some(parent)"),
    ("a name that leaves the folder of the data", "is_plain(app).then(|| parent.join(app))", "Some(parent.join(app))"),
    ("the home for XDG_DATA_HOME", "            Some(data) => data,\n", "            Some(data) => path(\"HOME\").unwrap_or(data).join(\".local/share\"),\n"),
]
# not here: a lock that fails for another reason than being taken (no test can make one)
BASE = 10


def run(tree, env):
    total, failed, cerr = 0, set(), False
    for args in (["--test", "save_file"], ["--lib", "save_file::"]):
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
    tmp = pathlib.Path(tempfile.mkdtemp(prefix="save-file-mutants-"))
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
