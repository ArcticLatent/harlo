#!/usr/bin/env bash
# Builds the iPhone app for the simulator, as the iOS workflow does.
#
#   tools/ios/build.sh [app|tests]    app (the default): the app alone;
#                                     tests: the app and its UI tests
#
# The Xcode project is made from ios/Harlo/project.yml (xcodegen). What is
# built lands in $IOS_DERIVED (target/ios/dd by default): the app at
# Build/Products/Debug-iphonesimulator/Harlo.app. Nothing is signed.
set -euo pipefail

what=${1:-app}
[[ $what == app || $what == tests ]] || { echo "app or tests, not $what" >&2; exit 2; }
root=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
derived=${IOS_DERIVED:-$root/target/ios/dd}
log=$derived/build-$what.log
mkdir -p "$derived"

command -v xcodegen > /dev/null || { echo "xcodegen is missing: brew install xcodegen" >&2; exit 1; }
(cd "$root/ios/Harlo" && xcodegen generate --quiet)

if [[ $what == tests ]]; then
  action=build-for-testing; done_line="TEST BUILD SUCCEEDED"
else
  action=build; done_line="BUILD SUCCEEDED"
fi
xcodebuild "$action" -project "$root/ios/Harlo/Harlo.xcodeproj" -scheme Harlo -configuration Debug \
  -destination 'generic/platform=iOS Simulator' -derivedDataPath "$derived" -skipPackagePluginValidation \
  CODE_SIGNING_ALLOWED=NO > "$log" 2>&1 || true
if ! grep -q "$done_line" "$log"; then
  # (On GitHub each error is an annotation on the run.)
  mark=""; [[ -n ${GITHUB_ACTIONS:-} ]] && mark="::error::"
  grep -E "error:" "$log" | sort -u | head -40 | sed "s/^/$mark/" >&2
  echo "The build failed: $log" >&2
  exit 1
fi
echo "built: $derived"
