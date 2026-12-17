#!/usr/bin/env bash
# Takes a picture of every screen of the iPhone app from the simulator, as
# the iOS workflow does: the app's `-tour` mode shows each screen with
# sample content, dark and light, and saves it.
#
#   tools/ios/screenshots.sh [--store] [--site-theme]
#
#   --store        on a Pro Max: the App Store's 6.9-inch size
#   --site-theme   in the website's themes (ios/fixtures/site-theme.json),
#                  not Harlo's own
#
# The pictures land in $IOS_SHOTS_OUT (target/ios-screenshots by default).
# The phone is a simulator of Harlo's own (tools/ios/sim.py).
#
#   IOS_NO_BUILD=1   use what tools/ios/build.sh built
#   IOS_TOUR_ONLY=…  only these screens (chatTurns,chatFiles,…: Tour.Step)
#   IOS_TEXT_SIZE=…  at this text size (accessibility-large, …: simctl ui)
set -euo pipefail

kind=pro; theme=""
for arg in "$@"; do
  case $arg in
    --store) kind=max ;;
    --site-theme) theme=1 ;;
    *) echo "--store or --site-theme, not $arg" >&2; exit 2 ;;
  esac
done
here=$(cd "$(dirname "$0")" && pwd)
root=$(git -C "$here" rev-parse --show-toplevel)
derived=${IOS_DERIVED:-$root/target/ios/dd}
out=${IOS_SHOTS_OUT:-$root/target/ios-screenshots}
app=com.arcticlatent.harlo

[[ -n ${IOS_NO_BUILD:-} ]] || "$here/build.sh" app
read -r udid device < <(python3 -I "$here/sim.py" one "$kind")
trap 'xcrun simctl shutdown "$udid" > /dev/null 2>&1 || true' EXIT
xcrun simctl boot "$udid" 2> /dev/null || true
xcrun simctl bootstatus "$udid" -b > /dev/null
# The status bar as Apple's own screenshots show it.
xcrun simctl status_bar "$udid" override --time 9:41 --dataNetwork wifi --wifiMode active --wifiBars 3 \
  --cellularMode active --cellularBars 4 --batteryState charged --batteryLevel 100 || true
# An earlier tour's pictures and its mark go with the app.
xcrun simctl uninstall "$udid" "$app" > /dev/null 2>&1 || true
xcrun simctl install "$udid" "$derived/Build/Products/Debug-iphonesimulator/Harlo.app"
xcrun simctl ui "$udid" content_size "${IOS_TEXT_SIZE:-large}"
tour=(-tour)
[[ -z $theme ]] || tour+=(-tour-theme "$(cat "$root/ios/fixtures/site-theme.json")")
[[ -z ${IOS_TOUR_ONLY:-} ]] || tour+=(-tour-only "$IOS_TOUR_ONLY")
xcrun simctl launch "$udid" "$app" "${tour[@]}" > /dev/null
data=$(xcrun simctl get_app_container "$udid" "$app" data)
for _ in $(seq 180); do [[ -f $data/Documents/tour/done ]] && break; sleep 1; done
rm -rf "$out"
mkdir -p "$out"
cp "$data"/Documents/tour/*.png "$out/" 2> /dev/null || true
count=$(find "$out" -name '*.png' | wc -l | tr -d ' ')
[[ -f $data/Documents/tour/done ]] || { echo "The tour didn't finish ($count pictures)" >&2; exit 1; }
echo "$count pictures on ${device//_/ }: $out"
