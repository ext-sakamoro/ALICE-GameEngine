#!/usr/bin/env bash
# scripts/det_math_pins.sh — the alice-det-math functions src/ calls are exactly the ones src/det_math_pins.rs lists.
#
# The checker is ALICE-Law's scripts/fold_set_check.py, fetched at the revision .github/fold-set-pin names and
# refused unless its SHA-256 is the one written there. It reads the calls from the source, the names from the
# alice-det-math that Cargo.lock resolves, and fails on a call without a pin, a pin without a call, a use it cannot
# read, a missing compile-time guard, or when no called function was read (the guard's own use does not count).
set -euo pipefail
cd "$(dirname "$0")/.."

pin=.github/fold-set-pin
rev=$(awk '$1 == "rev" { print $2 }' "$pin")
sum=$(awk '$1 == "sha256" { print $2 }' "$pin")
if [[ ! "$rev" =~ ^[0-9a-f]{40}$ || ! "$sum" =~ ^[0-9a-f]{64}$ ]]; then
  echo "$pin: needs 'rev <40 hex>' and 'sha256 <64 hex>'" >&2
  exit 2
fi
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
git init -q "$tmp/law"
git -C "$tmp/law" fetch -q --depth 1 https://github.com/ext-sakamoro/ALICE-Law "$rev"
git -C "$tmp/law" show FETCH_HEAD:scripts/fold_set_check.py > "$tmp/fold_set_check.py"
got=$(python3 -c 'import hashlib, sys; print(hashlib.sha256(open(sys.argv[1], "rb").read()).hexdigest())' \
  "$tmp/fold_set_check.py")
if [[ "$got" != "$sum" ]]; then
  echo "fold_set_check.py at $rev has sha256 $got, $pin says $sum" >&2
  exit 2
fi
rc=0
out=$(python3 "$tmp/fold_set_check.py" check .) || rc=$?
printf '%s\n' "$out"
if [[ "$rc" == 0 && ! "$out" =~ uses:\ [1-9][0-9]*\ functions ]]; then
  echo "no called alice-det-math function was read: nothing was compared" >&2
  exit 2
fi
exit "$rc"
