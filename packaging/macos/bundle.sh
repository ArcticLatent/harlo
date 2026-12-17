#!/usr/bin/env bash
# Harlo's app bundle for macOS:
#
#   packaging/macos/bundle.sh                    a release: the app and its
#                                                disk image
#   packaging/macos/bundle.sh --from target/debug
#                                                the binaries already built
#                                                there, for a quick look
#   packaging/macos/bundle.sh --from <dir> --release
#                                                those, as a release
#
# makes dist/Harlo.app (harlo, harlo-server and the browser's program, the
# icon, the licences),
# signed for this Mac only ("ad hoc": no certificate, no Apple account).
# A release is also marked as one, which is what has Harlo look for
# updates, and packed in dist/Harlo-<version>-arm64.dmg: the file people
# download and the one Harlo updates itself from.
# A bundle is what lets macOS show Harlo's notifications, name it Harlo in
# the menu bar and the Dock, and ask for the microphone in its name.
#
# The video player's libraries (GStreamer) go inside too, taken from
# Homebrew's (packaging/macos/gstreamer.py), so the bundle runs on a Mac
# without them.
#
# Chromium isn't in the bundle: Harlo downloads it when the browser panel is
# turned on. The program that runs it is linked with a part of it that the
# build downloads once, into CEF_PATH (target/browser/cef if not set). With
# --from it's taken from that folder when it's there.
#
# HARLO_BUNDLE_ID   the bundle's identifier, if not the usual one
# HARLO_SIGN_AS     a signing identity from the keychain, in place of ad hoc
#                    (a Developer ID one, for a release other Macs open
#                    without being asked: it is signed for the hardened
#                    runtime, with Apple's timestamp)
# HARLO_NOTARIZE     1 has Apple notarize a release's app and disk image and
#                    staples its answer to both. It needs HARLO_SIGN_AS and
#                    an App Store Connect key: ASC_KEY_ID, ASC_ISSUER_ID and
#                    ASC_KEY_FILE (the .p8 file's path).
#                   signing
#
# macOS shows notifications only for a bundle it knows: one in a lasting
# place (not a temporary folder) that was opened once or registered.
# HARLO_BUNDLE_OUT  where the bundle goes, if not dist/
#
# Needs: cargo, cmake, ninja, rsvg-convert (brew install librsvg), Homebrew's
# gstreamer, and Xcode's command line tools (iconutil, codesign, install_name_tool).
set -euo pipefail
cd "$(dirname "$0")/../.."

FROM=
RELEASE=
while [ $# -gt 0 ]; do
    case "$1" in
        --from) FROM=$2; shift 2 ;;
        --release) RELEASE=1; shift ;;
        *) echo "bundle.sh: unknown argument $1" >&2; exit 2 ;;
    esac
done

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
ID=${HARLO_BUNDLE_ID:-com.arcticlatent.harlo.desktop}
OUT=${HARLO_BUNDLE_OUT:-dist}
if [ -z "$FROM" ]; then
    RELEASE=1
    TARGET=${CARGO_TARGET_DIR:-target}
    cargo build --release --locked -p harlo -p harlo-server
    FROM=$TARGET/release
    # The browser's program, a workspace of its own (browser-helper/README.md).
    mkdir -p "$TARGET/browser"
    BROWSER=$(cd "$TARGET/browser" && pwd -P)
    CEF_PATH=${CEF_PATH:-$BROWSER/cef} CARGO_TARGET_DIR=$BROWSER \
        cargo build --release --locked --manifest-path browser-helper/Cargo.toml
    cp "$BROWSER/release/harlo-browser-helper" "$FROM/"
fi
for binary in harlo harlo-server; do
    [ -x "$FROM/$binary" ] || { echo "bundle.sh: no $FROM/$binary" >&2; exit 1; }
done

APP=$OUT/Harlo.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources/licenses"
# harlo starts the harlo-server and the browser's program beside it.
cp "$FROM/harlo" "$FROM/harlo-server" "$APP/Contents/MacOS/"
if [ -x "$FROM/harlo-browser-helper" ]; then
    cp "$FROM/harlo-browser-helper" "$APP/Contents/MacOS/"
else
    echo "bundle.sh: no $FROM/harlo-browser-helper, so this Harlo has no browser panel" >&2
fi

# The icon: the logo's square at the size macOS draws its own (about four
# fifths of the canvas), at every size the Dock and Finder ask for.
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
sed 's/viewBox="0 0 64 64"/viewBox="-3 -3 70 70"/' packaging/harlo.svg > "$WORK/icon.svg"
grep -q 'viewBox="-3 -3 70 70"' "$WORK/icon.svg" || { echo "bundle.sh: packaging/harlo.svg changed shape" >&2; exit 1; }
SET=$WORK/Harlo.iconset
mkdir "$SET"
for size in 16 32 128 256 512; do
    rsvg-convert -w $size -h $size "$WORK/icon.svg" -o "$SET/icon_${size}x${size}.png"
    rsvg-convert -w $((size * 2)) -h $((size * 2)) "$WORK/icon.svg" -o "$SET/icon_${size}x${size}@2x.png"
done
iconutil --convert icns --output "$APP/Contents/Resources/Harlo.icns" "$SET"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>Harlo</string>
    <key>CFBundleExecutable</key>
    <string>harlo</string>
    <key>CFBundleIconFile</key>
    <string>Harlo</string>
    <key>CFBundleIdentifier</key>
    <string>$ID</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>Harlo</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>$VERSION</string>
    <key>CFBundleVersion</key>
    <string>$VERSION</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.developer-tools</string>
    <key>LSMinimumSystemVersion</key>
    <string>0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSHumanReadableCopyright</key>
    <string>MIT licence</string>
    <key>NSMicrophoneUsageDescription</key>
    <string>Harlo listens while you dictate a message. What you say is written down on this Mac.</string>
</dict>
</plist>
PLIST

LIC=$APP/Contents/Resources/licenses
cp LICENSE "$LIC/LICENSE"
cp THIRD-PARTY-NOTICES.md "$LIC/THIRD-PARTY-NOTICES.md"
cp crates/harlo/ui/fonts/Fredoka-OFL.txt "$LIC/fredoka-OFL.txt"
cp crates/harlo/ui/fonts/Inter-OFL.txt "$LIC/inter-OFL.txt"
cp crates/harlo/ui/fonts/JetBrainsMono-OFL.txt "$LIC/jetbrains-mono-OFL.txt"
cp crates/harlo/ui/file-icons/LICENSE "$LIC/file-icons-LICENSE"
cp crates/harlo/sounds/LICENSE.txt "$LIC/sounds-LICENSE.txt"
cp crates/harlo-core/themes/native/CREDITS "$LIC/themes-LICENSE"
for f in crates/harlo/ui/images/providers/*-LICENSE; do
    name=$(basename "$f" -LICENSE | tr '[:upper:]' '[:lower:]')
    cp "$f" "$LIC/provider-logos-$name-LICENSE"
done

python3 packaging/macos/gstreamer.py "$APP"

# The oldest macOS it runs on is the newest one anything inside was built
# for: Homebrew's libraries are built for the system of the Mac that makes
# the bundle.
MINIMUM=$(find "$APP/Contents/MacOS" "$APP/Contents/Frameworks" "$APP/Contents/Resources/gstreamer-1.0" -type f \
    -exec vtool -show-build {} \; 2>/dev/null | awk '$1 == "minos" { print $2 }' | sort -V | tail -n 1)
[ -n "$MINIMUM" ] || { echo "bundle.sh: couldn't read which macOS the programs need" >&2; exit 1; }
plutil -replace LSMinimumSystemVersion -string "$MINIMUM" "$APP/Contents/Info.plist"

# How it was installed, for a release: Harlo updates only one so marked.
if [ -n "$RELEASE" ]; then
    echo mac > "$APP/Contents/Resources/install-kind"
fi

# Signed with no identity unless one is named: enough for this Mac to treat
# it as one app. (Everything inside first, then the bundle around it.)
# (An empty HARLO_SIGN_AS is ad hoc too.)
SIGN_AS=${HARLO_SIGN_AS:--}
SIGN=(codesign --force --sign "$SIGN_AS")
if [ "$SIGN_AS" != - ]; then
    SIGN+=(--options runtime --timestamp)
fi
find "$APP/Contents/Frameworks" "$APP/Contents/Resources/gstreamer-1.0" -name '*.dylib' -exec "${SIGN[@]}" {} +
"${SIGN[@]}" "$APP/Contents/MacOS/gst-plugin-scanner"
"${SIGN[@]}" "$APP/Contents/MacOS/harlo-server"
if [ -e "$APP/Contents/MacOS/harlo-browser-helper" ]; then
    "${SIGN[@]}" --entitlements packaging/macos/browser.entitlements "$APP/Contents/MacOS/harlo-browser-helper"
fi
"${SIGN[@]}" --entitlements packaging/macos/harlo.entitlements "$APP"
codesign --verify --strict "$APP"

# Apple's word that it found nothing harmful in `$1` (a zip or a disk
# image), which a Mac asks for before it opens a download.
notarize() {
    : "${ASC_KEY_ID:?HARLO_NOTARIZE needs ASC_KEY_ID}" "${ASC_ISSUER_ID:?and ASC_ISSUER_ID}" "${ASC_KEY_FILE:?and ASC_KEY_FILE}"
    xcrun notarytool submit "$1" --key "$ASC_KEY_FILE" --key-id "$ASC_KEY_ID" --issuer "$ASC_ISSUER_ID" \
        --wait --timeout 45m --output-format json | tee "$WORK/notary.json"
    if ! grep -q '"status" *: *"Accepted"' "$WORK/notary.json"; then
        id=$(sed -n 's/.*"id" *: *"\([^"]*\)".*/\1/p' "$WORK/notary.json" | head -n 1)
        [ -z "$id" ] || xcrun notarytool log "$id" --key "$ASC_KEY_FILE" --key-id "$ASC_KEY_ID" --issuer "$ASC_ISSUER_ID" >&2 || true
        echo "bundle.sh: Apple didn't notarize $(basename "$1")" >&2
        exit 1
    fi
}
if [ -n "${HARLO_NOTARIZE:-}" ]; then
    [ -n "$RELEASE" ] && [ "$SIGN_AS" != - ] || { echo "bundle.sh: HARLO_NOTARIZE is for a release signed with HARLO_SIGN_AS" >&2; exit 1; }
    # The app first, so the one inside the disk image carries the answer too.
    ditto -c -k --keepParent "$APP" "$WORK/Harlo.zip"
    notarize "$WORK/Harlo.zip"
    xcrun stapler staple "$APP"
fi
echo "Harlo $VERSION ($ID) in $APP, for macOS $MINIMUM and later"

# The disk image: the app beside a link to Applications, to drag it there.
if [ -n "$RELEASE" ]; then
    [ "$(uname -m)" = arm64 ] || { echo "bundle.sh: releases are built on Apple silicon" >&2; exit 1; }
    DMG=$OUT/Harlo-$VERSION-arm64.dmg
    mkdir "$WORK/image"
    cp -R "$APP" "$WORK/image/Harlo.app"
    ln -s /Applications "$WORK/image/Applications"
    rm -f "$DMG"
    # (Now and then hdiutil makes the image too small for the files and
    # stops with "No space left on device"; the next try works.)
    for try in 1 2 3 4 5; do
        if hdiutil create -format UDZO -volname Harlo -srcfolder "$WORK/image" "$DMG"; then
            break
        fi
        [ "$try" -lt 5 ] || { echo "bundle.sh: hdiutil made no disk image" >&2; exit 1; }
        rm -f "$DMG"
        sleep $((try * 5))
    done
    if [ "$SIGN_AS" != - ]; then
        codesign --force --sign "$SIGN_AS" --timestamp "$DMG"
    fi
    if [ -n "${HARLO_NOTARIZE:-}" ]; then
        notarize "$DMG"
        xcrun stapler staple "$DMG"
    fi
    echo "Disk image in $DMG"
fi
