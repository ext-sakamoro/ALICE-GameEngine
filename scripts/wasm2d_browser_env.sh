#!/usr/bin/env bash
# Linux only. Prints NAME=value lines for running tests/wasm2d.rs with `cargo test` in headless Chrome:
# the wasm-bindgen test runner of the version this crate resolves to, and a fixed Chrome with its
# chromedriver and options. They are fetched into the cache the first time.
# Progress goes to stderr, so stdout can go to $GITHUB_ENV or `export`.
set -euo pipefail
cd "$(dirname "$0")/.."

cache_root="${XDG_CACHE_HOME:-$HOME/.cache}"

bindgen="$(cargo metadata --format-version 1 --features wasm --filter-platform wasm32-unknown-unknown |
  python3 -c "import json, sys; print(*sorted({p['version'] for p in json.load(sys.stdin)['packages'] if p['name'] == 'wasm-bindgen'}))")"
if [[ -z "$bindgen" || "$bindgen" == *" "* ]]; then
  echo "wasm2d: expected one wasm-bindgen version, got '$bindgen'" >&2
  exit 1
fi
tools="$cache_root/wasm-bindgen/$bindgen"
if [[ ! -x "$tools/bin/wasm-bindgen-test-runner" ]]; then
  cargo install wasm-bindgen-cli --version "$bindgen" --locked --root "$tools" >&2
fi

if [[ "$(uname -s)" != Linux ]]; then
  echo "wasm2d: the browser test runs on Linux only, not on $(uname -s)" >&2
  exit 1
fi
binary=""
if [[ "$(uname -m)" == x86_64 ]]; then
  # Chrome and its chromedriver at one fixed version, from Chrome for Testing: the runner images carry
  # different Chromes while an image is rolled out, and the drawing depends on which one a run gets
  version=159.0.8154.107
  build="$cache_root/chrome-for-testing/$version"
  binary="$build/chrome-linux64/chrome"
  driver="$build/chromedriver-linux64/chromedriver"
  for name in chrome chromedriver; do
    if [[ ! -x "$build/$name-linux64/$name" ]]; then
      mkdir -p "$build"
      curl -sSfL -o "$build/$name.zip" \
        "https://storage.googleapis.com/chrome-for-testing-public/$version/linux64/$name-linux64.zip"
      unzip -qo "$build/$name.zip" -d "$build"
    fi
  done
  got="$("$binary" --version) / $("$driver" --version)"
  if [[ "$(grep -oF "$version" <<<"$got" | wc -l)" -ne 2 ]]; then
    echo "wasm2d: expected Chrome and chromedriver $version, got '$got'" >&2
    exit 1
  fi
  echo "wasm2d: $got" >&2
else
  # Chrome for Testing has no build for this architecture: the distribution's chromedriver, which matches its Chromium
  driver="$(command -v chromedriver)" || {
    echo "wasm2d: no chromedriver on PATH for $(uname -m)" >&2
    exit 1
  }
fi

# WebGL2 without a GPU: Chrome 159 makes no context there unless software rendering is asked for
options="$cache_root/wasm2d-webdriver.json"
python3 - "$binary" >"$options" <<'PY'
import json, sys
chrome = {"args": ["use-gl=angle", "use-angle=swiftshader-webgl", "enable-unsafe-swiftshader"]}
if sys.argv[1]:
    chrome["binary"] = sys.argv[1]
print(json.dumps({"goog:chromeOptions": chrome}))
PY

echo "CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=$tools/bin/wasm-bindgen-test-runner"
echo "CHROMEDRIVER=$driver"
echo "WASM_BINDGEN_TEST_WEBDRIVER_JSON=$options"
