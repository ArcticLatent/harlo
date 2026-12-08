#!/usr/bin/env bash
# Runs the iPhone app's UI tests on this Mac's simulators, as the iOS
# workflow does: the app plays back its recording of Harlo
# (ios/fixtures/recording.jsonl, from tools/ios-record.sh), so no server
# is used.
#
#   tools/ios/ui-tests.sh [quick|full]   quick (one phone) by default; full:
#                                        three phones and a large text size
#
# Every run has a simulator of its own (tools/ios/sim.py), and they go side
# by side. Each leaves a folder in $IOS_UI_OUT (target/ios-ui-tests by
# default) with every screen's picture, its accessibility audit,
# failures.txt and summary.json; INDEX.md lists them all.
#
#   IOS_RUNS="pro-light max-light"   only these runs of the set
#   IOS_NO_BUILD=1                   use what tools/ios/build.sh tests built
set -euo pipefail

set_name=${1:-quick}
[[ $set_name == quick || $set_name == full ]] || { echo "quick or full, not $set_name" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
root=$(git -C "$here" rev-parse --show-toplevel)
derived=${IOS_DERIVED:-$root/target/ios/dd}
out=${IOS_UI_OUT:-$root/target/ios-ui-tests}
results=$derived/results

[[ -n ${IOS_NO_BUILD:-} ]] || "$here/build.sh" tests
xctestrun=$(ls "$derived"/Build/Products/*.xctestrun | head -1)
runs=$(mktemp)
trap 'rm -f "$runs"' EXIT
python3 -I "$here/sim.py" runs "$set_name" > "$runs"
if [[ -n ${IOS_RUNS:-} ]]; then
  kept=$(mktemp)
  for name in $IOS_RUNS; do grep "^$name " "$runs" >> "$kept" || { echo "no run $name in $set_name" >&2; exit 2; }; done
  mv "$kept" "$runs"
fi
rm -rf "$out" "$results"
mkdir -p "$out" "$results"

# One run: the phone as Apple's own screenshots show it, then the tests.
one() {
  local name=$1 udid=$2 look=$3 size=$4 device=$5 dir=$out/$1
  [[ $size == "-" ]] && size=""
  mkdir -p "$dir/raw"
  xcrun simctl boot "$udid" 2> /dev/null || true
  xcrun simctl bootstatus "$udid" -b > /dev/null
  xcrun simctl ui "$udid" appearance "$look"
  xcrun simctl status_bar "$udid" override --time 9:41 --dataNetwork wifi --wifiMode active --wifiBars 3 \
    --cellularMode active --cellularBars 4 --batteryState charged --batteryLevel 100 || true
  TEST_RUNNER_HARLO_TEXT_SIZE="$size" xcodebuild test-without-building -xctestrun "$xctestrun" \
    -destination "id=$udid" -resultBundlePath "$results/$name.xcresult" > "$results/$name.log" 2>&1 || true
  xcrun xcresulttool export attachments --path "$results/$name.xcresult" --output-path "$dir/raw" > /dev/null 2>&1 || true
  xcrun xcresulttool get test-results summary --path "$results/$name.xcresult" > "$dir/summary.json" 2> /dev/null || true
  python3 -I "$here/results.py" "$dir" "$name" "$device"
  rm -rf "$dir/raw"
  xcrun simctl shutdown "$udid" > /dev/null 2>&1 || true
}

# (The runs on their own descriptor: xcodebuild reads stdin.)
pids=()
while read -r name udid look size device <&3; do
  one "$name" "$udid" "$look" "$size" "$device" &
  pids+=("$!")
done 3< "$runs"
for pid in "${pids[@]}"; do wait "$pid" || true; done

failed=0
while read -r name _ <&3; do
  grep -q '"result" *: *"Passed"' "$out/$name/summary.json" 2> /dev/null || failed=1
done 3< "$runs"
python3 -I "$here/results.py" --index "$out"
echo "$(find "$out" -name '*.png' | wc -l | tr -d ' ') pictures: $out/INDEX.md"
exit "$failed"
