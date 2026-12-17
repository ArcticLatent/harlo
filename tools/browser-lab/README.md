# Harlo browser lab

A Linux feasibility test, separate from the app and server. The native Slint shell embeds a fixed 720×720 Chromium surface. **Local demo only:** the two tabs use a bundled dashboard, not arbitrary URLs. There is no agent connection, debugging port, general script bridge or access to a real browser profile. Each launch creates a new temporary profile and removes it on normal exit.

## Run

From the repository root, run `tools/browser-lab/run.sh` on native Wayland. Use `tools/browser-lab/run.sh --shell-only` for the same executable without initializing the browser. The first build downloads CEF and needs several GiB of free build space. It uses a systemd user scope, a Rust 2024 toolchain (tested with 1.100.1), CMake, C/C++ tools and the usual Slint/Skia build prerequisites. The default cache is `target/browser-lab/`. Chromium needs working Linux sandbox support; don't disable it to get past a launch failure.

The experiment deliberately targets one NVIDIA DRM render device with the NVIDIA Vulkan driver, not hybrid graphics or a general desktop configuration. Test at 1× scale with at least 1040×812 logical pixels. CPU frames aren't displayed as a fallback. If the browser is blank, check the native status text and terminal rather than counting the run as a success.

1. The dashboard starts at **Q2**. **Run test click** sends a fixed pointer click to Q3 through CEF. Compare the changed revenue and chart. Try switching quarters directly and using Back and Forward.
2. **Mark revenue** toggles a native overlay. It's a fixed rectangle, not an element locator or drawing tool.
3. Open **Notes** to create a second browser view. Return to **Quarterly sales**: the first page should retain its selected quarter and annotation. Notes only detects whether the WebAuthn interface exists, not whether authentication will work.

## How it works

`cef` 156.7.0 (MIT/Apache-2.0 Rust bindings, CEF 156.0.31) supplies off-screen rendering and the WGPU 30 texture importer. `slint` 1.19.1 supplies Winit, Skia and the same WGPU version. `tempfile` 3.27.0 and `url` 2.5.9 create a throwaway profile and correctly encoded local file URL. The external CEF/Chromium runtime has separate licence, notice, distribution and security update requirements. It is not part of Harlo's dependency graph.

CEF's windowless Alloy mode delivers a borrowed DMA-BUF. The importer copies synchronously while the callback owns the frame. A GPU blit converts BGRA to an RGBA render attachment that Slint accepts. This is not zero-copy. The unsafe boundary requires the same GPU and driver; the probe checks the single render node, driver, Vulkan adapter and NVIDIA modifier. Multi-GPU use would need explicit device matching. The 10 ms message pump is for the experiment, not an idle power optimization.

## A browser in a process of its own

`split/` keeps the browser out of the window's process. `split/lab.py` builds it, runs it on a private headless compositor with a scratch home and the local `split/page.html`, and checks and measures its whole life; nothing goes on the network.

- **`host`** is a Slint window that isn't linked to CEF. It starts the helper when asked, imports each frame's DMA-BUF, copies it on the GPU (with the hand-over between the two processes' queues) and says when it's done with it.
- **`helper`** is the browser. It runs Chromium's own message loop, lends frames over a `SOCK_SEQPACKET` socket, and ends when asked or when the host goes away.
- **`wire`** is what they say to each other.

Results on 2026-12-15, RTX 5090, native Wayland, one 720 × 720 page, release builds. Memory is PSS of the window and every browser process:

| | Memory (MiB) | GPU memory (MiB) | CPU, window + browser (% of a core) |
| --- | ---: | ---: | ---: |
| No browser | 173 | 54 | 0 |
| Page open, still | 628 | 94 | 0 + 1.0 |
| Page moving, 60 frames a second | 657 | | 4.1 + 9.5 |
| Page hidden | | | 0 + 0.2 |
| Browser closed again | 182 | 54 | |

The first frame comes 350 ms after a cold start and about 290 ms after later ones. Taking a frame over takes 0.5 ms (p95 0.8 ms). Closing ends all ten processes in 25 ms. The three memory options below save 8 MiB here too, so they aren't worth their cost.

It passed: clicks and Unicode text; no frames while hidden; 60 quick resizes and scales from 1× to 2×, to the page's last corner; a crashed page; a killed browser; a killed window in the middle of a frame; 20 more openings with no descriptor, process, file or memory left behind; and the browser's sandbox around its page processes.

Learned on the way:

- `--ozone-platform=headless` has no buffers to share, and then no frame comes at all and no error either. The helper uses the desktop's Wayland connection, without opening a window. A host must give up on a first frame that doesn't come.
- CEF 156 ignores `GetScreenInfo`'s scale when it shares its buffers, and `--force-device-scale-factor` too. The helper gives the view its size in pixels and zooms the page by the scale. Zoom is kept per site, so it has to be set again when the page goes to another.
- The host owns a scratch folder for everything the browser writes, and removes it however the browser ended.

### Sign-ins and profiles

`split/profile.py` signs in to a site of its own on the loopback address, with a made-up account, and takes the browser's profile through its life. `BROWSER_LAB_PROFILE` names a profile that stays; without it, the profile goes with the browser. All of it passed on 2026-12-15:

- A sign-in, local storage and IndexedDB are there after closing the browser or the window. Cookies that end with the session are kept too, since closing the view isn't signing out.
- One browser at a time has a profile, through a system lock beside it that goes when its holder ends, killed or not. A second window is told so. A temporary profile runs beside it and shares nothing.
- A browser killed half a second after a sign-in still has it: the helper writes cookies out after each page, where Chromium would wait half a minute.
- Signing out on the site lasts; `Ask::Forget` takes one site's cookies and storage; clearing removes the profile's folder, and is refused while another window uses it.
- Typed passwords aren't saved anywhere, and only the folder's owner can open it.

What the product has to decide:

- **Cookies are only protected by a key store.** With one on the session bus they are encrypted with a key of its own (`v11`). Without one Chromium uses a key that's the same everywhere (`v10`), so whoever reads the file has the sign-ins.
- **Opening a profile without the key store it was made with deletes its sign-ins.** Harlo should look for the key store first, and offer a temporary profile when it's missing or locked.
- Pages that open a window get none yet (`Tell::Popup`). Some sites sign in through one.

### Passkeys

`split/passkey.py` is for trying them by hand, on the desktop, with a site of its own whose signatures it checks with openssl; the person answers every prompt. `--check` runs on the private screen and makes no passkey. It passed: without any provider the browser says so to the page and waits for the person; the page can give up; closing or killing the browser while it asks ends everything.

While it asks, Chromium lets no click through to the page. Its prompt is a window of its own, not part of the page's picture. On Linux there is no built-in provider: a person needs a USB security key, or a phone and Bluetooth. No real key or phone has been tried.

Not tried: several tabs, real websites (which need more memory than this page), other GPUs and machines with two, X11, and the Mac, whose shared surfaces work differently.

## On a Mac

`mac/` is the split experiment again for macOS, kept apart from the Linux one: `mac/lab.py` builds it, opens a real window with the same local page, and checks and measures its life. The browser has a scratch profile and a stand-in for the keychain, and nothing goes on the network. `CEF_PATH` names an unpacked CEF for `macosarm64`. The bindings build with Ninja; `CMAKE` can name a wrapper that asks for Unix Makefiles instead.

All of it passed on 2026-12-16 with CEF 156.0.35 on an M5 Pro, one 720 × 720 page, release builds. Memory is the footprint macOS counts, of the window and every browser process:

| | Memory (MiB) | CPU, window + browser (% of a core) |
| --- | ---: | ---: |
| No browser | 63 | 0 |
| Page open, still | 425 | 1.0 + 2.3 |
| Page moving, 60 frames a second | 572 | 21.5 + 30.6 |
| The same at 2× scale | | 26.5 + 29.8 |
| Page hidden | | 0 + 0.9 |

The first frame comes after 270 to 460 ms, and about 180 ms when opened again. Taking a frame over takes 1.7 ms (p95 2.4 ms), at 2× 2.8 ms (p95 3.6 ms). Closing ends all processes in 60 ms. The window keeps about 250 MiB after 20 openings, and doesn't grow further.

- **Frames.** Each is an `IOSurface`, sent as a Mach port to an inbox the window opens under a random name. The window takes only messages the kernel says are from the browser it started. Metal reads the surface in place; the window copies it and answers, as on Linux.
- **Where Chromium lies.** Its sandbox lets its processes read the folder, or the app, that their program lies in. `main_bundle_path` doesn't change that. So the browser's program has to lie beside Chromium, and its property list is inside the program.
- **Signing.** A release has the hardened runtime, which refuses the downloaded Chromium: it isn't signed by the same team. It loads when the browser's program, not Harlo, has `com.apple.security.cs.disable-library-validation`. Pages also need `com.apple.security.cs.allow-jit`; without it they end at once. With both, a hardened copy passes the short check, sandbox included. This was tried with ad hoc signatures, not with a Developer ID or a notarized app.

## Linux WebAuthn follow-up

The checks below used the same windowless binary (CEF 156.0.31, Chromium 156.0.8078.100) in a disposable directory with a private Wayland compositor, fresh profile, disconnected session bus and Chromium sandbox enabled. A temporary loopback-only DevTools connection drove **virtual** authenticators against a secure `http://localhost` origin. No screencast, real account, physical authenticator, external identity provider or production profile was involved. `run.sh` does not open this connection or run these tests.

- Before emulation, `isUserVerifyingPlatformAuthenticatorAvailable()` returned false. Client capabilities reported `conditionalGet: true` but `passkeyPlatformAuthenticator`, `userVerifyingPlatformAuthenticator` and `hybridTransport` were false. This describes the isolated profile, not the availability of a phone or hardware key on a normal desktop.
- With the test UI suppressed, virtual CTAP 2.1 internal **and** USB authenticators each registered a discoverable ES256 credential with user verification required. After reloads, both signed fresh challenges with and without an explicit credential ID. The verifier checked origin, challenge, RP ID hash, user presence and verification flags, credential and user IDs. OpenSSL verified all four signatures using the registration public keys and rejected altered inputs. Counters advanced 1 → 2 → 3. This tests browser processing, not persistence across restarts or a real provider.
- With the test UI enabled and virtual presence withheld, Chromium opened a **separate Wayland window**, not pixels inside Slint’s browser texture. Clicking **USB security key** reached the insert/touch prompt. The request was canceled. In another run with virtual presence enabled and all three memory options below, the virtual USB credential registered. Selecting the synthetic account in Chromium’s native **Use a saved passkey** chooser completed discoverable sign-in. Both that and ID-directed sign-in passed the signature and tamper checks. Production prompts must remain under user control, separate from agent input.

[CEF inherits Chrome’s browser client](https://github.com/chromiumembedded/cef/blob/e603d97dd5cb8b0e37d8f1daa2bc5c7eab1aa7a5/libcef/browser/chrome/chrome_content_browser_client_cef.h#L18-L20). [Chromium selects a virtual discovery factory during testing](https://github.com/chromium/chromium/blob/156.0.8078.100/content/browser/webauth/authenticator_common_impl.cc#L355-L368). The [normal discovery factory](https://github.com/chromium/chromium/blob/156.0.8078.100/device/fido/fido_discovery_factory.cc#L46-L108) includes USB HID and conditional hybrid discovery but no generic Linux internal authenticator. [Browser-provided passkeys](https://github.com/chromium/chromium/blob/156.0.8078.100/chrome/browser/webauthn/chrome_web_authentication_delegate.cc#L432-L472) have additional account, password sync and key-provider requirements. Do not assume access to another browser’s passkeys.

## Measurements

On an RTX 5090, private GPU-backed Wayland, 1360×960, whole-process-tree PSS in MiB, excluding compositor and GPU memory. Sampled after five seconds and again after opening Notes. The compact run used the process-local THP and glibc settings from `../transcript-lab/memory.py` (not the default). Example warm runs:

| Profile | Shell only | Dashboard | Both tabs | First tab increment |
| --- | ---: | ---: | ---: | ---: |
| Default | 158 | 497 | 514 | 339 |
| Compact | 153 | 483 | 507 | 331 |

The shell baseline already links CEF. A separate first run was 181 → 571 MiB. The runtime and executable were on tmpfs, so the shared-memory column includes mapped code. These are not estimates of production memory, peak usage or arbitrary websites. Both pages share one local file; unrelated sites may require additional renderer processes.

In a disposable variant reusing a scratch profile, the Notes storage counter advanced across two process launches. This verifies local storage only, not password saving, passkey persistence or cookie persistence. Real provider testing, live site compatibility, input and accessibility work and a secure agent interface remain open. Do not load untrusted pages in this probe.

### Memory tuning follow-up

Interleaved warm runs with fresh profiles on the same GPU and display, compact settings, original file dashboard, no debugger. Sampled at about 13 seconds; shell measurements bracketed the runs. Chromium sandbox, site isolation and DMA-BUF rendering stayed enabled. These options were tested in scratch, not added to the launcher.

| Configuration | Tree PSS (MiB) |
| --- | ---: |
| Shell only | 154.7, 154.5 |
| Compact baseline | 463.7, 462.9 |
| Skip warm spare renderer only | 456.1 |
| Low-end mode + V8 optimize-for-size only | 455.8 |
| All three options | 456.2, 455.9 |

The combined options (`--disable-features=SpareRendererForSitePerProcess --enable-low-end-device-mode --js-flags=--optimize-for-size`) saved about 7 MiB, not three independent savings. [Skipping the spare](https://github.com/chromium/chromium/blob/156.0.8078.100/content/public/common/content_features.cc#L1188-L1191) alone was comparable and may increase navigation latency. The first cold baseline was 538.4 MiB; comparing that with a warm tuned run would overstate the benefit. The mapped `libcef.so` share of PSS rose from 44.4 MiB in the linked shell to about 226 MiB with the page open. This is not all private heap memory. Stripping non-loaded debug sections would reduce disk size, not this working set.

With a loopback debugger attached to load the animated `../cdp-lab/src/page.html` fixture, the tuned tree measured 468.3 MiB idle and 476.0 MiB moving. Chart motion was confirmed in compositor captures. Four-second moving CPU samples were 5.75% baseline and 6.5% tuned (one logical core = 100%); no claim of CPU improvement or equal presentation rates. A separate tuned trial measured 468.8 MiB both before and after a simulated Chromium memory-pressure notification. After a quarter change it used 472.0 MiB, then 425.9 MiB seven seconds after closing the page while leaving the shell and CEF initialized. That is not full runtime shutdown. A separately launched browser helper could make the cost temporary; this would require testing cross-process GPU transfer, profile lifecycle and prompt ownership.
