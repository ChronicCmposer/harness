#!/usr/bin/env bash
# Image-level smoke test for //core:opencode_image.
#
# Composes the exact tar layers that make up the image into a scratch rootfs,
# then runs two checks under bubblewrap (the same mechanism used to verify the
# image by hand):
#   1. /bin/opencode --version prints the pinned OpenCode version.
#   2. onnxruntime-node loads and creates a session from the bundled q8 MiniLM
#      model, proving the glibc userland + native addon still resolve.
#
# bwrap needs user namespaces and mount privileges, which the Bazel sandbox can
# deny, so this target is tagged no-sandbox/local and gated to linux/aarch64.
set -euo pipefail

rootfs="$(mktemp -d)"
fakecg="$(mktemp -d)"
trap 'rm -rf "$rootfs" "$fakecg"' EXIT

# $1.. are the tar paths in image layer order. Rootfs first, then the four
# magic-context layers (plugin, onnxruntime, model, config).
for tar_file in "$@"; do
    tar xf "$tar_file" -C "$rootfs"
done

if ! command -v bwrap >/dev/null 2>&1; then
    cat >&2 <<'MSG'
opencode_image_test: required tool `bwrap` (bubblewrap) is not installed.
This test composes the real image layers and runs /bin/opencode and
onnxruntime-node inside bubblewrap. Install bubblewrap (Debian/Ubuntu:
`apt-get install bubblewrap`; Fedora: `dnf install bubblewrap`) to run it.
The target is gated to linux/aarch64.
MSG
    exit 1
fi

# bwrap can be installed but still unable to create the user/mount namespaces
# this test needs (unprivileged userns disabled, or no CAP_SYS_ADMIN). Probe it
# up front so the failure names the real cause instead of a confusing mount error.
if ! bwrap --dev-bind / / true >/dev/null 2>&1; then
    cat >&2 <<'MSG'
opencode_image_test: bubblewrap cannot create a sandbox on this host.
Enable unprivileged user namespaces (sysctl kernel.unprivileged_userns_clone=1
and user.max_user_namespaces > 0) or run with CAP_SYS_ADMIN. Without this the
image smoke test cannot execute; it is not silently skipped so a broken CI
environment is visible.
MSG
    exit 1
fi

# Run the embedded Bun directly (BUN_BE_BUN) for the ORT probe. The probe lives
# inside the composed rootfs so it is present at the same path under bwrap.
cat >"$rootfs/ort_probe.cjs" <<'EOF'
const path = "/root/.config/opencode/plugins/opencode-magic-context";
const ort = require(path + "/node_modules/onnxruntime-node");
const model = path + "/models/Xenova/all-MiniLM-L6-v2/onnx/model_quantized.onnx";
(async () => {
  const session = await ort.InferenceSession.create(model, { intraOpNumThreads: 1 });
  console.log("ORT_OK inputs=" + session.inputNames.join(","));
})().catch((error) => {
  console.error("ORT_FAIL", error && error.message);
  process.exit(1);
});
EOF

bwrap_args=(
    --bind "$rootfs" /
    --dev /dev
    --proc /proc
    --tmpfs /tmp
    --setenv HOME /root
    --setenv ORT_DISABLE_TELEMETRY 1
    --chdir /
)

# P3 patch must be present so ORT honors the cgroup-derived thread cap.
transformers="$(find "$rootfs/root/.config/opencode/plugins/opencode-magic-context/dist" \
    -name 'transformers.node-*.js' -print -quit)"
if ! grep -q "MAGIC_CONTEXT_INTRA_OP_THREADS" "$transformers"; then
    echo "plugin's transformers bundle is missing the intra-op thread cap patch (P3)" >&2
    exit 1
fi

# Feed the entrypoint a deterministic cgroup v2 quota (2 CPUs) and confirm it
# exports the cap for the P3 patch. A fake cgroup tree keeps this independent
# of the host's own limits.
printf '200000 100000\n' >"$fakecg/cpu.max"
threads="$(bwrap "${bwrap_args[@]}" \
    --tmpfs /sys --dir /sys/fs --ro-bind "$fakecg" /sys/fs/cgroup \
    --setenv BUN_BE_BUN 1 \
    /bin/entrypoint -e 'console.log("THREADS=" + (process.env.MAGIC_CONTEXT_INTRA_OP_THREADS ?? "unset"))' 2>&1)"
if ! grep -q 'THREADS=2$' <<<"$threads"; then
    echo "entrypoint did not export the cgroup-derived thread cap: $threads" >&2
    exit 1
fi

# The entrypoint seeds the /data model cache: a read-only symlink to the
# bundled weights plus a ready pooling resolution record (no HF preflight).
bundled_model="/root/.config/opencode/plugins/opencode-magic-context/models/Xenova/all-MiniLM-L6-v2"
model_link="$rootfs/data/models/Xenova/all-MiniLM-L6-v2"
if [ ! -L "$model_link" ]; then
    echo "entrypoint did not seed the /data model symlink at $model_link" >&2
    exit 1
fi
if [ "$(readlink "$model_link")" != "$bundled_model" ] || [ ! -d "$rootfs$bundled_model" ]; then
    echo "seeded /data model symlink does not resolve to bundled weights: $(readlink "$model_link")" >&2
    exit 1
fi
resolution="$rootfs/data/models/.pooling-metadata/6f1b7d474d1fe77ecfbaccaf01cd42866377ac26806b644145f80275276e1bdb/resolution.json"
if ! grep -q '"status":"ready"' "$resolution" || ! grep -q '"pooling":"mean"' "$resolution"; then
    echo "entrypoint did not seed a ready pooling resolution at $resolution" >&2
    exit 1
fi

# N1: a *dangling* symlink left by an earlier/partial run must be repaired.
# access() follows the link and reports ENOENT, so the old code called
# symlink() and got EEXIST, leaving it dangling forever. Running the entrypoint
# again also proves repair works when the resolution record already exists.
rm -f "$model_link"
ln -s /nonexistent/dangling-target "$model_link"
if [ -e "$model_link" ]; then
    echo "test setup: expected the pre-created model symlink to be dangling" >&2
    exit 1
fi
if ! repair="$(bwrap "${bwrap_args[@]}" --setenv BUN_BE_BUN 1 \
    /bin/entrypoint -e 'console.log("REPAIR_OK")' 2>&1)"; then
    echo "entrypoint failed while repairing the dangling symlink: $repair" >&2
    exit 1
fi
if [ ! -L "$model_link" ] || [ "$(readlink "$model_link")" != "$bundled_model" ] || [ ! -d "$rootfs$bundled_model" ]; then
    echo "entrypoint did not repair the pre-existing dangling model symlink: $(readlink "$model_link" 2>/dev/null || echo '<missing>')" >&2
    exit 1
fi

version="$(bwrap "${bwrap_args[@]}" /bin/opencode --version 2>&1)"
if ! grep -Eq 'opencode v2[.]4[.]5' <<<"$version"; then
    echo "/bin/opencode --version did not report v2.4.5: $version" >&2
    exit 1
fi

ort="$(bwrap "${bwrap_args[@]}" \
    --setenv BUN_BE_BUN 1 \
    /bin/opencode /ort_probe.cjs 2>&1)"
if ! grep -Eq 'ORT_OK inputs=input_ids' <<<"$ort"; then
    echo "onnxruntime-node session did not load: $ort" >&2
    exit 1
fi

echo "image smoke test passed: $(grep -o 'opencode v2.4.5' <<<"$version")"
