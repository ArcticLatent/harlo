# Harlo · CDP lab

Standalone experiment. It launches an installed, **headed** Chromium in a new temporary user-data directory. Slint displays a JPEG screencast, not an embedded browser surface. No Harlo server, agent, search service or personal browser profile is involved.

## Run

From the repository root on Linux with a systemd user session:

```sh
./tools/cdp-lab/run.sh                 # fresh profile
./tools/cdp-lab/run.sh --profile-test  # restart Chromium once with that same profile
./tools/cdp-lab/run.sh --shell-only    # no browser or fixture server
```

Requires Rust, an installed Chrome/Chromium and a WGPU-capable desktop. The launcher uses the Fedora Chromium binary when present, otherwise chromiumoxide's detection. Set `HARLO_LAB_CHROME` to a trusted browser executable if needed. The independent Cargo entry point is `cargo run --locked --manifest-path tools/cdp-lab/Cargo.toml -- --profile-test`. Only Fedora Linux, Chromium 158, native Wayland and private X11 were exercised; other platforms, browser versions and display scales are unverified. Keep the browser window large enough for a 720 × 720 content area. Close the **lab** window to shut down its Chromium and remove its temporary profile.

1. Choose **Show targets**. Click **#2** to select Q3 ($6.74M), then **#1** for Q2 ($5.46M). The fixture numbers its controls in DOM order and checks the current hit target at the center before a scripted click. Scroll down to put the quarter controls out of view; the script should refuse to click them.
2. Click directly in the preview, type a quick note, use Backspace, scroll, switch to Notes and return. The tabs are distinct live pages. Text insertion and a few editing keys are implemented, not full keyboard shortcuts, IME, dragging or clipboard integration.
3. Choose **Take control**, switch windows to Chromium if the compositor doesn't raise it, change the quarter there, then **Resume preview** in the lab. Casting stops and preview input is ignored during takeover. Resume checks the original page handle and exact local URL, including the two allowed sales fragments. `about:blank` on that tab should block resume until you go back. Keep the fixture tabs open.
4. Click **Animate chart**. With **Adaptive** (the default), watch the label switch from **Live** to **Monitoring** about two seconds after the last interaction. Click Q3 once: the same click should change the selection and restore full speed. Select **Full speed** to disable automatic sampling.
5. **Hide browser** stops the screencast and removes the pane without closing Chromium or switching to native control. **Show browser** checks the selected fixture, reopens it at full speed and resumes the selected policy. This is an explicit pane control, not automatic detection of window minimization or occlusion.

## Boundaries

- Use only the supplied fixtures. Do not sign in or enter sensitive data. The profile test verifies a synthetic persistent cookie and a localStorage counter across **browser** restarts within one lab run, not account sessions across application launches. The loopback context exposed `PublicKeyCredential`; no authenticator, OS credential prompt or passkey flow was tested.
- `chromiumoxide` 0.9.1 handles the CDP connection, page lifecycle and typed input. The lab disables its default automation arguments, respects TLS errors, leaves Chromium sandboxing and OS password storage alone, and uses an ephemeral loopback debugging port. This library's launch path still adds `--disable-extensions`; extension password managers are not tested. `--disable-backgrounding-occluded-windows` prevented stalls when the X11 window was covered.
- Axum 0.8.9 serves only two bundled pages on an ephemeral loopback port. This is not network isolation: the browser can still initiate its own traffic. The debugger is powerful and remains attached during takeover. URL checks are a fixture guard, not a security boundary for arbitrary sites or concurrent navigation. There is no agent-facing CDP endpoint or credential tool.
- Tokio drives the handler and bounded command channel. Each frame goes through base64 and JPEG decoding (`image` 0.25.10), a CPU copy into a Slint pixel buffer, then Skia/WGPU rendering. Chromium may send the entire native content surface (1360 × 873 here); the lab crops its top-left 720 × 720 viewport rather than downscaling the input coordinate space. The UI accepts a frame before the worker acknowledges it. This is **not** zero-copy.

## Measurements

Use `python3 tools/cdp-lab/sample.py PID` with the PID from the launcher. It reuses the transcript lab's Linux process-tree sampler. Let each workload settle and avoid switching tabs during the roughly four-second interval. PSS sums proportional resident host memory, not VRAM. CPU is the delta of surviving processes' user and system ticks, with one logical core equal to 100%. Optional NVIDIA `pmon` output is filtered to lab PIDs. A dash is not a utilization measurement.

### Adaptive preview

On a private 1360 × 960 Wayland compositor (RTX 5090, Chromium 158, dev opt-level 1, JPEG quality 82), the following samples were taken in one session. The compositor is outside the measured tree. For reproduction, sample idle, choose Full speed and start the chart, then switch to Adaptive, hide, and show. Wait at least three seconds after each action before sampling. Leave the animation enabled throughout.

| Mode | Decoded frames/s | Tree PSS, MiB | CPU, % of one core |
|---|---:|---:|---:|
| Static page | Changes only | 753 | 0.5 |
| Full speed | 60 | 756 | 67.2 |
| Adaptive, monitoring | 10 | 755 | 23.2 |
| Hidden | 0 | 739 | 8.9 |
| Shown again, monitoring | 10 | 754 | 24.8 |

Adaptive asks Chromium for every sixth frame using CDP `everyNthFrame`, not a fixed FPS cap. After two seconds without input, two frames within 50 ms trigger monitoring. A click, key, wheel or scripted action returns to full rate. After 450 ms without a sample the lab restarts change-driven capture to refresh the final paint and catch sparse updates. Static pages do not need a polling loop.

Six alternating quarter clicks from monitoring mode all reached the page. Median callback-to-updated-image time was **50 ms** (37–55 ms), not physical display latency. The moving chart used about **65% less CPU** while monitoring than at full rate, but changing cadence saved almost no RAM. Hidden mode stops capture, not Chromium. NVIDIA reported roughly 126–129 MiB of combined framebuffer memory at full speed and 126 MiB during monitoring; utilization samples were too sparse for a reliable average.

### Earlier full-speed baseline

Separate run with the same hardware, display size and quality settings, before adaptive controls:

| State | Tree PSS, MiB | CPU, % of one core |
|---|---:|---:|
| Slint only | 110 | 0.0 |
| Sales, idle | 664 | 0.0 |
| Animated chart, preview on | 691 | 67.4 |
| Same chart moving in native window, preview off | 675 | 6.5 |
| Notes, both tabs open | 676 | 1.0 |
| Both tabs, idle takeover | 666 | 0.2 |

A preceding run measured 688 MiB for one idle page and 779 MiB for two. Chromium's process count and caches vary. The incremental first-page cost was about **554–577 MiB** versus roughly **331–339 MiB** in the separate CEF lab. Different binaries, fixtures and rendering paths make this a directional comparison.

- The moving chart delivered about 60 decoded frames/s in steady one-second windows. Static pages only send changes. Ten alternating quarter changes took a median **40 ms** (29–45 ms) from the Slint callback to setting a decoded image containing the requested active pill. This excludes physical input delay and final GPU presentation. Repeated clicks on an already selected quarter aren't a useful measurement.
- During motion NVIDIA reported about 62 MiB of framebuffer memory for the shell and 61–67 MiB for the Chromium GPU process. One shell sample reported 10% SM activity; most samples were unavailable. There is no reliable average GPU percentage from this run.

The runtime cost favors a preview that runs only when visible, with a lower frame rate for passive monitoring. Using the installed browser avoids distributing a browser engine, not the RAM or CPU cost of running it.
