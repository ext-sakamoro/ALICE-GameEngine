#!/bin/bash
# scripts/host_read_dump_run.sh: records the Vulkan calls of the scene_image readbacks with
# the VK_LAYER_LUNARG_api_dump layer and checks them with scripts/host_read_dump_check.py.
#
# Three variants of one commit: A (as committed), M0 (gpu_wait::before_host_read emptied),
# M1 (before_host_read moves the buffer to COPY_SRC instead of MAP_READ). A must PASS; M0
# and M1 must FAIL with readbacks > 0. NOTRUN (no readback compared) is never a killed mutant.
#
#   pack <rev> <outdir>   (on a checkout) writes src-A.tgz, src-M0.tgz, src-M1.tgz
#   run <dir>             (on a Linux machine with Vulkan ICDs) runs every variant on lavapipe
#                         and on the NVIDIA ICD; <dir> holds the three tarballs and the checker
#
# The LunarG SDK (pinned below, sha256 checked; the LAYER line records the layer's own version)
# is downloaded into a temporary directory that is removed on exit, with the build trees.
# cargo must already be on PATH; the script does not install a toolchain.
# The dumps (gzip) and test logs are kept in <dir>.
set -u
# the SDK this check was written against, and its sha256 as LunarG publishes it
# (https://sdk.lunarg.com/sdk/sha/<version>/linux/vulkansdk-linux-x86_64-<version>.tar.xz.txt)
SDK_VERSION=1.4.370.0
SDK_SHA256=bb620dd5874ca198e07aebaff9a5824af6dc15074927dc93c43dc525bf42fdc4
mode=${1:-}
case "$mode" in
pack)
  rev=$2; out=$3; mkdir -p "$out"; tmp=$(mktemp -d)
  for v in A M0 M1; do
    mkdir -p "$tmp/$v"; git archive "$rev" | tar -x -C "$tmp/$v"
  done
  python3 - "$tmp" <<'EOF'
import pathlib, sys
root = pathlib.Path(sys.argv[1])
old = """    encoder.transition_resources(
        std::iter::once(wgpu::BufferTransition {
            buffer,
            state: wgpu::BufferUses::MAP_READ,
        }),
        std::iter::empty(),
    );
}"""
for v, new in [("M0", "    let _ = (encoder, buffer);\n}"), ("M1", old.replace("MAP_READ", "COPY_SRC"))]:
    p = root / v / "src/gpu_wait.rs"
    s = p.read_text()
    assert s.count(old) == 1, f"{v}: the helper body is not found exactly once"
    p.write_text(s.replace(old, new))
EOF
  [ $? -eq 0 ] || exit 1
  for v in A M0 M1; do tar -czf "$out/src-$v.tgz" -C "$tmp/$v" .; done
  rm -rf "$tmp"; ls -l "$out"
  ;;
run)
  B=$(cd "$2" && pwd) || exit 1; T=$(mktemp -d) || exit 1; S=$T/sdk; W=$T/work
  trap 'rm -rf "$T"' EXIT
  export CARGO_TERM_COLOR=never
  command -v cargo >/dev/null || { echo "NOCARGO|cargo is not on PATH|" >&2; exit 1; }
  printf 'START|%s|%s|%s|\n' "$(date +%H:%M)" "$(cargo --version 2>&1)" \
    "$(nvidia-smi --query-gpu=name --format=csv,noheader 2>&1 | head -1)"
  mkdir -p "$S" || exit 1
  curl -sSfL -o "$S/sdk.tar.xz" "https://sdk.lunarg.com/sdk/download/$SDK_VERSION/linux/vulkansdk-linux-x86_64-$SDK_VERSION.tar.xz"
  printf 'SDK|%s|rc=%s|size=%s|\n' "$SDK_VERSION" $? "$(stat -c%s "$S/sdk.tar.xz" 2>/dev/null)"
  echo "$SDK_SHA256  $S/sdk.tar.xz" | sha256sum -c --status || { echo "SDK|sha256 mismatch|" >&2; exit 1; }
  printf 'SDK|sha256 ok|%s|\n' "$SDK_SHA256"
  tar -xJf "$S/sdk.tar.xz" -C "$S" && rm -f "$S/sdk.tar.xz" || exit 1
  LAYJ=$(find "$S" -name VkLayer_api_dump.json | grep x86_64 | head -1); LAYDIR=$(dirname "$LAYJ")
  LIBDIR=$(dirname "$(find "$S" -name libVkLayer_api_dump.so | head -1)")
  [ -n "$LAYJ" ] || { echo "LAYER|api_dump layer not found in the SDK|" >&2; exit 1; }
  printf 'LAYER|%s|%s|\n' "${LAYJ#$S/}" \
    "$(grep -oE '"(api_version|implementation_version)": *"[^"]*"' "$LAYJ" | tr '\n' ' ')"
  LVP=$(ls /usr/share/vulkan/icd.d/lvp_icd*.json 2>/dev/null | head -1)
  NV=$(ls /usr/share/vulkan/icd.d/nvidia_icd.json /etc/vulkan/icd.d/nvidia_icd.json 2>/dev/null | head -1)
  printf 'ICD|lvp=%s|nv=%s|\n' "${LVP:-missing}" "${NV:-missing}"
  for v in A M0 M1; do mkdir -p "$W/$v"; tar -xzf "$B/src-$v.tgz" -C "$W/$v"; done
  for v in A M0 M1; do for a in lvp nv; do
    icd=$NV; [ $a = lvp ] && icd=$LVP
    if [ -z "$icd" ]; then printf 'DUMP|%s|%s|icd missing|\n' $v $a; continue; fi
    cd "$W/$v" || exit 1; D=$W/dump-$v-$a; mkdir -p "$D"
    export CARGO_TARGET_DIR=$W/target-$v VK_ICD_FILENAMES=$icd
    cargo test --locked --features gpu --test scene_image --no-run > "$D/build.log" 2>&1; rb=$?
    VK_LAYER_PATH=$LAYDIR LD_LIBRARY_PATH=$LIBDIR VK_INSTANCE_LAYERS=VK_LAYER_LUNARG_api_dump \
    VK_LOADER_DEBUG=layer VK_APIDUMP_LOG_FILENAME=$D/dump.txt VK_APIDUMP_DETAILED=true \
    VK_APIDUMP_OUTPUT_FORMAT=text \
      cargo test --locked --features gpu --test scene_image -- --include-ignored --test-threads=1 \
      > "$D/test.log" 2>&1; rt=$?
    printf 'DUMP|%s|%s|build=%s|rc=%s|bytes=%s|layer_inserted=%s|%s|\n' $v $a $rb $rt \
      "$(stat -c%s "$D/dump.txt" 2>/dev/null)" \
      "$(grep -c 'Insert instance layer "VK_LAYER_LUNARG_api_dump"' "$D/test.log")" \
      "$(grep -E '^test result' "$D/test.log" | tail -1)"
    python3 "$B/host_read_dump_check.py" "$D/dump.txt" "$v-$a"
    grep -m1 -A22 '^vkCmdPipelineBarrier' "$D/dump.txt" > "$B/barrier-sample-$v-$a.txt"
    gzip -c "$D/dump.txt" > "$B/dump-$v-$a.txt.gz"; cp "$D/test.log" "$B/test-$v-$a.log"
  done; done
  rm -rf "$T"; printf 'CLEAN|%s|\n' "$([ -d "$T" ] && echo left || echo removed)"
  printf 'JOB|done|%s|\n' "$(date +%H:%M)"
  ;;
*) echo "usage: $0 pack <rev> <outdir> | run <dir>" >&2; exit 2 ;;
esac
