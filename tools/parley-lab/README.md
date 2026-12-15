# Parley transcript lab

Standalone Rust experiment for continuous selection across Markdown blocks and messages. It uses local fixtures, not sessions. It needs system fonts and a WGPU-capable desktop, but no server, browser, account or network at runtime. The copy controls write to the clipboard; the lab does not read it.

To try Parley in a real Harlo session instead, see [the opt-in desktop reader](DESKTOP.md).

To run the standalone lab from the repository root:

```sh
export CARGO_TARGET_DIR="$PWD/target/parley-lab"
systemd-run --user --scope -q -p MemoryMax=12G cargo run --release --locked -j4 --manifest-path tools/parley-lab/Cargo.toml -- --varied --gpu
```

Choose a fixture and a rendering strategy independently:

| Fixture | Content |
| --- | --- |
| No fixture flag | One 550-byte answer from `../transcript-lab/src/answer.md` |
| `--history` | 4,999 indexed replies using three body lengths, then the 550-byte answer |
| `--varied` | 4,999 indexed replies alternating short and long bodies (13 lengths, 57–2,001 bytes), then `src/varied.md` (2,029 bytes). Includes long words, Unicode, code and two tables. |

| Renderer | Text rasterization |
| --- | --- |
| No renderer flag | Cached Skia. `skia-safe` 0.157.0 draws changed cells into CPU bitmaps. |
| `--gpu` | Incremental Vello. For the live answer, batch changed cells into one GPU texture per update. Reuse unchanged cells. |
| `--gpu-full` | Original Vello comparison. Redraw the entire live answer into one GPU texture per update. |

## Try it

- Drag in either direction across paragraphs, code, tables and replies. Scroll while holding the selection, or press End before releasing to span the history. Ctrl+A selects the whole transcript. Ctrl+C or **Copy selection** copies plain text with newlines and tab-separated table cells. Escape clears.
- Use the wheel, scrollbar, Page Up/Down or Home/End. Resize while reading older replies to check that the top message stays anchored. The footer shows the first message in the viewport and the page cache count.
- **Stream** replays the final answer every 70 ms in chunks of about 8 bytes (28 with `--varied`), rounded up to a UTF-8 boundary. **Finish** reveals the remainder. In history mode, jump to End first to follow it, or stay higher up to keep reading. A selection survives if the normalized text through its last endpoint is unchanged.
- **Copy Markdown** always copies the live answer's current source, not the selection or earlier replies.

## Rendering and cache boundaries

`pulldown-cmark` 0.13.6 normalizes the sample into UTF-8 with block and cell ranges. Parley 0.12.0 shapes each block or table cell and provides hit testing and selection geometry. Selection endpoints are global byte offsets independent of wrapping and page eviction. Slint draws highlights separately. `arboard` 3.7.0 handles clipboard ownership.

All modes use Slint 1.19.1 with Winit/Skia and WGPU 30 for composition. `vello` 0.12.1 (MIT OR Apache-2.0) shares Slint's device and queue through `unstable-wgpu-30`. Vello needs compute-capable limits rather than Slint's default WebGL2 limits. Check the adapter and backend printed at startup. Both Vello paths batch each static reply into a transparent RGBA texture. Neither creates CPU text bitmaps or reads back the texture. Parsing, shaping and scene construction still cost CPU time.

For `--gpu`, a changed cell gets a vertical strip in a new texture. Each Slint image clips its source to that strip in physical pixels. Unchanged cells retain their previous texture and clip, even if the tile moves. This avoids one submission per cell, but a single surviving strip can keep its entire texture alive. This is not a glyph atlas. Changes to wrapping, scale, markup or byte ranges can invalidate additional cells.

`History::from_messages` takes an iterator of Markdown messages, normalizes each independently and joins the results with two newlines. It appends an empty live answer; `update` supplies its current source. For example, `History::from_messages(["## First", "A **different** reply"])` starts with two completed messages and the live slot. The CLI fixtures use this same path. Only the fixture generator knows about numbered headings or repeated bodies.

Initial heights are estimates from normalized line lengths. A binary search finds the requested top message. The lab shapes actual pages outward from that anchor to cover the viewport plus 160 logical pixels on each side, without shaping intervening messages on a jump. It updates the cumulative positions and scroll offset together to preserve the top message and pixel offset where possible, or pins the end when following. On resize, previous heights serve as estimates until the messages are visible again. The scrollbar extent can change as estimates are corrected.

Scrolling within the same range reuses the Slint tile model. Only pages in that range keep images and layouts. The cache count also includes the live page: offscreen it still parses and measures each prefix for selection validation and scroll height, then drops its cells and images.

Startup still parses all static messages for exact copy offsets. Source, normalized text and the position index grow with history length. Updating positions can scan the remaining entries when the window changes. This does not test content exceeding GPU texture limits, full Markdown, accessibility for rendered text or production session updates.

## Checks and release measurements

Run `cargo test --locked --manifest-path tools/parley-lab/Cargo.toml` with the same target directory and memory cap. Tests include 4,999 unique Markdown messages plus a live answer, long jumps, reflow, empty messages, offscreen replay and re-entry. They also cover simulated Slint input, UTF-8 boundaries, reverse cross-reply selection, eviction and incremental CPU pixels against fresh layouts for every varied replay tick.

With lazy sizing, private Xvfb checks using `tools/gui-drive.py` and software Vulkan covered `--varied` (cached Skia) and `--history --gpu`. Dragging to End matched Ctrl+A byte-for-byte in both fixtures, and Copy Markdown matched the source. The viewport pixels matched before and after Stream/Finish at End, and stayed unchanged during offscreen replay after a scrollbar jump and resize.

### Earlier release comparison

The measurements below used the previous fixture-specific height index. They have not been repeated with lazy sizing.

On private Xvfb, `tools/gui-drive.py` exercised both GPU modes with `--varied`: dragging from the first reply to the last copied the same 5,362,854 bytes as Ctrl+A. The Markdown button copied the 2,029-byte source exactly. Captures checked narrow wrapping, wheel scrolling, natural replay and Finish. On private Wayland all three modes produced the same clipboard digest. Final viewport captures before and after replay differed by at most one RGB level per channel within each mode. The offscreen replay left the transcript pixels unchanged.

**Local comparison:** Linux release build, private 1360×960 headless Wayland display, NVIDIA GeForce RTX 5090, Vulkan. Two warm runs per `--varied` mode in reverse orders. CPU is a percentage of one core sampled over four seconds. Scroll input was 100 `wlrctl pointer scroll 100 0` events at 25 Hz. Each mode reached message 13. Press End, then Stream for the visible replay. The first run of each mode also replayed offscreen at message 13 (1.25% CPU each, no Vello submissions).

| 5,000 varied messages | Cached Skia | Full Vello | Incremental Vello |
| --- | ---: | ---: | ---: |
| Idle CPU | 0% | 0% | 0% |
| Scrolling CPU | 2.5–3.25% | 2.5–3.25% | 2.25–3.75% |
| Following stream CPU | 2.25–2.5% | 2.5–3% | 2.5–3.25% |
| Median visible update (ms) | 0.213–0.235 | 0.793–0.936 | 0.669–0.827 |
| 95th percentile update (ms) | 0.345–0.368 | 1.021–1.237 | 0.834–1.169 |
| Vello target pixels per replay | — | 39,953,160 | 2,663,186 |
| Whole-process PSS across samples (MiB) | 128–147 | 137–148 | 142–152 |

The timing and pixel rows use the 73 nonempty updates per replay, excluding the reset that exposes earlier replies. Both GPU modes submitted one texture per live update. The log counts Vello output texture area, **not** shader work, VRAM usage or final compositor pixels. The update timer covers parsing through model assignment and submission, **not** GPU completion or presentation. PSS includes shared mappings but excludes the compositor and is not a GPU memory measurement. The short runs were not isolated from other host workloads; small CPU differences are inconclusive.

The original `--history` fixture also produced matching clipboard output (1,538,335 bytes). One release replay each measured median updates of 0.183 ms for Skia, 0.693 ms for full Vello and 0.655 ms for incremental Vello.

Incremental rendering reduced live Vello target area by 93% on the varied fixture, but cached Skia still had the lowest update times. Keep Skia as the default for this experiment. These results do not establish production frame latency.
