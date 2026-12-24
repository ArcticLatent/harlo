#!/usr/bin/env bash
# Harlo's release bundle for Linux:
#
#   packaging/linux/bundle.sh
#
# makes dist/AppDir (harlo, harlo-server and the browser's program, the menu
# entry, the icons and the licences), dist/harlo-<version>-x86_64.AppImage, and dist/opt/harlo,
# the tree the .deb, .rpm and Arch packages install
# (packaging/linux/nfpm.yaml). Nothing else is bundled: the window takes
# only libraries every desktop has, and Harlo downloads Chromium when the
# browser panel is turned on.
#
# Needs: cargo, cmake, ninja, clang, readelf, rsvg-convert, curl, and FUSE or
# APPIMAGE_EXTRACT_AND_RUN=1 for appimagetool. Chromium's library, which the browser's
# program is linked with, is downloaded once into CEF_PATH.
set -euo pipefail
cd "$(dirname "$0")/../.."
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
OUT=dist
TOOLS=$OUT/tools
TARGET=${CARGO_TARGET_DIR:-target}
mkdir -p "$TOOLS"

# whisper.cpp (dictation) for any x86-64 CPU with AVX2 (2013 on), not just
# the build machine's.
export GGML_NATIVE=OFF GGML_AVX=ON GGML_AVX2=ON GGML_FMA=ON GGML_F16C=ON
cargo build --release --locked -p harlo -p harlo-server

# The browser's program, a workspace of its own (browser-helper/README.md).
mkdir -p "$TARGET/browser"
BROWSER=$(realpath "$TARGET/browser")
export CEF_PATH=${CEF_PATH:-$BROWSER/cef}
CARGO_TARGET_DIR=$BROWSER cargo build --release --locked --manifest-path browser-helper/Cargo.toml
# What Chromium needs of the system is what the packages depend on
# (nfpm.yaml) and what check-start.sh looks for.
LIBCEF=$(find "$CEF_PATH" -name libcef.so -print -quit)
readelf -d "$LIBCEF" | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p' \
    | grep -vE '^(libc|libdl|libm|libpthread|libgcc_s|ld-linux-x86-64)\.so' | LC_ALL=C sort \
    | diff packaging/linux/browser-libraries - || {
    echo "Chromium needs other libraries now: change packaging/linux/browser-libraries and the packages' dependencies" >&2
    exit 1
}

# fetch <name> <address> <SHA-256>: downloads a tool once. What a release is
# packed with is the file named here, or nothing.
fetch() {
    if ! echo "$3  $TOOLS/$1" | sha256sum --check --status 2>/dev/null; then
        curl -fsSL -o "$TOOLS/$1" "$2"
        echo "$3  $TOOLS/$1" | sha256sum --check
    fi
    chmod +x "$TOOLS/$1"
}
fetch appimagetool https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage \
    ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
# The start of every AppImage, which mounts the rest: appimagetool would
# download the newest one there is.
fetch runtime https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64 \
    2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d

APPDIR=$OUT/AppDir
rm -rf "$APPDIR"
# harlo starts the harlo-server and the browser's program beside it.
install -Dm755 "$TARGET/release/harlo" "$APPDIR/usr/bin/harlo"
install -Dm755 "$TARGET/release/harlo-server" "$APPDIR/usr/bin/harlo-server"
install -Dm755 "$BROWSER/release/harlo-browser-helper" "$APPDIR/usr/bin/harlo-browser-helper"
install -Dm644 packaging/harlo.desktop "$APPDIR/usr/share/applications/harlo.desktop"
install -Dm644 packaging/harlo.svg "$APPDIR/usr/share/icons/hicolor/scalable/apps/harlo.svg"
for size in 64 128 256 512; do
    mkdir -p "$APPDIR/usr/share/icons/hicolor/${size}x${size}/apps"
    rsvg-convert -w $size -h $size packaging/harlo.svg -o "$APPDIR/usr/share/icons/hicolor/${size}x${size}/apps/harlo.png"
done
LIC=$APPDIR/usr/share/licenses/harlo
install -Dm644 LICENSE "$LIC/LICENSE"
install -Dm644 THIRD-PARTY-NOTICES.md "$LIC/THIRD-PARTY-NOTICES.md"
install -Dm644 crates/harlo/ui/fonts/Fredoka-OFL.txt "$LIC/fredoka-OFL.txt"
install -Dm644 crates/harlo/ui/fonts/Inter-OFL.txt "$LIC/inter-OFL.txt"
install -Dm644 crates/harlo/ui/fonts/JetBrainsMono-OFL.txt "$LIC/jetbrains-mono-OFL.txt"
install -Dm644 crates/harlo/ui/file-icons/LICENSE "$LIC/file-icons-LICENSE"
install -Dm644 crates/harlo/sounds/LICENSE.txt "$LIC/sounds-LICENSE.txt"
install -Dm644 crates/harlo-core/themes/native/CREDITS "$LIC/themes-LICENSE"
for f in crates/harlo/ui/images/providers/*-LICENSE; do
    name=$(basename "$f" -LICENSE | tr '[:upper:]' '[:lower:]')
    install -Dm644 "$f" "$LIC/provider-logos-$name-LICENSE"
done

# The AppImage: started through AppRun, with its own icon at the root.
cat > "$APPDIR/AppRun" <<'RUN'
#!/bin/sh
HERE=$(dirname "$(readlink -f "$0")")
exec "$HERE/usr/bin/harlo" "$@"
RUN
chmod 755 "$APPDIR/AppRun"
ln -sf usr/share/applications/harlo.desktop "$APPDIR/harlo.desktop"
cp "$APPDIR/usr/share/icons/hicolor/256x256/apps/harlo.png" "$APPDIR/harlo.png"
ln -sf harlo.png "$APPDIR/.DirIcon"
# (How an AppImage is installed is read from $APPIMAGE, not a marker.)
ARCH=x86_64 "$TOOLS/appimagetool" --no-appstream --runtime-file "$TOOLS/runtime" "$APPDIR" "$OUT/harlo-$VERSION-x86_64.AppImage"

# The packages' tree: /opt/harlo (bin, share); nfpm adds /usr/bin/harlo,
# the menu entry, the icons and how it was installed.
rm -rf "$OUT/opt"
mkdir -p "$OUT/opt"
cp -a "$APPDIR/usr" "$OUT/opt/harlo"
echo "$VERSION" > "$OUT/version"
echo "Bundle for harlo $VERSION in $OUT"
