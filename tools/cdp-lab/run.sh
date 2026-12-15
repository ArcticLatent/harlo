#!/usr/bin/env bash
# Linux launcher for the independent CDP workspace.
set -euo pipefail
cd "$(dirname "$0")"
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-"$PWD/../../target/cdp-lab"}
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-4}
systemd-run --user --scope -q -p MemoryMax=12G cargo build --locked
if [[ -z ${HARLO_LAB_CHROME:-} && -x /usr/lib64/chromium-browser/chromium-browser ]]; then
    export HARLO_LAB_CHROME=/usr/lib64/chromium-browser/chromium-browser
fi
if [[ -n ${WAYLAND_DISPLAY:-} ]]; then
    unset DISPLAY
fi
echo "Lab PID: $$"
exec "$CARGO_TARGET_DIR/debug/harlo-cdp-lab" "$@"
