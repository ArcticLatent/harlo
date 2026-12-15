# Linux transcript lab

A standalone rendering test, **not a replacement for Harlo's window**. No server, sessions, settings, IPC or network access are needed. `src/answer.md` is the entire sample answer. The draft is temporary and cannot be sent.

## Run

Use Rust 1.95 or newer with GTK 3 and WebKitGTK 4.1 development files (`gtk3-devel` and `webkit2gtk4.1-devel` on Fedora). The normal Harlo build does not depend on these packages. From the repository root:

```sh
cargo run --locked --manifest-path tools/transcript-lab/Cargo.toml
cargo test --locked --manifest-path tools/transcript-lab/Cargo.toml
```

To verify native Wayland, run with `GDK_BACKEND=wayland` and check for `GdkWaylandDisplay` in the sidebar or terminal. `GDK_BACKEND=x11` selects X11. Pass `-- --shell-only` to `cargo run` for the same shell without a browser. Compare idle **PSS across the entire process tree**, including the WebKit child processes, at the same window size.

## Measure memory (Linux)

Run one instance at a time. From the repository root, using the path to your built binary:

```sh
lab=./target/debug/harlo-transcript-lab
python3 tools/transcript-lab/memory.py "$lab" --shell-only
python3 tools/transcript-lab/memory.py "$lab"
python3 tools/transcript-lab/memory.py "$lab" --compact --shell-only
python3 tools/transcript-lab/memory.py "$lab" --compact
```

The helper samples `/proc` five seconds after launch and closes the test window unless you add `--keep-open`. Compare **total PSS minus matching shell-only PSS**. PSS apportions shared pages; other WebKit or graphics processes can change the file-backed share. `AnonHugePages` is a diagnostic, not additional memory. GPU memory is separate.

`--compact` opts this run and its children out of Linux transparent huge pages (`PR_SET_THP_DISABLE`) and asks glibc to return unused heap memory sooner (`MALLOC_TRIM_THRESHOLD_=65536`). No global policy, renderer, GPU driver, WebKit sandbox or application setting changes. The effect depends on kernel and allocator policy; it could cost CPU time. This is a measurement option, not a proposed default for Harlo.

### Observations on the test machine

Linux, transparent huge pages set to `always`, NVIDIA RTX 5090, WebKitGTK 2.54.3, 1360×960, one short answer. Representative five-second PSS in MiB, excluding the private compositor and X server:

| Host | Profile | Shell | With browser | Added |
| --- | --- | ---: | ---: | ---: |
| GTK, native Wayland | Default | 40 | 253 | 213 |
| GTK, native Wayland | Compact | 40 | 198 | 158 |
| Winit/Skia, XWayland | Default | 118 | 309 | 191 |
| Winit/Skia, XWayland | Compact | 114 | 259 | 145 |

These are warm runs, not peak memory or predictions for the full app. Some first launches reached 312 MiB on GTK. The compact GTK run still used about 77 MiB in the host, 19 MiB in the network process and 103 MiB in the web process. The saving was in anonymous memory. WebKit's document-viewer cache policy, disabling page cache, media and WebGL made little difference for this fixture.

The Winit rows are from a separate, disposable fixed-size probe, **not** a mode of this GTK app. It used Slint's Winit window accessor after window creation, Wry's `x11` feature and `build_as_child`, with GTK events pumped from the Slint loop. The default buffer handoff produced a blank child here. `WEBKIT_DMABUF_RENDERER_FORCE_SHM=1` worked on this driver and was used for both browser rows on XWayland. That copies frames through shared memory; it is not zero-copy. Slint reported Skia/WGPU and NVIDIA process monitoring showed GPU activity during forced shell redraws and WebKit scrolling. Drag-copy worked across the answer. This does not validate native Wayland child embedding: Wry 0.58.2 requires `build_gtk` there. Neither the transport override nor any GPU vendor override is set by `memory.py`.

## Check the integration

1. Drag from the answer heading through the list, code and table into the last paragraph. Copy with Ctrl+C or the browser's right-click menu.
2. Press F6 to switch to the Slint draft. Paste, select all and copy back. Newlines and table tabs should survive. F6 returns to the document.
3. Use **Copy Markdown** for the complete source, including fences and table separators, without the user question.
4. Open **Details**. The Slint dialog should cover the live document and block input behind it. Close it with Escape or Close.
5. Hide the rail, expand the draft and resize the window. The transcript should reflow without overlapping native controls or clearing the draft.

## Boundary

GTK owns the top-level window and event loop. Wry mounts WebKit inside a GTK box, positioned by the Slint shell's layout insets. A second Slint drawing area sits above both for the modal. Rust parses Markdown with pulldown-cmark, escapes raw HTML and sanitizes the document body with ammonia. Script execution is disabled.

This tests composition and selection with a static document. It does **not** validate Slint's existing Winit/Skia backend, GPU acceleration, assistive technology, IME, long histories or incremental updates. The small GTK adapter uses Slint software rendering and basic keyboard and pointer handling. Switching the production desktop to this host would require a separate integration decision.
