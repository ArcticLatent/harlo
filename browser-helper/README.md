# harlo-browser-helper

The process that runs Chromium for the browser panel. Harlo starts it when a
page is first opened, and it ends with the last tab. It is a workspace of its
own, so building Harlo never downloads or links Chromium.

- It draws pages without a window and lends each frame to Harlo, which shows it.
- Both talk over a socket they share, in the shape `crates/harlo-browser-wire` gives.
- Chromium's sandbox and its separation of sites stay on.

## Building it

```sh
CARGO_TARGET_DIR=$PWD/target/browser CEF_PATH=$PWD/target/browser/cef \
    cargo build --release --manifest-path browser-helper/Cargo.toml
install -m 755 target/browser/release/harlo-browser-helper target/debug/
```

It needs cmake and ninja. The first build downloads Chromium's library into
`CEF_PATH`. Harlo offers the
panel only when the program is beside its own (or where `HARLO_BROWSER_BIN`
says), in Settings → Browser.

## Updating Chromium

Harlo follows the line that Chrome's extended stable channel is on: a line stays
there for months, and gets security fixes every week or two.
`tools/browser-version.py` says whether there is a newer build of it, or a newer
line to move to, and `.github/workflows/browser-version.yml` runs it every
Monday: a run that fails means it's time to update.

1. Give `crates/harlo-browser/src/runtime.rs` the new `VERSION`, the `URL` of its
   `linux64_minimal` archive, and that archive's `SIZE` and `SHA256`. The same
   for a Mac, from the `macosarm64_minimal` one.
2. When the first number changes, raise `cef` in `browser-helper/Cargo.toml` and
   its `Cargo.lock` to a release for the same line, and build the helper.
   Within a line the helper stays as it is: CEF keeps its interface.
3. Run the four checks below, the first with `--download`; on a Mac the first
   two.
4. Compare what `readelf -d` says the new `libcef.so` needs with
   `packaging/linux/browser-libraries`. `packaging/linux/bundle.sh` does that too,
   but with the build the `cef` crate brings, which may be an older one of the line.

## Running it

Harlo downloads the files Chromium needs when the panel is turned on, checks
their hash, and keeps them in `~/.local/share/harlo/browser`. The version is in
`crates/harlo-browser/src/runtime.rs`, and has to be of the same line as the
`cef` crate's here; a test there compares them.

The program runs from where it was installed and finds Chromium through
`LD_LIBRARY_PATH`. Ubuntu lets only programs it knows by their place make the
namespaces Chromium's sandbox needs: the .deb installs an AppArmor profile
(`packaging/linux/apparmor-profile`).

On a Mac there is more to it (`src/mac.rs`):

- Chromium's processes may read only the folder their program lies in, so
  Harlo puts a copy of the program beside Chromium's files and runs that. It
  loads Chromium itself: nothing is linked.
- In a signed Harlo the program has two permissions that the window and the
  server don't (`packaging/macos/browser.entitlements`): to load Chromium,
  which Harlo doesn't sign, and to compile pages' scripts.
- Sign-ins are sealed with a key in the person's keychain, but only when an
  Apple certificate signed Harlo: the keychain knows a program by that. Others,
  such as a build of your own, keep them until the browser closes, and never
  touch the keychain.
- No window of the system's knows the page, so nothing turns the Mac's editing
  keys into commands. `src/mac/keys.rs` does.

With `HARLO_BROWSER_LOG=1`, what Chromium writes about itself reaches the
terminal; otherwise it's left out.

`tools/browser-panel.py` tests the panel in the real window, on a private
display and with pages of its own. It reads Chromium's files from
`target/browser/runtime`; with `--download` it gets them as a first use does.
On a Mac the window opens on the screen, and the system's file dialog is left
out, as nothing can drive it there.

`tools/browser-agents.py` tests agents in the browser the same way, with a
scripted model. `tools/browser-typing.py` writes Chinese and Japanese in a page,
with real input methods in a desktop of its own. `tools/real/browser-agent.py` has a
real model mend a page.

## What the window does for it

Chromium has no window of its own here, so Harlo's shows what would open one:
the right-click menu, the desktop's file dialog, the field that finds a text,
and what an input method offers. The helper only says what's asked for and
passes the answer on. Zoom is kept for each site until the browser closes.

When the person points at things for a message, `src/point.rs` says what's
under the pointer, takes down what was picked, and follows it as the page
scrolls. The window draws the outlines and the marks: nothing is added to the
page.

## Agents

Settings → Browser → Agents use the browser. The window offers the
server's agents ten tools, `harlo_browser.open` and so on. `src/agent.rs` does
what they ask, in these bounds:

- The person allows each site in the chat, for that chat. Before it acts and
  after it reads, the helper compares the page's own origin with those allowed.
- Only fixed steps: no script of the agent's runs in a page, and no debugging
  port is open.
- Fields for passwords, one-time codes and cards aren't read or filled in, and
  there's no picture of a page that shows one as typed, in a frame of another
  site either. Addresses lose what looks like a token.
- A file dialog that an agent's click opens is dismissed.
- Frames of other sites aren't read, though a picture shows them.
- A click can lead to another site, which then loads. It's read and used only
  once the person allows it.
