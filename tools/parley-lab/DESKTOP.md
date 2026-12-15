# Parley in the Harlo desktop transcript

Parley draws the answers in the desktop transcript. `HARLO_PARLEY=0 cargo run --locked -p harlo` starts a desktop process with the native transcript instead. The variable doesn't change the server or saved settings.

## Select and copy

- Drag in either direction between reader blocks, including across different answers. Held within 40 px of the transcript's top or bottom edge, or beyond it, the drag scrolls on, faster the further out it is. Shift-click extends a selection too.
- The scrolling stops on release, Escape, when the window loses focus, when another session is shown and when there is nothing more to scroll. It runs no timer otherwise. Earlier history that loads meanwhile doesn't move the anchor.
- After a click or drag in the transcript, Ctrl+C copies the selection, Escape clears it and Ctrl+A selects the whole **answer** that was clicked.
- Copy includes assistant text only. It skips prompts, tool output, diffs and notices, separates blocks with blank lines and uses tabs between reader table cells. It does not include Markdown delimiters.
- Selection follows the answers when older history loads. Changing the selected text, removing an endpoint or leaving the session clears it.

## Rendering

Harlo keeps the virtualized Slint timeline. Parley lays out the original text with UTF-8 style ranges for bold, italic, strikethrough, inline code and the syntax colors from Harlo's existing highlighter. Tables measure and wrap individual cells. Drawing, hit testing and selection use the same cell positions. The accessibility label for a table keeps its space-aligned version.

Links are drawn and pressed like the rest. Blocks with HTML, empty blocks, and blocks beyond the layout or bitmap limits keep their native controls. A drag can't start inside them. One that passes over or ends on such a block takes it whole, and it is tinted as a whole. This is deliberate: finer selection there would need a second hit test that matches the native text layout.

Skia rasterizes glyphs on the CPU. Slint draws the highlights and composites the images. Each window caches up to 64 blocks and 8 MiB of pixel data, or 16 MiB on displays scaled above 1×, separate from visible images held by Slint. Opening another session empties the images and keeps the fonts. The Vello modes and [standalone measurements](README.md) belong to the lab, not the desktop.

## Desktop comparison (2026-12-15)

One release binary ran both ways against one private server with a scripted model, in turn and in alternating order, in a headless compositor that composites on the graphics card: RTX 5090, driver 620.85.02, 1400×900 at 144 Hz, scale 1, Slint's Skia renderer. Every window was a fresh process.

    cargo build --locked --release -p harlo --features slint/mcp --target-dir target/mcp
    cargo build --locked --release -p harlo-server
    tools/parley-lab/compare.py --rounds 4
    tools/parley-lab/compare.py --rounds 2 --turns 40
    tools/parley-lab/summary.py target/parley-compare/runs.json

The usual session has six turns, 24 sections and 19,830 bytes of Markdown (links, nested lists, multilingual text, Python, tables, quotes); the long one 40 turns, 160 sections and 133,110 bytes. Each cell is the mean of four windows (usual) or two (long). Cold is the first time the blocks are drawn, warm the same scrolling again.

| | Native, usual | Parley, usual | Native, long | Parley, long |
| --- | ---: | ---: | ---: | ---: |
| CPU per wheel notch, cold | 5.33 ms | 3.80 ms | 5.13 ms | 4.05 ms |
| CPU per wheel notch, warm | 5.42 ms | 3.79 ms | 5.12 ms | 3.94 ms |
| Frame time p50 / p99, warm | 6.94 / 7.06 ms | 6.94 / 7.03 ms | 6.94 / 7.04 ms | 6.94 / 7.04 ms |
| Wheel to next frame, warm, mean | 3.90 ms | 3.83 ms | 4.37 ms | 3.85 ms |
| Session opened, first time | 231 ms | 232 ms | 283 ms | 288 ms |
| Session opened again | 178 ms | 178 ms | 222 ms | 225 ms |
| CPU per frame of a streaming answer | 1.26 ms | 1.10 ms | 1.26 ms | 1.07 ms |
| CPU for a resize back and forth | 240 ms | 208 ms | 240 ms | 230 ms |
| Memory while scrolling, warm | 269.0 MiB | 278.1 MiB | 275.8 MiB | 289.7 MiB |
| Memory in another session after it | 277.0 MiB | 286.3 MiB | 284.1 MiB | 294.7 MiB |
| Memory at the end | 283.6 MiB | 297.7 MiB | 287.6 MiB | 309.0 MiB |
| Graphics memory | 70 MiB | 73 MiB | 70 MiB | 73 MiB |

- Memory is the window's proportional set size (PSS). Idle CPU was 0% in both. A selection drag cost 0.66 ms of CPU per pointer move and showed after 0.8 ms (p50) and 8.8 ms (p95).
- Parley takes about a quarter less CPU to scroll and 9–14 MiB more memory (21 MiB at the end of the long run).
- Before the cache was halved and kept its fonts, the same runs had Parley reopening a session in 203 and 251 ms. Memory hardly changed, so most of what Parley adds isn't cached pixels.
- Limits: one computer, one compositor, few windows per figure, and a frame limit of 144 Hz, which hides any difference below it. CPU per notch includes 400 ms after each leg and the compositor log that both modes write. The longest gaps in the raw figures are the rests between the legs and before a streamed answer.

An earlier comparison of debug builds on a display drawn by the CPU had both modes near 34 ms per notch and Parley 24 MiB above native. It doesn't describe a release build.

## While a session changes fast (2026-12-15)

    tools/parley-lab/burst.py --rounds 2

The same setup as above, with a 150-turn session whose history loads page by page while the wheel scrolls up (10 notches every 30 ms), and an answer of about 100 KB that streams in as 1000 pieces a second, once with the window following the end and once while the wheel moves through earlier answers. Both reading modes behave alike; each cell is the range over two windows of each.

| | Before | After |
| --- | ---: | ---: |
| Longest standstill while the long answer streamed | 574–1058 ms | none over 33 ms |
| CPU while it streamed | 68–72% of a core | 24–27% |
| Wheel to next frame, reading earlier answers, p95 | 14.5–23.2 ms | 6.6–6.7 ms |
| Wheel to next frame, reading earlier answers, longest | 45–59 ms | 7.0–8.9 ms |
| Longest standstill as a history page arrives | 64–84 ms | 59–65 ms |

(The first and last 0.5 s of each stream, when nothing is on its way, are left out of the standstills.)

- Stack samples of the window's main thread showed the cause: every piece had the whole answer parsed again, a row built for each of its blocks, and all rows compared by printing their styled text. The cost per piece grew with the answer until the window did nothing else.
- Now only the text from the last two top-level Markdown elements on is parsed again, and a block is told apart by its source. A test compares the result with a whole parse at every length of a text full of awkward constructs. A text with both a picture and a definition (`]:`) is still read whole.
- Memory is unchanged.
- What's left of the pause for a history page is colouring the code of its 100 messages, about 0.5 ms a code block.

## Typing in a large file (2026-12-15)

A Rust file of 78,660 bytes and 4,200 lines, 39 keys at its end and at its start, the window on a display drawn by the CPU: 50 ms of CPU a key when the whole file was coloured again, 34 ms now that only the changed 64-line pieces are. Harlo's own share of that is about 7%; the rest is the toolkit's text field laying out the whole text on each key.
