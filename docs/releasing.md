# Releasing

One command releases Harlo for Linux: the .deb, .rpm and Arch packages, the
AppImage, the signed update manifest and the GitHub release with its notes.
Harlo for macOS is added to that release afterwards, by hand, once the
version has been tried on a Mac ([The Mac app](#the-mac-app)). The iPhone
app is built and released from a Mac. No tag or push starts either.

## Making a release

1. Add a section at the top of [CHANGELOG.md](../CHANGELOG.md):

   ```markdown
   ## 2.0.1

   - Fixed …
   ```

   The version comes from that heading; the section's text becomes the
   release's notes (how to install is in the README). Settings → General
   shows the start of every section newer than the installed version (read
   from CHANGELOG.md at the release's tag), with a link to the releases
   page for the rest, so keep the first items the ones that matter.

2. Run, at GitHub's `main`:

   ```bash
   packaging/release.sh --dry-run   # optional: shows the version and notes
   packaging/release.sh
   ```

   It checks that the checkout is at GitHub's `main` and only CHANGELOG.md
   has uncommitted changes, and that the tests passed on `main`, sets the version in `Cargo.toml` and
   `Cargo.lock`, commits "Release 2.0.1", tags `v2.0.1`, pushes both, then
   follows the release workflow and prints the release's address.

Needs `git`, `cargo` and the GitHub CLI (`gh auth login`).

The iPhone app is released separately (TestFlight and the App Store); its
version doesn't follow this one.

## What the workflow does

`.github/workflows/release.yml` runs on a `v*` tag:

| Job | Runs on | Does |
| --- | --- | --- |
| tests | `ubuntu-24.04` | Harlo's tests (`.github/workflows/tests.yml`), on the tag itself |
| linux | `ubuntu-22.04` | Builds harlo, harlo-server and the browser panel's program, the AppImage and the .deb, .rpm and Arch packages (`packaging/linux/bundle.sh`, nfpm) |
| install | Ubuntu 22.04 and 24.04, Debian 12, Fedora 42, openSUSE Tumbleweed, Arch containers | Installs each package with its system's package manager, and the AppImage, then starts the server and the window there (`packaging/linux/check-start.sh`) |
| macos | `macos-15` (Apple silicon) | Only when the workflow is started by hand, never for a tag: builds `Harlo.app`, with the browser panel's program, in a disk image (`packaging/macos/bundle.sh`), signed and notarized, and checks that the app is whole and needs nothing of Homebrew's |
| publish-macos | `ubuntu-22.04` | Only when started by hand with a version: signs `macos-release.json` and adds it and the disk image to that version's release, with their checksums in `SHA256SUMS` |
| publish | `ubuntu-22.04` | Once all of the above but the Mac's passed: checks the tag against `Cargo.toml`, writes and signs `linux-release.json`, writes `SHA256SUMS`, publishes the release |

The publish job signs `linux-release.json` with the update-signing key and
checks it against the first public key built into Harlo, so a wrong key stops the
release instead of shipping an update nobody can install. Installed Harlos
read it from `releases/latest/download/linux-release.json` and install only
packages whose SHA-256 matches it. A Harlo built from source never looks.

A branch named `release-check…`, or "Run workflow" on the Actions page,
builds and tests every package without publishing (they're the run's
artifacts).

### The browser panel's program

`harlo-browser-helper` is built from its own workspace (`browser-helper/`),
linked with Chromium's library, which the build downloads (about 330 MB).
Chromium isn't in the packages: Harlo downloads it when the panel is turned
on.

- The packages depend on the libraries Chromium needs, listed in
  `packaging/linux/browser-libraries`. `bundle.sh` stops when a new Chromium
  needs others: change the list and `nfpm.yaml` together.
- Ubuntu 23.10 and later refuse Chromium's sandbox to programs they don't
  know. The .deb installs an AppArmor profile for the program
  (`apparmor-profile`, `deb/postinst`, `deb/postrm`). An AppImage can't, so
  there the panel says why it doesn't open. Containers don't have that rule:
  try a change to it on a real Ubuntu.
- On a Mac only this program gets the two permissions Chromium needs of the
  hardened runtime (`packaging/macos/browser.entitlements`).
- The pinned Chromium gets security fixes only through a new Harlo. Run
  `tools/browser-version.py` before a release: it says whether a newer one is
  out (GitHub runs it every Monday too). `browser-helper/README.md` has the
  steps to update.

### After an update

The package manager replaces both programs; Harlo offers Restart, which
starts the new window. The server on the computer keeps running the old
version, with its sessions, until Settings → General's Restart server.
An AppImage's server runs from a copy per version in
`~/.local/share/harlo/server/`, so replacing the AppImage doesn't pull it
from under the running server.

### The update-signing key

| Where | What |
| --- | --- |
| `crates/harlo-update-signing/src/lib.rs` (`PUBLIC_KEYS_B64`) | The public half, built into Harlo |
| `HARLO_UPDATE_SIGNING_KEY` repository secret | The private half, used only by the publish job |

Keep a copy of the private key somewhere safe (a password manager). GitHub
can't show a secret again, and without the key no release can update the
Harlos already installed.

To replace it, over two releases:

1. `cargo run -p harlo-manifest-signer -- keygen`, add the new public half to
   `PUBLIC_KEYS_B64` **after** the old one, and release. That release is still
   signed with the old key, which installed Harlos know, and from then on they
   know both.
2. Once people have had time to update, put the new public half first and
   change the secret to the new private half, together. The releases after
   that are signed with the new key.
3. Later, take the old public half out.

Harlos that skipped the release of step 1 can't take the later ones by
themselves: their people have to download one. The publish job stops a
release signed with any key but the first.

### What a release is built with

A tag on GitHub can be moved to other code, so what builds a release is named
exactly:

| What | Where |
| --- | --- |
| Rust | `RUST_VERSION` in `release.yml`, `tests.yml` and `packaging/linux/Containerfile` |
| nfpm | `NFPM_VERSION` and `NFPM_SHA256` in `release.yml` and the Containerfile (nfpm's `checksums.txt` has the sum) |
| appimagetool and the AppImage runtime | `packaging/linux/bundle.sh`, with their SHA-256 |
| GitHub's and others' actions | Every `uses:` in `.github/workflows`, by commit with the version beside it (`git ls-remote --tags https://github.com/actions/checkout`) |

### The Mac app

Once a version is released and has been tried on a Mac
([Working on the Mac](working-on-a-mac.md)), add its disk image to the
release:

```bash
gh workflow run release.yml -f mac_release=2.3.1
```

It builds the tag `v2.3.1`, whatever `main` has moved on to, and stops if
that version has no release yet or already has its disk image. Without
`mac_release` the workflow is a test: it builds everything and publishes
nothing.

The disk image is for Apple silicon, and for the runner's macOS and later:
Homebrew's libraries inside it are built for the system that makes it. It is
signed with Harlo's Developer ID certificate for the hardened runtime and
notarized by Apple, the app and the disk image both, so a Mac opens the
download without objecting. A Harlo on a Mac reads
`releases/latest/download/macos-release.json`, and replaces its app with the
one in the disk image.

The macos job takes the certificate from the `MACOS_CERTIFICATE_P12` secret
(the certificate with its private key, in base64) and its password from
`MACOS_CERTIFICATE_PASSWORD`, and notarizes with the App Store Connect key
the iPhone workflows use (`ASC_KEY_ID`, `ASC_ISSUER_ID`, `ASC_KEY_P8`).
Without the certificate's secrets, as in a fork, the app is signed with no
identity and not notarized. The certificate lasts until January 2028; a new
one takes its place in the same two secrets.

## Building packages locally

```bash
packaging/linux/build-in-container.sh   # dist/: the packages, built as the workflow builds them
packaging/linux/test-install.sh dist    # each installed and started on clean systems (Podman)
```

## Files

| Path | What |
| --- | --- |
| `CHANGELOG.md` | Release notes, newest first |
| `packaging/release.sh` | The release command |
| `packaging/changelog.sh` | Reads the version and notes from CHANGELOG.md |
| `packaging/release-manifests.sh` | Writes and signs the update manifest |
| `packaging/harlo.desktop`, `packaging/harlo.svg` | The menu entry and its icon |
| `packaging/linux/` | The bundle, nfpm's package definition, local builds and tests |
| `packaging/macos/` | The Mac app and its disk image (`bundle.sh`), the video libraries inside it (`gstreamer.py`), what it may do under the hardened runtime (`harlo.entitlements`), its update manifest (`release-manifest.sh`) |
| `crates/harlo-update-signing/` | What's signed, and the check Harlo makes |
| `crates/harlo-manifest-signer/` | The signing tool (not part of Harlo) |
| `crates/harlo-core/src/updates.rs` | Harlo's update: the manifest, the package for how it was installed, installing it, starting again |
| `crates/harlo/src/app/updates.rs` | Settings → General's Updates and the notification |
