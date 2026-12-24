# Plugins

A plugin is a git repository that adds to what Harlo's agents have: skills, commands, agents, MCP servers, and code of its own. You add one in Settings → Plugins by its address. It is added to Harlo's server, so every session, window and phone on that server gets it.

- [Using plugins](#using-plugins)
- [Writing one](#writing-one)
- [plugin.json](#pluginjson)
- [Settings](#settings)
- [MCP servers](#mcp-servers)
- [What it needs, and setting it up](#what-it-needs-and-setting-it-up)
- [plugin.js](#pluginjs)
- [What it costs](#what-it-costs)
- [Publishing](#publishing)

## Using plugins

**Adding.** Type an `https://` address of a git repository (or a folder on the server's computer) into the Plugin field and press Add. Harlo fetches that one commit and keeps it. It never fetches or updates on its own: a plugin changes only when you press Update on its page.

**What waits for your yes.** A plugin's skills, command templates and agents are text, and are used as soon as it's added. Anything that would act for you waits until you allow it on the plugin's page:

- MCP servers it starts, with the command each runs;
- programs it runs to read their version, and its setup tasks, with the programs each runs;
- shell lines in its commands;
- rules that let its agents act without asking;
- its code, and each thing the code may reach: every network host, the session's tools, its own MCP servers' tools, running when a turn ends.

Nothing of the plugin is used until you allow these. An update that asks for something new waits again; one that doesn't stays in use.

**Yours win.** Your own skills, commands, agents and MCP servers win over a plugin's of the same name.

**Official plugins.** "Harlo Official Plugins", at the top of Settings → Plugins, lists the plugins Harlo's makers publish and keep, ComfyUI for now. Each is off until you turn its switch on: that fetches it to the server, and its page shows what it asks for, waiting for your yes. Turned off again, it stays added, with its settings, until you remove it.

**Browse.** "Published plugins" lists the GitHub repositories tagged `harlo-plugin`. The list is fetched only when you press Browse. Nobody reviews it: read a plugin before you add it.

**Where things are kept.** The list of plugins is `plugins.json` in `~/.config/harlo`, with the commit of each, so the file can bring the same plugins to another computer. The files are under `~/.local/share/harlo/plugins`. What you allowed, and what you filled in, stay on that computer.

## Writing one

Start from [`docs/plugins/starter`](plugins/starter): copy the folder, `git init`, commit, and add the folder in Settings. It has a tool, a command, a setting, the types file and a skill that teaches an agent to write plugins.

```
my-plugin/
  plugin.json          what it is, what its code offers and may reach
  plugin.js            the code (optional)
  harlo.d.ts           types for plugin.js (optional)
  skills/<name>/SKILL.md
  commands/<name>.md
  agents/<name>.md
```

Harlo fetches commits, so commit before you press Update.

## plugin.json

```json
{
  "name": "release-helper",
  "title": "Release helper",
  "description": "Writes release notes.",
  "version": "0.4.0",
  "minHarlo": "2.0.0",
  "mcp": { "changelog": { "type": "local", "command": ["changelog-mcp"] } },
  "tools": [
    {
      "name": "next_version",
      "description": "The version after one.",
      "parameters": { "type": "object", "properties": { "current": { "type": "string" } }, "required": ["current"] }
    }
  ],
  "commands": [{ "name": "notes", "description": "Draft release notes." }],
  "events": ["turn.ended"],
  "settings": [{ "key": "token", "label": "GitHub token", "secret": true }],
  "permissions": { "network": ["api.github.com"], "project": ["read"] }
}
```

| Key | What it is |
|---|---|
| `name` | Lower-case letters, digits, `-`, `_`, `.`; 64 at most. Without one, the last part of the address. |
| `title` | The name people see in Settings, such as `ComfyUI`; without one, `name`. |
| `description`, `version` | Shown on the plugin's page. |
| `minHarlo` | The oldest Harlo it works with. An older Harlo refuses it and says so. |
| `mcp` | MCP servers by name, written as `mcp.servers` in `harlo.jsonc`, with [placeholders and `when`](#mcp-servers). |
| `main` | The code's file; `plugin.js` unless named. It must be inside the plugin. |
| `tools` | Each tool's `name`, `description` and `parameters` (JSON Schema). Agents are told exactly this. |
| `commands` | Each command's `name` and `description`, for commands written in code. |
| `events` | What the code runs for by itself. Only `turn.ended`. |
| `settings` | What a person fills in: see [Settings](#settings). Eight at most. |
| `requires` | Programs it needs on the server's computer: see [below](#what-it-needs-and-setting-it-up). Eight at most. |
| `tasks` | Setup steps a person runs from its page: see [below](#what-it-needs-and-setting-it-up). Eight at most. |
| `panels` | Panels its code draws beside sessions, each with `name`, `title`, an `icon` and how often to draw it again (`refresh`, in seconds): see [Panels and views](#panels-and-views). Four at most. |
| `renders` | Tools of its own MCP servers whose answers its code draws, as `<server>.<tool>`: see [Panels and views](#panels-and-views). |
| `permissions.network` | Hosts the code may ask: `api.example.com`, `*.example.com`, `localhost:8080`. |
| `permissions.project` | The session's tools its tools may call: of `read`, `grep`, `glob`, `edit`, `write`, `shell`. |
| `permissions.mcp` | Tools of its own MCP servers its code may call, as `<server>.<tool>`: `["comfyui.download"]`. |
| `rules` | Rules for its own MCP servers' tools, added while its settings say: `[{ "action": "comfyui_download_model", "resource": "*", "effect": "ask", "when": { "askDownloads": true } }]`. A plugin's rule only asks or denies. It comes after Harlo's defaults and before a folder's `permissions`, saved approvals and a session's rules, which still decide over it. `when` names its settings as an MCP server's `when` does; a toggle is `true` or `false`. |

Harlo refuses a plugin it can't run as written, when it's added or updated, and keeps the version in use: a tool with no code file, code outside the plugin's folder, a name that can't be one, a permission or event this Harlo doesn't know.

## Settings

Each setting has a `key`, a `label`, and may have a `description` and a `default`. Its `type` says how its page asks for it:

| `type` | Asked for with | Kept as |
|---|---|---|
| `text` (or none) | a field; `secret: true` for a token, which isn't shown again | text |
| `select` | a choice of its `options`, each `{ "value", "label" }` | the chosen `value` |
| `toggle` | a switch | `true` or `false` |
| `number` | a field that takes a number | a number |
| `path` | a field for a file or folder on the server's computer | text |

```json
"settings": [
  { "key": "mode", "label": "Where", "type": "select", "default": "local",
    "options": [{ "value": "local", "label": "This computer" }, { "value": "cloud", "label": "Cloud" }] },
  { "key": "url", "label": "Address", "description": "Where it listens", "default": "http://127.0.0.1:8188" },
  { "key": "key", "label": "API key", "secret": true }
]
```

A setting nobody filled in has its `default`. A setting with `when`, such as `{ "mode": "local" }`, is asked for only while that holds (see [`when`](#mcp-servers)). Its code reads a toggle as a boolean and a number as a number. Settings are kept on Harlo's server, for its code and the MCP servers it starts; a change reaches every window and phone on that server.

## MCP servers

An MCP server's `command`, `url`, `cwd`, `environment` and `headers` may hold placeholders, filled in when it's started:

| | |
|---|---|
| `${plugin}` | The plugin's folder. |
| `${data}` | A folder of the plugin's own for what it installs, kept across updates and removed with it. |
| `${home}` | The home folder on the server's computer. |
| `${settings.<key>}` | What a person filled in, or its default. |

A program starts in the plugin's folder unless `cwd` says otherwise. An environment variable or header whose setting has no value is left out, so an empty API key sends no header.

`when` starts a server only while settings hold: `{ "mode": "local" }`, or a list of values, `{ "mode": ["local", "lan"] }`. Changing the setting starts or stops it.

```json
"mcp": {
  "studio": { "type": "local", "command": ["${data}/venv/bin/studio-mcp"],
              "environment": { "STUDIO_URL": "${settings.url}" }, "when": { "mode": "local" } },
  "studio-cloud": { "type": "remote", "url": "https://mcp.example.com/mcp",
                    "headers": { "X-API-Key": "${settings.key}" }, "when": { "mode": "cloud" } }
}
```

While a call runs, what an MCP server says of its progress shows on the call's row in the window and on the phone, and a server that sends progress keeps its call alive past the usual time limit. A question a server asks (MCP elicitation) is put to the person as a form in the session; its answer, or a no, goes back to the server. A prompt a server offers is a command, `/<server>:<prompt>`: the words typed after it fill the prompt's arguments in order, the last taking the rest.

## What it needs, and setting it up

`requires` lists programs the plugin needs on the server's computer. Its page says whether each is there, and offers to set up one that isn't. A requirement or task with `when` is listed, and a task runs, only while its settings hold.

| Key | What it is |
|---|---|
| `name` | What the page calls it. |
| `program` | Its name, looked for on the `PATH`, or a path, which may hold `${data}`, `${home}` and `${settings.<key>}`. |
| `version`, `min` | Arguments that make it say its version, such as `["--version"]`, and the oldest that will do. Harlo runs it once for each change of the file. |
| `file` | `true` for a file that must be there rather than a program, such as an app's `main.py`. `program` is then its path. |
| `task` | The task that installs it. |
| `hint`, `url` | What to do when it's missing, and a page that says more. |
| `when` | The settings it's needed with. |

`tasks` are steps a person runs by pressing their button, once they allowed the plugin. Each has a `name`, a `label`, a `description`, `steps` (one to sixteen, each a program and its arguments, not a shell line) and `inputs`, which are asked for beside it like settings; an input with no `default` must be filled in. `needs` names requirements that must be there first: until they are, the task says which it waits for and doesn't run, so a plugin's tasks follow one another. Steps run one after another in `${data}`, and a step that fails ends the task. What they print shows under the task, and Stop ends it. A step may use `${input.<key>}` as well as the placeholders above.

```json
"requires": [{ "name": "studio-cli", "program": "${data}/venv/bin/studio", "version": ["--version"],
               "min": "1.2", "task": "setup", "hint": "Set it up below." }],
"tasks": [{
  "name": "setup", "label": "Set up", "description": "Installs studio-cli in the plugin's folder.",
  "inputs": [{ "key": "gpu", "label": "Graphics card", "type": "select", "default": "nvidia",
               "options": [{ "value": "nvidia", "label": "NVIDIA" }, { "value": "cpu", "label": "None" }] }],
  "steps": [["python3", "-m", "venv", "venv"],
            ["venv/bin/pip", "install", "studio-cli"],
            ["venv/bin/studio", "install", "--${input.gpu}"]]
}, {
  "name": "start", "label": "Start", "description": "Starts studio in the background.",
  "needs": ["studio-cli"], "when": { "mode": "local" },
  "steps": [["venv/bin/studio", "start"]]
}]
```

Harlo refuses a plugin whose placeholders name a setting or input it doesn't have. `requires`, `tasks`, `needs`, setting types and `when` need Harlo 2.2.0: give such a plugin `"minHarlo": "2.2.0"`.

## plugin.js

One file of plain JavaScript, 2 MiB at most. TypeScript and libraries are bundled into it by you. It registers a function for each thing `plugin.json` names:

```js
harlo.tool("next_version", async ({ current }, context) => { … });   // returns JSON
harlo.command("notes", async (text, context) => "the prompt to send"); // returns text
harlo.on("turn.ended", async (event, context) => { … });               // returns nothing
```

**How it runs.** Each call runs the file from its top in a runtime of its own, which ends with the call. Nothing is kept between calls but `harlo.storage`. A call may compute for ten seconds and take two minutes with its waiting, and return 256 KiB. There are no files, programs, network, `require` or timers: only `harlo` and `console.log`.

**What it reaches**, each only if `plugin.json` asks and you allowed it:

| | |
|---|---|
| `harlo.fetch(url, {method, headers, body})` | A request to a host in `permissions.network`, over `https` (or `http` to this computer). A redirect to another host is returned, not followed. 30 seconds and 2 MiB at most. Gives `{status, ok, url, headers, body, truncated, text(), json()}`. |
| `harlo.settings.get(key)` | What a person filled in, or its default, or `null`: a toggle as a boolean, a number as a number. |
| `harlo.storage.get/set/delete(key)` | 256 KiB of JSON of the plugin's own, kept on the server, forgotten when the plugin is removed. |
| `harlo.project.read(…)` and the others | The session's own tool, for those in `permissions.project`. The session's rules decide each call, and a person is asked where they say to, with the change shown. Only a tool an agent's script called has them; a command and an event don't. |
| `harlo.mcp(tool, args)` | A tool of the plugin's own MCP server, for those in `permissions.mcp`, such as `harlo.mcp("comfyui.download", { action: "status", download_id })`. It goes to the server as it's connected for the folder of the session or panel; one no session has started yet answers that it isn't connected. No one is asked: a panel can show and stop what the plugin's own tools began. Gives the tool's answer. |
| `harlo.plugin`, `harlo.session` | The plugin's name and version; the session's ID and folder. Also in `context`. |

**How agents reach a tool.** From a script, as `tools.<plugin>.<tool>({…})`, where `<plugin>` is the plugin's name with anything but letters and digits turned into `_`. Scripts run through the `execute` tool, which a session's rules allow, ask about or deny like any other. Each call of a plugin's tool is decided by the rules too, under the name `<plugin>_<tool>`: a rule that denies `starter_count_words` or asks about it holds inside a script. The same goes for an MCP server's tools, as `<server>_<tool>`.

**Errors.** What the code throws is the call's error: the plugin's name, the message, and the last ten lines it logged.

**When a turn ends.** `event` has `outcome`, `error`, and `session` (`id`, `directory`, `title`, `parentID`). The code runs beside the server's work with the network, settings and storage, and no project. If it fails, the plugin's page says why until it next runs through.

## Panels and views

A plugin's code can draw what people see, in Harlo's own controls: a panel beside the chat, a view under a call of one of its tools, and a view under a call of its own MCP server's tool. Views are data: the code returns parts, and the window draws them in its theme. A plugin never runs code in the window.

```json
"panels": [{ "name": "queue", "title": "Render queue", "icon": "images", "refresh": 5 }],
"renders": ["comfyui.run_workflow"]
```

```js
harlo.panel("queue", async (context) => [
  { type: "heading", text: "Queue" },
  { type: "row", children: [
    { type: "badge", text: "2 waiting", tone: "warning" },
    { type: "button", label: "Clear", action: "clear", tone: "bad" },
  ] },
]);
harlo.action("clear", async (args, context) => ({ type: "text", text: "Cleared.", tone: "good" }));
harlo.tool("render", async (args) => ({ result: { id: 7 }, view: { type: "badge", text: "Queued" } }));
harlo.render("comfyui.run_workflow", async ({ tool, args, result }, context) => ({
  type: "gallery", images: result.outputs.map((src) => ({ src })),
}));
```

**Panels.** Each one gets a button in the row over the chat, after Harlo's own, with its `title` and its `icon` (a [Lucide](https://lucide.dev/icons) name such as `images`; a puzzle piece without one). It opens beside the session like Context, with Refresh, Maximize and Close. Its function is given the `context` alone, with `directory`, the folder of the open session (or the one picked for a new session). It's drawn when it opens, for another session or folder, after something in it is pressed, from Refresh, and every `refresh` seconds while it's open, one at the least.

**Actions.** A button, a list item, a picture or a form names an action, and its `args`. The plugin's action is called with them, and the panel is drawn again. A view the action returns shows above the panel until the next action. Under a call, it takes the place of the call's view. Three are Harlo's own, run in the window: `harlo.copy` puts text on the clipboard; `harlo.open` opens a web address in the browser, or a file in the folder in Harlo's editor; `harlo.insert` adds text to the message being written. Their `args` are the text, or `{text}`, `{path}` or `{url}`.

**Views under calls.** A tool that returns exactly `{ result, view }` gives the script (and the model) `result`, and shows `view` under the call in the session, without the script open. A renderer draws a call of its plugin's own MCP server's tool the same way, given `{tool, args, result}`. Only a plugin whose server it is draws it: a server of the same name in your own config isn't the plugin's. A picture or video one call already showed in a turn doesn't show again under a later one, such as a call that saves what a job made: that call's record stays, with the rest of its view.

**Saying what a call would do.** When a call of a tool in `renders` waits for permission, its plugin can put it into words for the card that asks: `harlo.describe("comfyui.download_model", async ({ tool, args }, context) => ({ wants: "download a model into ComfyUI", details: [{ key: "File", value: args.filename }, { key: "Size", value: "6.9 GB" }] }))`. `wants` completes "Allow the agent to …"; up to eight `details` show as names and values. A detail shortened for the card, such as a long address, can give the whole value as `full`, which the card offers to copy beside it. The card shows the rule that asks apart from them. Without a description, the card lists the call's input.

**Parts.** A view is a part, or a list of them, drawn one under another.

| Part | Its keys |
|---|---|
| `stack`, `row` | `children`. A row puts its badges and buttons side by side. |
| `section` | `title`, `children`, set in. |
| `heading`, `markdown` | `text`. |
| `text` | `text`, `tone`, `mono`. |
| `badge` | `text`, `tone`. |
| `progress` | `value` from 0 to 1 (none for not known), `label`; with an `action` (and `args`), a quiet button at its end, `button` its words (Stop when none). |
| `image` | `src`, `alt`, `action`, `args`. |
| `gallery` | `images`: each as an `image`. |
| `video` | `src`, `caption`, `autoplay` (plays at once, without sound), `loop`, `muted`. |
| `keyvalue` | `items`: each `key`, `value`, `tone`. |
| `table` | `columns`, `rows` (lists of cells). |
| `list` | `items`: each `text`, `detail`, `badge`, `tone`, `action`, `args`. |
| `button` | `label`, `action`, `args`, `tone`. |
| `form` | `action`, `submit` (its button's words), `fields`: each `key`, `label`, `type` (`text`, `number`, `select` with `options`, `toggle`, `slider` with `min`, `max`, `step`), `value`, `placeholder`. Sends `{key: value}` as the action's `args`. |
| `divider` | |
| `empty`, `log` | `text`; `lines`. |

A `tone` is `muted`, `good`, `bad`, `warning` or `accent`. A view has 200 parts at most, counting each item, and 4 videos, nested 8 deep, and 256 KiB in a panel or 64 KiB under a call. A view that breaks these rules shows why, in its place.

**Pictures.** An image's `src` is an address on a host in `permissions.network`, a file in the plugin's folders (its own and its data folder) or in the folder the view is drawn for, or `data:` text. Harlo's server fetches or reads it, shrinks it and hands it to the window, so a picture on the server's computer shows on any computer the window runs on.

**Videos.** A video's `src` is an address or a file, allowed as a picture's is (not `data:` text). Harlo's server streams it to the window in the pieces the player asks for, so it starts at once and moves to any point. The window plays it with GStreamer, decoding on the GPU where there's a decoder for it (NVDEC, VA-API), and shows its first frame with a play button until it's played. A video file opened from the Files panel plays the same way.

**On the phone.** The iPhone app draws the same views: a plugin's panels are in the session's menu, and what it drew for a call shows under the call's card. Its buttons and forms run the plugin's actions on the server. The phone gets pictures fitted to its screen, and a video whole, half a megabyte at a time, before playing it with its own player (a video over 200 MB stays on the computer). A video that plays by itself is fetched at once; any other waits for its play button.

Panels, actions, renderers, `harlo.mcp`, `permissions.mcp` and `rules` need Harlo 2.2.0: give such a plugin `"minHarlo": "2.2.0"`. They run like its other code, after it's allowed: its page says what it draws.

## What it costs

Skills, commands and agents cost what your own do. A tool written in code adds one line to the description of `execute`, sent with every request: its name, its parameters and its description. Keep descriptions to a sentence. The starter's one tool adds about 50 tokens with its plugin's line (some 210 characters). A plugin with more than ten tools is listed by names only, and a script looks up the one it wants.

## Publishing

Push the repository to GitHub and give it the topic `harlo-plugin`. It then shows under Browse, most starred first. Say in its README what it asks for and why: people read that before they allow it.
