# Working on the Mac

For an agent, or a person, working on Harlo on the MacBook. Harlo for macOS
and the iPhone app are built, tested and released from a Mac. Harlo for
Linux is built and released from the Linux machine. Both use this one
repository and its `main` branch.

## Who does what

| | Linux machine | Mac |
| --- | --- | --- |
| Shared code (`crates/`, `tools/`, `site/`) | Changes, tests, pushes | Pulls, tests, may change and push too |
| Linux packages and their GitHub release | `packaging/release.sh` | Never |
| Harlo for macOS (`Harlo.app`, the disk image) | Never | Builds and tests; starts its release on GitHub |
| iPhone app (`ios/`) | May edit files; never builds or uploads | Builds, tests, uploads |

Nothing on GitHub starts an Apple build by itself:

- `.github/workflows/ios.yml` runs only when started by hand. A push to
  `main` does not build or upload the iPhone app.
- `.github/workflows/release.yml` publishes Linux packages for a `v*` tag.
  Its Mac jobs run only when the workflow is started by hand.

Don't start either from the Linux machine.

## Before starting: pull

```bash
git checkout main
git pull --ff-only
```

If the pull isn't a fast-forward, the Mac has commits `main` doesn't. Rebase
them onto `origin/main` and run the checks below before pushing. Never
force-push `main`.

Then read what came in, so you know what to look at on the Mac:

```bash
git log --oneline ORIG_HEAD..HEAD
git diff --stat ORIG_HEAD..HEAD
```

## Test what was pulled

Run these yourself and report results. The rules in `AGENTS.md` apply here
as on Linux: every test uses its own server and a scratch home, never the
real `~/.config/harlo`, `~/.claude` or the running server.

1. Build and check:

   ```bash
   cargo fmt --check
   cargo clippy --all-targets -- -D warnings
   cargo test -p harlo -p harlo-core -p harlo-client
   ```

   Add the crates the pull touched (`harlo-server`, `harlo-engine`,
   `harlo-video`).

2. The real window, for a pull that changed the UI (`crates/harlo/ui/`,
   `crates/harlo/src/present*`):

   ```bash
   tools/verify/verify.sh check window:<scenario>…
   ```

   `tools/verify/scenarios/` lists the scenarios; `tools/gui-drive.py`
   drives the window by hand. Look at the screenshots it takes.

3. What only a Mac shows. Changes are made and tested on Linux first, so
   check these by eye after a UI change:

   - the window beside the native title bar and traffic lights;
   - shortcut labels: ⌘ where Linux says Ctrl (`Keyboard.mac` in the
     `.slint` files);
   - fonts and text sizes on a Retina display;
   - notifications, the microphone prompt, the menu bar and the Dock,
     which need the bundle (`packaging/macos/bundle.sh --from
     target/debug`), not the bare binary.

4. The iPhone app, for a pull that touched `ios/`:

   ```bash
   (cd ios/HarloKit && swift test)
   tools/ios/build.sh tests
   tools/ios/ui-tests.sh quick
   ```

Report what failed with its output. Fix a failure that only shows on the
Mac here, with a test where one can catch it, and push it to `main` so the
Linux machine gets it.

## Releasing Harlo for macOS

A Linux release makes the tag and the GitHub release (`docs/releasing.md`).
The Mac's disk image is added to that same release, for the same version,
so both systems share one version and one release page. GitHub builds it,
on a clean Mac, with the certificate and keys it already holds: nothing is
signed on this MacBook, and no signing key needs to be here.

1. Pull and check out the released tag: `git checkout v<version>`.
2. Test it here, as above, and try the bundle of this very code:

   ```bash
   cargo build --release -p harlo -p harlo-server
   packaging/macos/bundle.sh --from target/release
   open dist/Harlo.app
   ```

   (Signed for this Mac only; the script's header lists what it needs.)
3. When it's good, ask the user, then start the release's Mac build:

   ```bash
   gh workflow run release.yml -f mac_release=<version>
   gh run watch "$(gh run list --workflow release.yml --limit 1 --json databaseId --jq '.[0].databaseId')"
   ```

   It builds the tag, signs and notarizes the app, and adds
   `Harlo-<version>-arm64.dmg` and the signed `macos-release.json` to the
   release. It refuses a version with no release, and one that already has
   its disk image.
4. Download the disk image from the release page and open it on the Mac. A
   Harlo already installed on a Mac should offer the update.

If the tag itself is broken on the Mac, don't patch around it: fix it on
`main`, and the fix goes out with the next version from the Linux machine.

No Mac release has been made this way yet, so treat the first as a trial
and tell the user what happened at each step.

## Releasing the iPhone app

The iPhone app has its own version, which doesn't follow the desktop's. It
is tested on this Mac and then built, signed and uploaded by GitHub, on its
Mac with the App Store Connect key it holds: nothing is signed here, and no
Apple key needs to be here. Nothing below runs by itself; a push never
starts it. Every `gh workflow run` here uses Mac minutes of the plan and
some of them publish, so ask the user before each.

### 1. Get it ready on the Mac

1. Pull `main` and test what changed:

   ```bash
   (cd ios/HarloKit && swift test)
   tools/ios/build.sh tests
   tools/ios/ui-tests.sh quick      # full: three phones and a large text size
   ```

   Look at the pictures the UI tests leave (`target/ios-ui-tests`, with
   `INDEX.md`). When the desktop or the server changed what the phone
   shows, record the tour again first (`tools/ios-record.sh`), which uses a
   sandbox server and never the real one.
2. Try the app in the simulator, and on a real phone when the change is to
   pairing, notifications, the camera or anything else the simulator
   can't show.
3. Set the version. `MARKETING_VERSION` is in `ios/Harlo/project.yml` once
   for each target: change them all to the same new version. The build
   number is not set by hand: the upload uses the workflow run's number.
4. Write what's new for the App Store in
   `packaging/app-store/en-US/whats-new.txt`, and update the other texts
   there if the app's page should change (`packaging/app-store/README.md`
   has the fields and their limits).
5. If screens changed, take the App Store's screenshots again and put them
   in `packaging/app-store/en-US/screenshots/`:

   ```bash
   tools/ios/screenshots.sh --store
   ```

6. Commit and push to `main` (only when the user asks, as always).

### 2. Upload to TestFlight

```bash
gh workflow run ios.yml -f testflight=true
gh run watch "$(gh run list --workflow ios.yml --limit 1 --json databaseId --jq '.[0].databaseId')"
```

It runs HarloKit's tests, archives `main`, signs it and uploads it. The run
ends with a notice naming the build's number; note it. When App Store
Connect refuses the upload (a version already released, a build number
already used), the run says why.

TestFlight shows the build after Apple has processed it, some minutes
later. Have the user install that build from TestFlight on a real phone and
try it before going on.

### 3. Send it to the App Store

```bash
gh workflow run app-store.yml -f action=status
gh workflow run app-store.yml -f action=prepare -f version=<version> -f build=<build number>
gh workflow run app-store.yml -f action=submit -f version=<version>
```

- `status` only reads: what is live, what is in review.
- `prepare` makes the version on the App Store from what
  `packaging/app-store` holds (texts, screenshots) and attaches the build.
  Nothing is sent yet: have the user look at the page in App Store Connect.
- `submit` sends it to Apple for review. It can't be taken back from here
  (a submission is cancelled in App Store Connect), so it needs the user's
  word each time.

A new version is released the way the live one was: by itself once Apple
approves it, unless the user set that version to wait for them in App
Store Connect.

### What to report

The version and build number, each run's address and how it ended, what the
user tried on the phone, and where the version stands (uploaded, prepared,
in review, released).
