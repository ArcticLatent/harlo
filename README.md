<p align="center">
  <a href="https://harlo.run">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="site/assets/banner.webp">
      <img src="site/assets/banner-light.webp" alt="Harlo" width="820">
    </picture>
  </a>
</p>

<p align="center"><b>Your coding agents, at home on Linux and macOS.</b><br>
A truly native workspace. Choose your models, review every change,<br>
and keep agents working across your machines, with an iPhone app to follow and answer them.<br>
No Electron. No account required. Free and open source.</p>

<p align="center">
  <a href="https://harlo.run/download"><b>Download</b></a> ·
  <a href="https://harlo.run">Website</a> ·
  <a href="https://harlo.run/docs">Docs</a> ·
  <a href="#on-your-iphone">iPhone app</a> ·
  <a href="https://harlo.run/support">Support</a> ·
  <a href="CONTRIBUTING.md">Contribute</a>
</p>

<p align="center">
  <a href="https://github.com/ArcticLatent/harlo/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/ArcticLatent/harlo?style=flat-square&color=c6a0f6&label=release"></a>
  <img alt="Rust and Slint" src="https://img.shields.io/badge/Rust%20%2B%20Slint-native-8aadf4?style=flat-square">
  <img alt="Linux" src="https://img.shields.io/badge/Linux-x86--64-8aadf4?style=flat-square&logo=linux&logoColor=white">
  <img alt="macOS" src="https://img.shields.io/badge/macOS-Apple%20silicon-8aadf4?style=flat-square&logo=apple&logoColor=white">
  <a href="LICENSE"><img alt="MIT license" src="https://img.shields.io/badge/license-MIT-c6a0f6?style=flat-square"></a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/readme/hero.webp">
    <img src="docs/readme/hero-light.webp" width="900" alt="Harlo with a session that fixed a login redirect: the agent's answer in the middle, its two changed files in the Changes panel, and the other sessions in the sidebar, one still working and one waiting for a yes.">
  </picture>
</p>

<p align="center"><b>0.3 s</b> from launch to a full window · <b>0.2%</b> of one core while idle · <b>Rust + Slint</b>, no bundled web runtime</p>

## Why Harlo

Many agent apps are a web page in an Electron window. Harlo is a desktop app:

- **All Rust.** The window, the agent server and its engine are compiled Rust. Streams, transcripts, diffs, git and search never wait on a browser engine.
- **Drawn by your GPU.** The interface is drawn by [Slint](https://slint.dev) with Skia, with a software renderer to fall back on. There's no HTML, no JavaScript framework and no bundled Chromium: only the browser panel uses one, which Harlo downloads if you turn it on.
- **Agents in the background.** Harlo's own server runs your sessions, so they, their schedules and the phone keep going while the window is closed.
- **At home on Linux:** Wayland and X11, your desktop's notifications, a tray icon in colour or in one colour to match your panel, start at login, and packages for your distribution.
- **At home on a Mac:** the menu bar, the Dock, ⌘ shortcuts, the system's notifications, start at login, and an app signed and notarized by Apple.

## Everything in one window

The parts of the work you would otherwise leave the app for.

### Diffs and Git

<img align="right" width="210" src="site/assets/art-review.webp" alt="">

**See every change before you keep it.** Each edit shows as a diff, file by file, with only the lines that changed. Comment on a line to send it back, undo a whole turn or one file of it, then commit and push from the same panel (✦ writes the commit message). Settings → Git signs in to GitHub, GitLab and Forgejo. [How review works](https://harlo.run/docs#changes)

<br clear="right">

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/readme/diff.webp">
    <img src="docs/readme/diff-light.webp" width="860" alt="The Changes panel, maximized: the session's files on the left, and one file's changed lines on the right.">
  </picture>
</p>

### Approvals

<img align="right" width="210" src="site/assets/art-approvals.webp" alt="">

**Agents ask before they act.** The card shows the command or the edit, and you allow it once, always, or deny it with a reason. Permission modes and saved approvals decide how often you are asked; for work you trust, **Unattended** doesn't ask at all, and what you've denied stays denied. A sandbox confines the commands agents run: they can change the project and temporary folders, and can't read your SSH keys, your sign-ins or Harlo's own files. [Approvals and the sandbox](https://harlo.run/docs#approvals)

<br clear="right">

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/readme/approval.webp">
    <img src="docs/readme/approval-light.webp" width="860" alt="A session where the agent found a bug and now asks to run a command: Allow once, Always allow or Deny.">
  </picture>
</p>

### Models

<img align="right" width="210" src="site/assets/art-models.webp" alt="">

**Your models, cloud or local.** Connect the providers and plans you already have: Anthropic, OpenAI with an API key or your ChatGPT plan, a Claude plan through Claude Code, OpenRouter, OpenCode Go, Vercel's AI Gateway, Cohere and any OpenAI-compatible server. Or run open models on your own graphics card: Settings → Local models installs the engine that suits your computer (Ollama, llama.cpp, vLLM, Strata, Basalt or NInfer), lists the models that fit, the most capable first, gets them and runs their servers. [Models and providers](https://harlo.run/docs#models)

<br clear="right">

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/readme/models.webp">
    <img src="docs/readme/models-light.webp" width="860" alt="Settings, Local models: the open models that fit this computer, the most capable first, each with its size and a Get button.">
  </picture>
</p>

### Memory

<img align="right" width="210" src="site/assets/art-memory.webp" alt="">

**It remembers what you decided.** Turn memory on to let agents save decisions directly. Each agent has a Markdown profile, long-term notes and a daily journal. Read and edit those files in the Memory panel beside the chat or in Settings, choose what applies to one project or all of them, and see what the model received in Context. You can exclude individual projects. Earlier session search works even with memory off. [How memory works](https://harlo.run/docs#memory)

<br clear="right">

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/readme/memory.webp">
    <img src="docs/readme/memory-light.webp" width="860" alt="Settings, Memory: the notes kept for this project, each with the session it came from and an Edit button; one is marked a standing convention.">
  </picture>
</p>

### On your iPhone

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/readme/iphone-dashboard.webp">
  <img align="right" width="230" src="docs/readme/iphone-dashboard-light.webp" alt="The iPhone app's sessions by project: one running, two that need your approval, and finished ones.">
</picture>

**Take Harlo with you.** Follow your sessions live and answer questions and approvals, even from a notification. Watch a run in a Live Activity. Look through changes, diffs, files and branches, undo turns, edit and resend messages, and manage the queue, approval modes and pins. The app takes your desktop's theme.

Between the phone and your computer everything is end-to-end encrypted: on your Wi-Fi, or through Harlo's relay, which can't read what it passes on. Get it from the [App Store](https://apps.apple.com/app/harlo-coding-agents/id6822811546), then open Settings → Phone on your computer and scan the code. [The iPhone app](https://harlo.run/docs#iphone)

<br clear="right">

## And the rest

| | |
|---|---|
| **Agents that do the work** | They read and edit files, run commands and background jobs, search the web, use MCP servers (OAuth sign-ins included), skills, commands and plugins, and run subagents. |
| **A native chat** | Your prompts and each agent's turn, real lists and tables, code coloured by language, pictures with a viewer, and jumps between earlier prompts. Long conversations are summarized as they grow. |
| **A browser beside the chat** | Look at the page you're building while the agent changes it. Point at something, say what should change, and the agent gets it with a picture. If you want, agents use the browser too, on the sites you allow. Off until you turn it on in Settings → Browser; on a Mac it needs Harlo 2.3.7 or later. [The browser](https://harlo.run/docs#browser) |
| **Other apps on your desktop** | Agents can read other apps' windows, press their buttons and fill in their fields, for the apps you allow; password fields stay closed to them. Off until you turn it on in Settings → Desktop control; on Linux so far. [Desktop control](https://harlo.run/docs#desktop-control) |
| **Sessions your way** | Fork, move, archive, export and import sessions; side questions with `/btw`, goals with `/goal`, shell commands with `!`, and questions the agent asks you. |
| **Your other machines** | Harlo follows a Harlo server on another computer over SSH: a GPU box, a build server, a NAS. Settings → Local models then sets up that computer's models. |
| **And** | A terminal, an editor, notes, schedules that send prompts or run commands, with a word in Telegram when one is done if you connect a bot, dictation recognised on your computer, and desktop notifications with a sound each. |
| **Yours to shape** | Harlo's own dark and light themes or one of 38 more on palettes you know (Catppuccin, Gruvbox, Tokyo Night, Nord and others), your own themes from the [theme builder](https://harlo.run/theme-builder), contrast, fonts, text sizes, chat width and motion of your choosing. |

## Install

Download the file for your system from [harlo.run/download](https://harlo.run/download) or the [latest release](https://github.com/ArcticLatent/harlo/releases/latest):

| Your system | File | Install |
|---|---|---|
| Ubuntu 22.04+, Debian 12+, Mint, Pop!_OS | `harlo_<version>-1_amd64.deb` | `sudo apt install ./harlo_*_amd64.deb` |
| Fedora, openSUSE | `harlo-<version>-1.x86_64.rpm` | `sudo dnf install ./harlo-*.rpm` · `sudo zypper install ./harlo-*.rpm` |
| Arch, Manjaro, EndeavourOS, CachyOS | `harlo-<version>-1-x86_64.pkg.tar.zst` | `sudo pacman -U ./harlo-*.pkg.tar.zst` |
| Any other distribution | `harlo-<version>-x86_64.AppImage` | `chmod +x harlo-*.AppImage`, then run it |
| macOS 15 or later, Apple silicon | `Harlo-<version>-arm64.dmg` | Open it and drag Harlo to Applications |

On a Mac, use [harlo.run/download](https://harlo.run/download): it always has the newest Mac version, which can come out a little later than the Linux one.

On Linux, Harlo needs glibc 2.35 or newer and an x86-64 CPU with AVX2. Everywhere it needs git. It updates itself: a card in the window's corner offers a new version, and Settings → General → Updates has the rest. Each release lists its files' SHA-256 sums in `SHA256SUMS`.

On first start, Harlo's setup guide walks through its server, your models, Git and the theme (`harlo --setup` opens it again).

## Build from source

Needs Rust 1.92 or newer, cmake and clang (for the bundled whisper.cpp), and the headers for ALSA, fontconfig and FreeType (`libasound2-dev libfontconfig1-dev libfreetype6-dev` on Debian and Ubuntu). On a Mac, [docs/working-on-a-mac.md](docs/working-on-a-mac.md) lists what it needs.

```sh
cargo build --release -p harlo -p harlo-server   # harlo starts the harlo-server beside it
target/release/harlo
cargo test --workspace
```

A Harlo built from source doesn't update itself, and its server runs only on systems as new as the one it was built on: `tools/portable-server.sh` builds one for older systems beside it (in the release's Ubuntu 22.04 environment, with Podman), which **Install Harlo's server there** then sends to your other computers. The release packages are built by `packaging/linux/bundle.sh`, and the Mac app by `packaging/macos/bundle.sh`; see [docs/releasing.md](docs/releasing.md).

<details>
<summary><b>Using Harlo: a quick tour</b></summary>

- **Sessions.** The sidebar lists your sessions by project. **+ Project** adds a folder; Ctrl+N starts a session. Each session opens in a tab (Ctrl+Tab and Ctrl+Shift+Tab move between them). Ctrl+K finds a session, a page of Settings or something to do by a few letters of its name.
- **The composer.** Enter sends, Shift+Enter adds a line, `/` lists commands and skills, `@` mentions files and MCP resources, and Tab picks the next agent. While the agent works, Enter queues a message and Ctrl+Enter steers it. Ctrl+V pastes a picture; Ctrl+Shift+D dictates. Under it: the permissions shield, the agent, the model and its effort.
- **Approvals.** Alt+A allows the action once, Alt+D denies it; a denial can say what to do instead.
- **Panels.** Context, Todos, Subagents, Changes, Files, Notes, Memory, Side questions and, once it's turned on, Browser open from the row over the chat; a panel can fill the window, and Esc puts it back. The terminal opens from the bottom right. Ctrl+, opens Settings, which finds a setting by its name and lists every key under Shortcuts. A button at the bottom left shows how much of your provider's limits is gone, where the provider tells: a Claude plan's 5-hour session and week, an OpenRouter key's limit and budget, a DeepSeek balance.
- **On a Mac,** ⌘ mostly takes the place of Ctrl in these keys.
- **The server.** Harlo starts its server in the background on this computer. `harlo-server service start` starts it without the window; `harlo --server <url>` follows one elsewhere, with its password in `HARLO_SERVER_PASSWORD`. Settings → Server adds servers on your other computers over SSH (each needs `harlo-server` in its `~/.local/bin` or on its `PATH`, where Harlo starts it; a computer of the same kind without one gets this computer's with **Install Harlo's server there**, and **Update Harlo's server there** replaces one Harlo installed with this computer's newer one and restarts it) and imports sessions from OpenCode; the menu at the top of the sidebar switches between servers.

</details>

## Configuration

Settings covers most of it. Underneath, the server reads `~/.config/harlo/harlo.jsonc` (or `harlo.json`): the providers and their models, the default `model`, permission rules, `instructions`, `skills`, `commands`, `agents`, `mcp.servers` and `websearch`. A project adds its own `harlo.jsonc`, or one in its `.harlo/` folder, and the nearer file wins. Changes apply as soon as the file is saved. `"sandbox": false` lets agents' commands run unconfined; `"experimental": { "todo": true }` gives agents a todo list to keep, shown in the Todos panel.

The first time the server starts, it looks for an earlier OpenCode setup. If there is one, it copies `~/.config/opencode/opencode.json`, `AGENTS.md`, commands, agents and skills into `~/.config/harlo`, once, and leaves the original untouched. Sessions made on OpenCode come over from Settings → Server.

- **Instructions.** A session reads `~/.config/harlo/AGENTS.md` (or `~/.claude/CLAUDE.md`), then each `AGENTS.md` from its folder up to the project's root; in a folder without an `AGENTS.md`, its `CLAUDE.md`. `HARLO_DISABLE_PROJECT_CONFIG=1` skips the project's files; `HARLO_DISABLE_CLAUDE_MD=1` skips every `CLAUDE.md`.
- **Commands.** Markdown files in `~/.config/harlo/commands/` and a project's `.harlo/commands/`. `/name` runs one; its front matter sets the description, agent and model.
- **Agents.** Markdown files in the `agents/` folders beside them: the front matter holds the agent's settings, the body its instructions.

### Plugins

A plugin is a git repository that brings skills, commands, agents, MCP servers and tools of its own. Settings → Plugins adds one by its address, or from the list of those people have published. Harlo fetches a plugin only when you add or update it, and what would act for you (programs it starts, its code, what its code may reach) waits for your yes. [docs/plugins.md](docs/plugins.md) has how to write one, with a starter to copy.

### Skills

A skill is a folder with a `SKILL.md`: instructions the agent loads when a task calls for them. Harlo finds them in `.claude/skills/`, `.agents/skills/` and `.harlo/skills/`, in your home folder and in the project's folders, and in `~/.config/harlo/skills/`. `/` lists them, to attach one to a prompt; `disable-model-invocation: true` in a skill's front matter leaves it to you.

## Running your own relay

`harlo-relay` (`crates/harlo-relay`) lets phones reach Harlo from anywhere and sends the iPhone app's notifications. It forwards end-to-end encrypted messages it can't read and stores nothing. Harlo uses Harlo's relay (`relay.harlo.run`) unless `HARLO_RELAY=https://…` names another where Harlo and its server start.

```sh
cargo build --release -p harlo-relay
target/release/harlo-relay --listen 127.0.0.1:8080 --trust-forwarded
# or: docker build -f crates/harlo-relay/Dockerfile -t harlo-relay . && docker run -p 8080:8080 harlo-relay
```

It speaks plain HTTP: put it behind something that adds HTTPS (Caddy, a Cloudflare Tunnel, Tailscale Funnel). Use `--trust-forwarded` only when that proxy is the only way in. It limits connections per address (`--per-ip`) and the number of Harlos (`--max-hosts`). For notifications it needs an APNs key of the app's team (`--apns-key AuthKey_<Key ID>.p8 --apns-key-id <Key ID> --apns-team <Team ID>`); without one it relays everything else.

## Layout

| Crate | Role |
|---|---|
| `crates/harlo` | The desktop app: the Slint interface and the window's state |
| `crates/harlo-server` | Harlo's background server: runs sessions on the engine and serves them over HTTP and server-sent events |
| `crates/harlo-engine` | The agent loop: sends a session's history to a model, runs the tools it calls, and goes on until it answers |
| `crates/harlo-client` | The client for the server's API |
| `crates/harlo-core` | Themes, projects, sessions, git, local models, dictation, phone pairing and updates, with no UI code |
| `crates/harlo-git` | Reading a repository with git, without starting programs the repository names |
| `crates/harlo-browser`, `crates/harlo-browser-wire`, `crates/harlo-browser-read`, `browser-helper/` | The browser panel: Chromium in a process of its own, what the window and it say to each other, and how a page reads to an agent |
| `crates/harlo-relay`, `crates/harlo-apns` | The relay, and Apple's push service for it |
| `crates/harlo-update-signing`, `crates/harlo-manifest-signer` | The signature on Harlo's update manifest, and the release tool that signs it |
| `packaging/` | The Linux packages, the Mac app and the release scripts |
| `ios/` | The iPhone app (SwiftUI), its widgets and HarloKit, its client library |
| `site/` | [harlo.run](https://harlo.run) |

## Contributing

Harlo is open source and made by one person, so contributions are very welcome: bug reports, ideas, fixes, features, and packaging for more distributions.

- **Found a bug or have an idea?** [Open an issue](https://github.com/ArcticLatent/harlo/issues/new/choose).
- **Want to build something?** Read [CONTRIBUTING.md](CONTRIBUTING.md), then comment on an issue or open one to say what you plan.
- **Security problems:** please report privately, see [SECURITY.md](SECURITY.md).

## License

MIT, see [LICENSE](LICENSE). Bundled themes, icons, fonts and other work by others keep their own licenses: see [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
