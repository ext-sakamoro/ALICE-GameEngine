#!/usr/bin/env python3
"""Tests of the base-run check of scripts/scene_image_mutants.py: the number of tests the base
must run comes from the test files, so a test added to a file and not run is caught."""

import importlib.util
import sys
from pathlib import Path

spec = importlib.util.spec_from_file_location(
    "scene_image_mutants", Path(__file__).with_name("scene_image_mutants.py")
)
m = importlib.util.module_from_spec(spec)
spec.loader.exec_module(m)

ROOT = Path(__file__).resolve().parent.parent
texts = [(ROOT / f).read_text(encoding="utf-8") for f in m.TEST_FILES]
counted = m.expected_tests(texts)
fails = []

# each file is counted, and both hold tests
per_file = [m.expected_tests([t]) for t in texts]
if counted <= 0 or 0 in per_file or counted != sum(per_file):
    fails.append(f"counted {counted} from files {per_file}")
# a run of every counted test passes
if not m.base_ok(0, counted, counted):
    fails.append("a full run was refused")
# a test added to a file but not run: the run is one short of the new count
added = [texts[0] + "\n    #[test]\n    fn one_more() {}\n", *texts[1:]]
if m.expected_tests(added) != counted + 1:
    fails.append("an added test was not counted")
if m.base_ok(0, counted, m.expected_tests(added)):
    fails.append("a run that misses an added test was taken")
# a run that fails, or counts nothing
if m.base_ok(1, counted, counted):
    fails.append("a failed run was taken")
if m.base_ok(0, 0, 0):
    fails.append("a run of 0 counted tests was taken")
# a commented-out attribute is not a test
if m.expected_tests(["// #[test]\nfn x() {}\n"]) != 0:
    fails.append("a comment was counted")

print(f"test_scene_image_mutants: {counted} tests counted in {len(texts)} files, 6 cases")
for f in fails:
    print("FAIL", f)
sys.exit(1 if fails else 0)
