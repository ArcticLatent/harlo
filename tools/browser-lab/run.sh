#!/usr/bin/env bash
# Build only the standalone probe. Keep CEF out of the desktop build.
set -euo pipefail
cd "$(dirname "$0")"
if [[ $# -gt 1 || ( $# -eq 1 && $1 != --shell-only ) ]]; then
    echo "usage: $0 [--shell-only]" >&2
    exit 2
fi
: "${WAYLAND_DISPLAY:?The lab requires a native Wayland session}"
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-"$PWD/../../target/browser-lab"}
export CEF_PATH=${CEF_PATH:-"$CARGO_TARGET_DIR/cef"}
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-4}
systemd-run --user --scope -q -p MemoryMax=12G cargo build --locked
# The pinned cef-rs build stages the runtime, ICU data and locales together.
lib=$CEF_PATH/156.0.31/cef_linux_x86_64
bin=$lib/harlo-browser-lab
install -m 755 "$CARGO_TARGET_DIR/debug/harlo-browser-lab" "$bin.$$"
mv -f "$bin.$$" "$bin"
unset DISPLAY
export LD_LIBRARY_PATH="$lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
exec "$bin" --ozone-platform=wayland --disable-background-networking --no-first-run --mute-audio "$@"
