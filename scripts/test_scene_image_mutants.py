#!/usr/bin/env python3
"""Tests of the base-run check of scripts/scene_image_mutants.py: the number of tests the base
must run comes from the test files, so a test added to a file and not run is caught; and of the
shards and their count: every mutant in one shard, and a missing, cut-off or doubled shard refused."""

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

# the shards: every mutant in exactly one shard of each N, and 4 shards of 4
names = [name for name, _, _ in m.MUTANTS]
for n in range(1, 6):
    got = [x for i in range(n) for x in m.shard(names, i, n)]
    if sorted(got) != sorted(names) or len(got) != len(set(got)):
        fails.append(f"{n} shards do not split the list once each")
if len(names) != 16 or [len(m.shard(names, i, 4)) for i in range(4)] != [4, 4, 4, 4]:
    fails.append(f"4 shards of {len(names)} mutants are not 4 each")
for i, n in ((4, 4), (-1, 4)):
    try:
        m.shard(names, i, n)
        fails.append(f"shard {i} of {n} was taken")
    except ValueError:
        pass


def files_of(parts, verdict=lambda name: "RED", end=True):
    """shard files for `parts` (a list per shard of the names it ran)"""
    return [(f"mutants-shard-{i}.txt", "\n".join([f"SHARD {i}/{len(parts)}"]
                                                 + [f"MUTANT {verdict(x)} {x}" for x in part]
                                                 + (["END"] if end else [])) + "\n")
            for i, part in enumerate(parts)]


whole = [m.shard(names, i, 4) for i in range(4)]
if m.count(names, files_of(whole), 4):
    fails.append(f"a whole red run was refused: {m.count(names, files_of(whole), 4)}")
# the mutant of the list: a shard function that drops the last mutant; the count must go red
dropped = [part[:-1] if i == 3 else part for i, part in enumerate(whole)]
if not any(names[-1] in b for b in m.count(names, files_of(dropped), 4)):
    fails.append("a mutant dropped from the shards was not caught")
cases = {
    "a missing shard file": ([f for k, f in enumerate(files_of(whole)) if k != 2], "no file"),
    "a shard cut off before END": ([f if k != 1 else files_of(whole, end=False)[1]
                                    for k, f in enumerate(files_of(whole))], "no END"),
    # a second file for one index, either order: the other file's verdict must not replace or hide it
    "a second file for a shard, read last": (
        files_of(whole) + [("copy.txt", files_of(whole, verdict=lambda x: "SURVIVED")[1][1])], "2 files"),
    "a second file for a shard, read first": (
        [("copy.txt", files_of(whole, verdict=lambda x: "SURVIVED")[1][1])] + files_of(whole), "2 files"),
    "a file whose first line is not SHARD": (files_of(whole) + [("odd.txt", "MUTANT RED x\nEND\n")], "is not SHARD"),
    "a file of another N": (files_of(whole) + [("n5.txt", "SHARD 0/5\nEND\n")], "is not SHARD"),
    "a shard index past N": (files_of(whole) + [("i4.txt", "SHARD 4/4\nEND\n")], "is not SHARD"),
    "a mutant in two shards": (files_of([whole[0] + whole[1][:1]] + whole[1:]), "in 2 shards"),
    "a survived mutant": (files_of(whole, verdict=lambda x: "SURVIVED" if x == names[5] else "RED"), "SURVIVED"),
    "an error verdict": (files_of(whole, verdict=lambda x: "ERROR" if x == names[0] else "RED"), "ERROR"),
    "a name not in the list": (files_of(whole[:3] + [whole[3] + ["made up"]]), "not a mutant"),
    "0 compared": ([(f"s{i}", f"SHARD {i}/4\nEND\n") for i in range(4)], "0 mutants compared"),
}
for what, (files, word) in cases.items():
    if not any(word in b for b in m.count(names, files, 4)):
        fails.append(f"{what} was not refused")

print(f"test_scene_image_mutants: {counted} tests counted in {len(texts)} files, {len(names)} mutants, "
      f"{6 + 5 + 3 + len(cases)} cases")
for f in fails:
    print("FAIL", f)
sys.exit(1 if fails else 0)
