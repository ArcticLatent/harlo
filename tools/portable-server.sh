#!/usr/bin/env bash
# Builds harlo-server for older systems than this one, in the release
# workflow's Ubuntu 22.04 environment (glibc 2.35; rootless Podman, the image
# of packaging/linux/build-in-container.sh), and puts it beside the server
# built from source as `harlo-server-portable`:
#
#   tools/portable-server.sh
#
# Settings → Server's "Install Harlo's server there" copies that one to
# another computer when it is there. A released Harlo needs none: its own
# server is built this way already. A server built on this computer runs
# only where the C library is at least as new as this computer's.
set -euo pipefail
cd "$(dirname "$0")/.."
IMAGE=harlo-build:22.04
if [ -n "${REBUILD:-}" ] || ! podman image exists "$IMAGE"; then
    podman build -t "$IMAGE" -f packaging/linux/Containerfile packaging/linux
fi
mkdir -p target/portable
podman run --rm --memory "${MEMORY:-12g}" -v "$PWD:/src:Z" -w /src \
    -v harlo-cargo-registry:/opt/cargo/registry -v harlo-target:/src/target-container \
    -e CARGO_TARGET_DIR=/src/target-container -e CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-6}" "$IMAGE" bash -c '
        set -euo pipefail
        git config --global --add safe.directory /src
        cargo build --release --locked -p harlo-server
        install -m 755 target-container/release/harlo-server target/portable/harlo-server'
# What it needs of the C library, to say; then beside each server built here.
needs=$(objdump -T target/portable/harlo-server | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1)
for profile in debug release; do
    if [ -x "target/$profile/harlo-server" ]; then
        install -m 755 target/portable/harlo-server "target/$profile/harlo-server-portable"
        echo "target/$profile/harlo-server-portable"
    fi
done
echo "harlo-server $(target/portable/harlo-server --version 2>/dev/null | awk '{print $2}') for systems from $needs on"
