# harlo-browser-helper

The process that runs Chromium for the browser panel. Harlo starts it when a
page is first opened, and it ends with the last tab. It is a workspace of its
own, so building Harlo never downloads or links Chromium.

- It draws pages without a window and lends each frame to Harlo, which shows it.
- Both talk over a socket they share, in the shape `crates/harlo-browser-wire` gives.
- Chromium's sandbox and its separation of sites stay on.

## Building it

```sh
CARGO_TARGET_DIR=target/browser CEF_PATH=target/browser/cef \
    cargo build --release --manifest-path browser-helper/Cargo.toml
install -m 755 target/browser/release/harlo-browser-helper target/debug/
```

The first build downloads Chromium's library into `CEF_PATH`. Harlo offers the
panel only when the program is beside its own (or where `HARLO_BROWSER_BIN`
says), in Settings → Experimental.

## Running it

Harlo downloads the files Chromium needs when the panel is turned on, checks
their hash, and keeps them in `~/.local/share/harlo/browser`. The version is in
`crates/harlo-browser/src/runtime.rs`, and has to match the `cef` crate's here.

With `HARLO_BROWSER_LOG=1`, what Chromium writes about itself reaches the
terminal; otherwise it's left out.

`tools/browser-panel.py` tests the panel in the real window, on a private
display and with pages of its own. It reads Chromium's files from
`target/browser/runtime`; with `--download` it gets them as a first use does.
