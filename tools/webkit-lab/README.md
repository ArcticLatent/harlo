# WebKitGTK control lab

Independent Linux probe, not a Harlo integration. Uses the installed Python 3 GI bindings (tested with PyGObject 3.58.1) to call the two installed WebKitGTK APIs directly. No browser download, Rust dependency or system installation. GTK owns the window. This tests the engine and a native widget, **not** embedding in the production Slint/Winit shell.

From the repository root, using the system Python with GI typelibs for the chosen GTK and WebKit versions:

```sh
python3 -u tools/webkit-lab/lab.py --gtk 3 --compact
python3 -u tools/webkit-lab/lab.py --gtk 4 --compact
python3 tools/webkit-lab/lab.py --gtk 4 --check
python3 tools/webkit-lab/lab.py --gtk 4 --gpu-info
```

`--gtk 3` selects GTK 3 + WebKit2 4.1. `--gtk 4` (default) selects GTK 4 + WebKit 6.0. Use `--check` and `--gpu-info` with either. In interactive mode choose **Show / hide targets**, **Click #2**, **Fill sample note**, **Scroll down** and **Click #1**. The last action should be refused until **Back to top**. Try direct mouse, text and wheel input in the view. **Start / stop chart** toggles continuous animation.

### What the checks cover

- The only served page is the bundled `../cdp-lab/src/page.html` dashboard at `/sales` on an ephemeral loopback port. The view uses an ephemeral context or network session, is muted and denies permission requests. Navigation is limited to the expected local page and quarter fragments. The GPU report runs separately on `webkit://gpu`. No real sites, authentication data, agent, service, debugger or personal browser profiles are needed. This is not a security boundary for untrusted sites.
- `--check` runs a fixed host-driven action sequence in an isolated JavaScript world. It inspects visible controls, adds numbered marks, checks the current DOM hit target, changes revenue from $5.46M to $6.74M, fills a non-sensitive fixture field, scrolls, verifies refusal of an offscreen action and returns to Q2. This tests DOM-based agent primitives, not a model, arbitrary sites, cross-origin frames, trusted input or user-activation-gated operations.
- A separate page-world probe reports secure context, `PublicKeyCredential`, credential method availability, and platform/conditional mediation capability if exposed. No credential is requested or created. **A successful control run does not mean passkeys work.** Both WebKitGTK 2.54.3 bindings returned secure context true but all three required interfaces missing. A separate throwaway run using fresh non-ephemeral data in a private home gave the same result. No authenticator flow could start.
- `--check` clears a WebGL canvas to green and reads back a pixel, then reports the result. The animation measurement counts `requestAnimationFrame` callbacks, not physical presentations. `--gpu-info` prints selected native WebKit diagnostics rather than trusting a potentially masked JavaScript renderer name. Both bindings reported NVIDIA GeForce RTX 5090, accelerated 2D canvas and a DMA-BUF renderer supporting hardware and shared memory. Changing pixels in the chart and GPU allocations for the WebKit web process were independently observed. This does not establish zero-copy for every frame.

### Why passkeys are missing

Neither binding exposes a switch to enable WebAuthn. Among 539 features per binding, the only related name was `LoginStatusAPIRequiresWebAuthn`, which does not implement authentication. In WebKitGTK 2.54.3, [the build option defaults to off](https://github.com/WebKit/WebKit/blob/webkitgtk-2.54.3/Source/cmake/WebKitFeatures.cmake#L316), [GTK does not override it](https://github.com/WebKit/WebKit/blob/webkitgtk-2.54.3/Source/cmake/OptionsGTK.cmake), and [the interface requires that build feature](https://github.com/WebKit/WebKit/blob/webkitgtk-2.54.3/Source/WebCore/Modules/webauthn/PublicKeyCredential.idl#L29-L34). [GTK/WPE WebAuthn support](https://bugs.webkit.org/show_bug.cgi?id=205350) is still open. A password manager or a different profile cannot expose a missing browser API. External authentication can work for flows with an explicit app callback, not as a general way to log in to arbitrary pages inside WebKit.

### Native Wayland with GPU Slint

[Wry 0.58.2](https://docs.rs/wry/0.58.2/wry/struct.WebViewBuilder.html#method.build_as_child) accepts only Xlib handles for Linux child windows. Its Wayland route needs a GTK container, not the Winit window used by Harlo. The reverse arrangement worked in a separate, disposable Rust probe, not in `lab.py`:

- GTK 3 owned one native Wayland window and the event loop. One half was a `GtkGLArea` with a custom Slint 1.19.1 window adapter and `SkiaRenderer::new_with_surface` wrapping GTK's current framebuffer via EGL/OpenGL. The other half was an ephemeral, sandboxed WebKitGTK 4.1 widget. No screencast, XWayland or Slint software renderer. This replaces the Winit/WGPU presentation path; it does not demonstrate zero-copy composition or exercise the full Harlo UI.
- Skia reported RTX 5090 and WebGL returned the expected green pixel. Compositor pointer clicks changed each half independently, WebKit reported a trusted click, and both kept their state after resizing from 1360 × 960 to 1200 × 800.
- With `GtkGLArea` auto-render off and redraws queued by Slint, the static Slint pane submitted **zero frames** during a four-second sample of visible chart animation. Using the compact settings below at 1360 × 960, process-tree PSS was 91.7 MiB with an empty second pane, 279.8 MiB with the idle dashboard (+188.1 MiB), and 283.1 MiB with the chart moving. CPU was 0.0% idle and 13.5% moving (one core = 100%). Single-run observations with a minimal Slint pane, not a production estimate. The dashboard HTML was loaded inline, not via the Python server.

### Python lab measurements

Run `python3 tools/webkit-lab/sample.py PID` using the printed lab PID. Sample the same flags with `--shell-only` for the matching native GTK baseline, then with the dashboard open and with the chart moving. Allow at least 10 seconds for startup and transient animations to settle, and do not interact during each sample. `--compact` reuses `../transcript-lab/memory.py` for a process-local transparent huge page opt-out and glibc trim hint, not a system setting. The sampler sums Linux process-tree PSS and counts CPU over approximately four seconds for processes present at both endpoints. One core = 100%. Optional NVIDIA `pmon` rows are restricted to lab PIDs. GPU memory is separate from PSS.

Representative compact samples, 1360 × 960 private Wayland compositor, 720 × 720 dashboard, default graphics settings. The compositor is not part of the measured tree. Idle and moving samples used separate launches.

| Host | Shell PSS | Settled PSS | Added | Idle CPU | Moving chart CPU |
|---|---:|---:|---:|---:|---:|
| GTK 3 / 4.1 | 41 MiB | 248 MiB | 207 MiB | 0.0% | 9.4% |
| GTK 4 / 6.0 | 106 MiB | 278 MiB | 172 MiB | 0.0% | 48.7% |

The idle samples rounded to zero after 12 seconds. They do not describe startup: sampling from three seconds after launch gave 3.4% and 26.8% respectively. Without `--compact`, early PSS was 292 MiB and 373 MiB, about 252 and 253 MiB above the corresponding baselines. Both views delivered roughly 60 animation callbacks per second. On GTK 4 a separate `GSK_RENDERER=gl` trial reduced moving CPU to about 10% but raised compact static PSS to 340 MiB. This is a host-renderer experiment, not a recommended global setting. These are short single-machine samples, not production Harlo memory estimates.
