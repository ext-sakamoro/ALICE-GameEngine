#!/usr/bin/env python3
"""Tests of scripts/host_read_dump_check.py on excerpts of real api_dump logs.

The fixtures in scripts/fixtures/host_read_dump/ are cut from the dumps of a lavapipe run of
tests/scene_image.rs: one readback each (begin, copy, the barriers on that command buffer,
the submit, the next wait), as the layer printed them, with wgpu's debug labels after values.

  a_covered.txt            the committed code: a HOST / HOST_READ barrier on the readback  PASS
  m0_no_barrier.txt        before_host_read emptied: no barrier after the copy             FAIL
  m1_transfer_barrier.txt  before_host_read to COPY_SRC: a barrier, but no HOST dst         FAIL
  no_readback.txt          a_covered.txt without its copy: nothing to compare              NOTRUN

Then every mutant of the line regex below must change at least one verdict.
"""

import re
import subprocess
import sys
import tempfile
from pathlib import Path

SCRIPT = Path(__file__).with_name("host_read_dump_check.py")
FIXTURES = Path(__file__).parent / "fixtures" / "host_read_dump"
CASES = [
    ("a_covered.txt", 0, "PASS", "readbacks=1|covered=1|waited=1"),
    ("m0_no_barrier.txt", 1, "FAIL", "readbacks=1|covered=0|waited=1"),
    ("m1_transfer_barrier.txt", 1, "FAIL", "readbacks=1|covered=0|waited=1"),
    ("no_readback.txt", 2, "NOTRUN", "readbacks=0|covered=0|waited=0"),
]
# (name, the regex text as it must appear in the checker, its replacement)
MUTANTS = [
    ("label not allowed", r"(?:\s+\[[^\]]*\])?", ""),
    ("flags not read", r"(?:\s+\((.*)\))?:?\s*$", r"()?:?\s*$"),
    ("label required", r"(?:\s+\[[^\]]*\])?", r"(?:\s+\[[^\]]*\])"),
    ("value takes one character", r"(\S+?)", r"(\S)"),
]


def verdicts(script):
    got = {}
    for name, _, _, _ in CASES:
        r = subprocess.run(
            [sys.executable, str(script), str(FIXTURES / name), name],
            capture_output=True,
            text=True,
        )
        got[name] = (r.returncode, r.stdout.strip())
    return got


def main():
    failures = []
    got = verdicts(SCRIPT)
    for name, rc, verdict, counts in CASES:
        code, line = got[name]
        if code != rc or f"|{verdict}|" not in line or counts not in line:
            failures.append(f"{name}: rc {code}, {line!r}; want rc {rc}, {verdict}, {counts}")
    compared = len(got)

    src = SCRIPT.read_text(encoding="utf-8")
    red = []
    for label, old, new in MUTANTS:
        start = src.index("FIELD = re.compile(")
        end = src.index("\n)", start)
        block = src[start:end]
        if block.count(old) != 1:
            failures.append(f"mutant {label!r}: its text is not found exactly once in the FIELD regex")
            continue
        mutated = src[:start] + block.replace(old, new) + src[end:]
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / SCRIPT.name
            path.write_text(mutated, encoding="utf-8")
            if verdicts(path) == got:
                failures.append(f"mutant {label!r} survived: every verdict unchanged")
            else:
                red.append(label)

    print(f"host_read_dump_check: {compared} fixtures compared, {len(red)}/{len(MUTANTS)} regex mutants red")
    if compared != len(CASES) or compared == 0:
        failures.append(f"compared {compared} fixtures, want {len(CASES)}")
    for f in failures:
        print("FAIL:", f)
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
