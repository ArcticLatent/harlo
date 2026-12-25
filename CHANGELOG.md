# Changelog

What's new in each Harlo release, newest first. `packaging/release.sh`
releases the version at the top: each section starts with `## <version>`,
and its text becomes the release's notes.

## 2.3.8

- New: agents can use the other apps on your desktop. Turn it on in
  Settings → Desktop control. They read an app's window, press its buttons
  and fill in its fields. On X11, KDE Plasma, Hyprland, Sway and Umbriel
  they also see the window and use the mouse and keys in it. The chat asks
  about each app, Stop ends it, and password fields stay out of it. GNOME
  and niri don't say enough about where windows are for the mouse and keys.
- New: a hidden desktop, also in Settings → Desktop control. An agent opens
  the app it's working on there and tries it, while your screen, mouse and
  keyboard stay yours.
- Work costs less. On one measured task, GPT 6.2 Sol went from $0.93 to
  about $0.20, and Claude sessions open with 30% less text.
- Keys and passwords in files and command output stay out of what models
  see, while the work goes on as before. Settings → Agents → Hide secrets
  turns that off.
- Settings → Agents → Spending limit: a session asks you before it costs
  more than the amount you set. It's off until you turn it on.
- Sessions can run Unattended, without asking for approvals. Schedules
  start from recipes and link each run's result. A Telegram bot, set up in
  Settings → Messaging, can chat with Harlo and tell you how scheduled runs
  went.
- A reply that breaks off is asked for again instead of ending the turn. A
  long command output keeps the lines around its failures.
- An unsent message comes back after a restart, and so do line comments
  and commit messages. An approval shows all of a long command.
- Agents keep closer to what you allowed: subagents follow the rules of the
  session that started them, and a project can't undo something you denied.
  Agents get no picture of a page with a password or card field in it, also
  when another site's frame holds the field.
- Phones that dropped off the network get their notifications, and several
  photos can go with one message.
- Line breaks in answers show as written, answers line up with the message
  box, and the scroll bar keeps one size.

After updating, press Settings → General → Restart server once no agent is
working: most of this comes with the new server.

## 2.3.7

- New on the Mac: the browser beside the chat. Turn it on in Settings →
  Browser, and Harlo downloads Chromium (105 MB). It has tabs, sign-ins,
  downloads, zoom and find, and the Mac's own keys work in its pages. Point
  at something on a page and say what should change, and the agent gets it
  with a picture. A second switch lets agents use the browser, on the sites
  you allow.
- On a Mac, answers with Chinese, Japanese or some bold words are drawn and
  selected like the rest. Such a paragraph used to fall back to plain text.
- Pages in the browser scroll evenly with a touchpad's small movements, on
  Linux too.
- On a Mac this version also brings everything in 2.3.6, which came out for
  Linux only: the calmer chat, selecting text across answers, memory in
  Markdown files, and phone notifications with phone access alone.

After updating a Mac, press Settings → General → Restart server once no
agent is working: phone notifications and memory come with the new server.

## 2.3.6

- The chat is calmer to read. What an agent did shows as one box under its
  answer, with the files it changed or what it ran, and opens to the steps,
  thoughts and commands. Pictures and videos it made stay in the chat, and
  a failed run says why once.
- Text can be selected across paragraphs, tables, code and several answers,
  with a highlight that stands out in every theme. The marks beside the
  chat turn through your earlier questions while the pointer rests on them.
- New on Linux: a browser beside the chat, off until you turn it on in
  Settings → Browser, which downloads Chromium. It has tabs, sign-ins,
  downloads, zoom and find. Point at something on a page and say what
  should change, and the agent gets it with a picture. A second switch lets
  agents use the browser, on the sites you allow.
- Notifications, the lock screen and the widget of the iPhone app work with
  phone access alone. They used to need "Reach Harlo from anywhere" as
  well, and nothing said so.
- Memory is kept in Markdown files you can read and edit: long-term notes,
  a profile and a daily journal for each agent, with a panel beside the
  chat and a switch for each project. Notes you already have move over the
  first time the new server starts.
- Files open at their first line, and stay where you were reading when they
  change on disk. Unsaved edits are asked about before you leave a file.
- Large files colour faster while you edit them, a long answer no longer
  freezes the window, and a turn goes on when its sign-in is renewed.
- Phones no longer pick an avatar; they take the desktop's new look with
  the next version of the iPhone app.
- The package for Arch is the .pkg.tar.zst in each release; the AUR recipes
  are gone.

After updating, press Settings → General → Restart server once no agent is
working: phone notifications and memory come with the new server.

## 2.3.5

- Videos decoded on the processor keep their colours on NVIDIA cards. With
  GStreamer 1.28 such a video could show as one flat green picture.
- A file's outline, which agents read to find their way in a long file,
  lists what the file imports on one line, and each declaration's lines
  start at the comments above it.
- `subagent_model` in `harlo.jsonc` names the model subagents run on when
  neither the task nor the agent names one. A model that costs more than
  the session's is left aside, and without the key subagents use the
  session's model as before.
- Settings → Agent behavior → Experimental has a new switch, Progress
  notes: Claude Opus and Sonnet 5.5, Fable 5 and later, reached with an
  Anthropic API key, show short notes between tool calls instead of
  thought summaries. It's off by default.

## 2.3.4

- Opening and closing the sidebar, a panel or the terminal quickly no
  longer stutters on Wayland. The window's title bar was drawn again with
  every frame of a slide, which stalled it.

## 2.3.3

- Harlo finds Claude Code when it's installed in the home folder, such as
  `~/.local/bin`, also when Harlo was opened from the desktop's launcher,
  whose `PATH` can leave that folder out. It used to say "Not installed".
- On Linux, the server Harlo starts takes the `PATH` of your login shell,
  so the commands agents run find the programs a terminal finds.
- The Usage button shows a ChatGPT plan, with the way to its usage page,
  and opens the limits page when there's nothing to show. It used to open
  whichever Providers page was open last.
- The sidebar, the panels and the terminal start sliding at once when
  toggled, and a terminal or a diff beside them is laid out once the slide
  ends instead of with every frame.

## 2.3.2

- Settings → Local models shows the whole name of an engine that doesn't
  suit the computer, with the reason on its own line under it. The reason
  used to squeeze the name to a letter or two.

## 2.3.1

- A new look for the window. The side rails are gone: open sessions, files
  and terminals are tabs along the top, the panels (Context, Todos,
  Subagents, Changes, Files, Notes, Side questions) sit in a row under
  them, and a bar at the bottom holds Settings, Usage, Phone, Shortcuts
  and Stats. When the tabs don't all fit, a button lists every open tab,
  with a filter.
- Harlo Dark and Harlo Light are the new default themes, drawn for this
  look. A Harlo still on the earlier defaults moves to them once; a theme
  you chose stays.
- The row over the message box shows the session's totals: tokens in and
  out, tokens read from the provider's cache, the cache-hit rate and how
  fast the model writes. The context bar at its right still sets when the
  session is summarized.
- Settings is regrouped, with pages of their own for the theme library,
  each notification, quiet hours, shortcuts, Git hosting and saved
  approvals, each with a way back at the top.
- Connecting a provider is one short list, a directory of the rest, and a
  page with one way to sign in. The first-start guide is three steps:
  Providers, Git and Theme.
- While the agent works, the message box says Queue, with Stop beside it,
  and a queued message can be sent at once with Steer now. Each answer
  names the model that wrote it.
- Projects and sessions have right-click menus, and projects can be
  dragged into the order you want.
- The context bar counted reasoning tokens twice, so it read too full with
  models that reason. It counts them once.
- The avatar picker is gone from the window.

## 2.3.0

- Settings → Plugins starts with Harlo Official Plugins. ComfyUI is listed
  there from the first start, off: its switch fetches it to the server and
  opens its page to allow what it asks, and turns it off again, keeping its
  settings.
- When a new Harlo is out, a card in the window's bottom right says so,
  with What's new and Update. It follows the update through downloading
  and installing to Restart, and Not now keeps it away until a newer
  release.
- Settings → Appearance gains Your own themes: Import… a theme made with
  the theme builder on harlo.run, or a family of Zed themes, and Export…
  the theme showing.
- Code and terminal colours that Harlo makes for a theme that leaves them
  out follow its text colours as adjusted, so they read wherever those do.

## 2.2.0

- Plugins can draw what you see: a panel of their own beside sessions, and
  a view under their tools' calls, made of rows, badges, lists, progress
  bars, buttons, pictures and videos. Settings → Plugins is a page of its
  own, with a plugin's setup, its permissions and whether the programs it
  needs are installed.
- Videos play in the window, with play, pause, seeking and sound, decoded
  on the graphics card when it can and on the processor when it can't.
- An approval card for a plugin's tool says what the call would do in the
  plugin's words: a model download names the file, the folder it goes
  into, its size and where it comes from, each whole value a click from
  the clipboard. Allow for this script lets the rest of that script's
  calls of the tool run, and denied calls stay denied. The rule that asked
  is said in plain words.
- A plugin can bring rules a setting of its own turns on, such as the
  ComfyUI plugin's "Ask before each model download".
- A declined script's row names the call that was declined.
- New installs start on Kanagawa Dragon and GitHub Light. A theme you
  chose stays.
- The web search question offers "Allow web search" and "Not now".
- The iPhone app shows plugin panels and call views, and plays their
  videos.

## 2.1.0

- Every control works from the keyboard. F6 and Shift+F6 go round the parts
  of the window, Tab moves inside one, and the arrow keys move along a
  list, the tabs or a row of choices. What has the keyboard shows an
  outline, and Settings → Shortcuts lists the keys.
- A new look: Inter and JetBrains Mono, text a size larger, sixteen avatars,
  new Harlo Dark and Harlo Light, and file icons in the colours of the
  theme.
- The 40 themes are written in Harlo's own format, each colour chosen
  rather than derived, under the names they had. A theme file of your own
  can be in that format or the Zed editor's.
- Claude Agent sessions use Harlo's todo list, subagents, skills, schedules,
  MCP servers, background commands and notes, follow Harlo's rules, and
  show their questions as a card. Steering, the queue, Undo, pictures and
  /compact work in them.
- Local models run on six engines that Harlo's server owns, and Settings →
  Server installs and updates Harlo's server on another computer.
- Ctrl+K finds a session, a page of Settings or something to do by a few
  letters of its name.
- A ring on the left rail shows how much of your provider's limits is used.
- Memory: notes that fit the task are on by default, Harlo suggests notes
  the agent didn't keep, a note can be a standing convention, and a search
  of earlier sessions puts the best matches first.
- A goal keeps a checkpoint each time its reviewer has looked and resumes
  from it.
- MCP: a failed server is tried again at your next message, agents read
  resources, and the @ menu offers them.
- Conversations: a failed call is one line that says why, wide tables keep
  their columns, a change of model is marked, long session and tab names
  are cut in the middle, and the right rail counts todos and changed
  files.
- Settings → Experimental turns the todo list, file outlines, session tools
  in scripts and cached instructions on or off.
- A web search goes to another service while the one you chose is at its
  limit, and a turn is tried again when the model's server is overloaded.
- The tray icon can be white or black.
- Fixed: opening Harlo with no server running started two; a command run
  with ! could be missing until the session was reopened; tabs past the
  strip's width were out of reach; the default model could be one that
  can't hold a conversation; with the relay off, the iPhone's lock screen
  kept saying "Working" after the answer came (with the next iPhone app).

## 2.0.0

Harlo is rebuilt from the ground up: a native Rust app drawn with Slint, on
Harlo's own agent server. Your old sessions stay on disk. If you used
OpenCode, its setup is copied to `~/.config/harlo` on the first start, and
Settings → Server imports its sessions.

- Harlo's server runs your agents in the background, so sessions, schedules
  and phone access keep going while the window is closed. It talks to
  Anthropic, OpenAI (an API key, or your ChatGPT plan), OpenRouter,
  OpenCode Go, Vercel's AI Gateway, Cohere and any OpenAI-compatible
  server, local ones included.
- Settings → Providers puts the popular providers up front, checks keys as
  you add them, and signs in to OpenRouter and ChatGPT in the browser.
- Settings → Local models installs Ollama or llama.cpp, runs their servers
  and gets models that fit your computer.
- The chat: your prompts, each agent's turn, real lists and tables, code
  coloured by language, pictures with a viewer, and jumps between earlier
  prompts. Long conversations are summarized as they grow.
- Agents read and edit files, run commands and background jobs, search the
  web, use MCP servers (OAuth sign-ins included), skills and commands, run
  subagents, and carry notes from one session to the next.
- Plugins: a git repository adds skills, commands, agents, MCP servers and
  tools written in JavaScript. Settings → Extensions → Plugins adds one by
  its address or from the published list; what would act for you waits for
  your yes. docs/plugins.md has how to write one.
- Approvals with permission modes, saved approvals, and questions the agent
  asks. The commands an agent runs are confined to the project by the kernel
  and can't read your SSH keys, your sign-ins or Harlo's own files.
- Undo a turn, one file at a time; fork, move, archive, export and import
  sessions; side questions with /btw, goals with /goal, and shell commands
  with !.
- The Changes panel shows only the lines that changed, takes comments on
  diff lines, and commits (✦ writes the message); Settings → Git signs in
  to GitHub, GitLab and Forgejo.
- A terminal, an editor with Ctrl+S, notes, schedules that send prompts or
  run commands, dictation, desktop notifications with a sound each, a tray
  icon, start at login, and a setup guide on the first start.
- Themes are Base16 colour schemes, light and dark, with contrast, fonts,
  text sizes, chat width and motion in Settings → Appearance.
- The iPhone app follows Harlo's server: it takes the desktop's theme and
  avatar, shows changes, diffs, files and branches, undoes turns, edits and
  resends messages, manages the queue, approval modes and pins, and follows
  a run in a Live Activity.
- Harlo follows a Harlo server on another computer over SSH.
- Harlo updates itself from a package or an AppImage, as before.

## 1.1.1

- For the iPhone app's next version: its plan limits (on this computer and
  each of your machines), Stop and continue at a used-up limit, and
  notifications when a limit is used up and when it resets. An older app
  gets nothing it doesn't know.
- A message sent from the iPhone starts a stopped model server first, as one
  sent here does; if the server doesn't start, the phone says why.
- A session started from the iPhone uses the project's own model (Settings →
  Projects) when you don't pick one.

## 1.1.0

- Run models yourself: Settings → Model servers sets up llama.cpp, Ollama,
  vLLM, Strata, Basalt or NInfer for your graphics card, downloads a model
  that fits (checked against its checksum), starts it and adds it to pi, Oh
  My Pi, OpenCode and Hermes. A stopped server starts before your message,
  and harlo updates the engines.
- On your other machines too: set up a model server on a machine you reach
  over SSH (a GPU box, a NAS), with its own engines, agents and updates. Its
  agents can use this computer's servers, and this computer's agents can
  use its, through the SSH connection. Works on x86-64 and ARM machines.
- Specs and a shared plan, on per project: every agent can find, read and
  write the project's SPEC.md files, and work through a plan whose steps
  are committed one by one and reviewed by another agent.
- Extensions for pi (Settings → Extensions): permissions, questions, a to-do
  list, subagents and web access, off until you turn them on, shown in
  harlo's own approval cards and docks.
- Plan limits as they change, a line above the composer from 90%,
  notifications when a limit is used up and when it resets (with harlo's own
  sounds), and Stop and continue at the reset. Each machine has its own
  meter, and Settings → Plan limits lists every machine.
- The context bar marks where each agent compacts, and says how many tokens
  are left near the end.
- Mermaid diagrams are drawn in the chat.
- Sessions on other machines work like local ones: sign in to any agent
  there from harlo, pick that machine's models, use pi's extensions, stats,
  specs and plans, worktrees, attachments, hand off and committees, and
  sessions outside a project. A remote session opens from a local copy that
  only fetches what's new. Quitting harlo closes its connections, and a
  machine stays disconnected until you connect it.
- Add a project with its folder, agent and model in one window; remove a
  project with or without its sessions. Finished worktree sessions go on a
  Settled shelf.
- A session keeps its permission mode and thinking level. Messages sent
  while pi, OpenCode or Hermes works are queued with Remove and Send now.
  Paste images or files to attach them. Long sessions open at once and
  scroll smoothly.
- Hermes signs in from harlo (a link and code, or an API key). The terminal
  opens links and copies with Ctrl+Shift+C; Copy buttons work again in the
  sign-in window. Mini chat stays on top on KDE Wayland.

## 1.0.3

- Hermes Agent: start Hermes sessions like the other agents, with
  approvals, models, edit and resend, search, remote hosts, its MCP
  servers in Settings → MCP, and update notices. harlo talks to it over
  the Agent Client Protocol (`hermes acp`).
- The phone button in the left rail pauses and resumes notifications to
  your phone once it's paired (right-click to pair another). The pairing
  stays.
- Closing the window keeps harlo running in the tray (Settings → General);
  Ctrl+Q quits.
- Settings → About Harlo: your version, how harlo was installed, and links
  to the changelog, website and source.
- The thinking menu says so when a model has no levels, instead of opening
  empty.

## 1.0.2

- Model lists put the models you run yourself (on this computer or your
  local network) last, under Local.
- OpenCode sessions can be deleted again: right-click → Delete…. Moving
  them to the trash failed, because OpenCode keeps sessions in its database.
- The plan meter follows OpenCode sessions too, and a provider's logo in it
  is the same size as Claude's.
- Settings → General → Check for updates has Check now, and harlo checks
  every 6 hours instead of 12.
- The update notice says what's new since your version, with Read more for
  the full changelog.

## 1.0.1

- OpenCode: denying a permission ends the run. Before, the session stayed
  on "Working…" on the desktop and the iPhone.
- Archiving a session you have open (on the desktop or from the iPhone)
  now takes it out of the list. A session still working or waiting on you
  stays until it's done.

## 1.0.0

The first release of harlo: a native Linux app for coding agents, written in
Rust and Qt.

### Agents

- Claude Code, OpenCode, pi and Oh My Pi in one chat, with your existing
  sessions in the sidebar and each agent's own login and settings.
- Approvals and questions, plan mode, the permissions shield, model choice,
  attachments, queued and steering messages.
- Oh My Pi's goals, todos and subagents.
- Sessions on your other machines over SSH, with their files, terminal and
  changes.

### Changes and git

- Every file an agent touched, side-by-side diffs, review comments sent back
  to the agent, and undo for any turn, across a folder of repositories too.
- Commit, push, branches and stashes; worktrees for sessions side by side,
  and one task run by several agents in parallel.
- Pull requests and CI checks on GitHub, GitLab and Forgejo (your own server
  too); failed checks go back to the agent.

### And

- An iPhone app: follow sessions, answer from notifications, Live Activities,
  start sessions on any of your machines, end-to-end encrypted.
- Dictation recognised on your computer, a terminal, files and an editor,
  templates, scheduled prompts, MCP servers, spending limits, an action log,
  quiet hours, export as Markdown, and 31 themes.
- Packages for Ubuntu and Debian, Fedora and openSUSE, Arch, and an AppImage;
  harlo updates itself, checking each update's signature.
