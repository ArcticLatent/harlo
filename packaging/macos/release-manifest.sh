#!/usr/bin/env bash
# Writes and signs a release's update manifest for macOS, next to its disk
# image in a folder:
#
#   packaging/macos/release-manifest.sh <dir> <version> <owner/repo>
#
#   macos-release.json   the disk image with its SHA-256 sum and address:
#                        what Harlo on a Mac reads to update itself
#   SHA256SUMS           gains both files' checksums (after
#                        packaging/release-manifests.sh wrote the others')
#
# The manifest is signed with HARLO_UPDATE_SIGNING_KEY (crates/harlo-
# manifest-signer) and then checked against the public key built into
# Harlo, as packaging/release-manifests.sh does for Linux.
set -euo pipefail

DIR="${1:?usage: $0 <dir> <version> <owner/repo>}"
VERSION="${2:?version missing}"
REPOSITORY="${3:?repository missing}"
TAG="v$VERSION"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BASE_URL="https://github.com/$REPOSITORY/releases/download/$TAG"
NAME="Harlo-$VERSION-arm64.dmg"

[[ -n "${HARLO_UPDATE_SIGNING_KEY:-}" ]] || {
  echo "HARLO_UPDATE_SIGNING_KEY is not set" >&2
  exit 1
}
[[ -f "$DIR/$NAME" ]] || {
  echo "no $NAME in $DIR" >&2
  exit 1
}

signer() { cargo run --quiet --release --locked --manifest-path "$ROOT/Cargo.toml" -p harlo-manifest-signer -- "$@"; }

# (Run on the Mac that built it, or beside the Linux manifest's step.)
sha() { if command -v sha256sum >/dev/null; then sha256sum "$@"; else shasum -a 256 "$@"; fi; }
SUM=$(sha "$DIR/$NAME" | awk '{print $1}')
jq -n --arg name "$NAME" --arg sha "$SUM" --arg url "$BASE_URL/$NAME" \
  --arg version "$VERSION" --arg tag "$TAG" --arg repo "$REPOSITORY" \
  '{version: $version, tag: $tag, repository: $repo,
    assets: [{name: $name, sha256: $sha, download_url: $url}]}' >"$DIR/macos-release.json"

signer sign "$DIR/macos-release.json"
signer verify "$DIR/macos-release.json"

# With the other files' checksums, for people.
(cd "$DIR" && sha "$NAME" macos-release.json >>SHA256SUMS)
echo "Manifest for $TAG: $SUM  $NAME"
