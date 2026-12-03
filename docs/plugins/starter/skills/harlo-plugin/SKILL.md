---
name: harlo-plugin
description: Write or change a Harlo plugin - its plugin.json, plugin.js, skills, commands and agents. Use when asked to make, extend or debug a plugin for Harlo.
---

# Writing a Harlo plugin

A plugin is a git repository with a `plugin.json` at its root. Everything else is optional:

- `skills/<name>/SKILL.md`, `commands/<name>.md`, `agents/<name>.md`: read as Harlo's own config folders are.
- `plugin.js`: code that gives agents tools, runs commands, and runs when a turn ends.

A plugin with no code can still start MCP servers (`mcp`), say which programs it needs (`requires`) and offer setup tasks that install them (`tasks`).

## Rules that decide whether it loads

- `name`: lower-case letters, digits, `-`, `_`, `.`; 64 characters at most.
- `title`: the name people see in Settings, such as `ComfyUI`; optional, `name` without it.
- Every tool, command, event, setting and permission the code uses must be named in `plugin.json`. Code that registers something `plugin.json` doesn't name is never called; a name in `plugin.json` with no code fails when called.
- Tool and setting names: letters, digits and `_`.
- `permissions` has three keys, `network` (hosts), `project` (of `read`, `grep`, `glob`, `edit`, `write`, `shell`) and `mcp` (tools of the plugin's own MCP servers its code calls with `harlo.mcp`, as `<server>.<tool>`). Any other key makes the plugin unusable.
- `rules` adds `ask` or `deny` rules for its own MCP servers' tools (`<server>_<tool>`), each with a `when` on its settings, such as a toggle `"askDownloads"` the person turns on. It never allows.
- `events` holds only `turn.ended`.
- A setting's `type` is `text`, `select` (with `options` of `value` and `label`), `toggle`, `number` or `path`; a `default` must fit it.
- Placeholders are `${plugin}`, `${data}`, `${home}`, `${settings.<key>}`, and in a task's steps `${input.<key>}`. One that names an unknown setting or input makes the plugin unusable.
- A task's `steps` are lists of a program and its arguments, not shell lines; they run in `${data}`.
- `requires`, `tasks`, `needs`, setting types, `when`, `panels` and `renders` need `"minHarlo": "2.2.0"`.
- Order setup tasks with `needs` (requirement names that must be there first), and give what applies to one setting value only a `when`, such as `{ "mode": "local" }`: settings, requirements and tasks with one are shown only while it holds. A requirement with `"file": true` is a file that must exist, such as an installed app's `main.py`.
- A panel in `panels` needs `harlo.panel(name, …)`; a `<server>.<tool>` in `renders` needs `harlo.render(…)` and a server of that name in the plugin's own `mcp`, and may have `harlo.describe(…)` to say what a call would do while it waits for permission. Four panels at most.
- `plugin.js` is plain JavaScript in one file, 2 MiB at most. Bundle TypeScript and libraries into it. There is no `require`, `import`, `process`, `fetch` or timer: only `harlo` and `console.log`.

## Writing the code

- Each call runs `plugin.js` from the top in a fresh runtime. Keep the top level to `harlo.tool`, `harlo.command`, `harlo.on`, `harlo.panel`, `harlo.action`, `harlo.render` and `harlo.describe` calls; keep anything between calls in `harlo.storage`.
- A tool takes one object and returns JSON a model will read. Return what was asked, short. Throw an `Error` with a sentence the model can act on.
- A command returns the prompt to send, as text. Returning nothing is an error.
- A view is data, not HTML: parts such as `heading`, `text`, `badge`, `keyvalue`, `progress`, `gallery`, `video`, `list`, `button` and `form` (the types are in `harlo.d.ts`). 200 parts and 4 videos at most. A tool shows one under its call by returning exactly `{ result, view }`; the model gets only `result`.
- Buttons, list items, pictures and forms name an action: one registered with `harlo.action`, or `harlo.copy`, `harlo.open`, `harlo.insert`. A panel is drawn again after its action runs, so keep what changes in `harlo.storage`.
- A picture's `src` is a host in `permissions.network`, a file in the plugin's folders or the folder it's drawn for, or `data:` text. A video's `src` is the same, but never `data:` text; `autoplay` plays it at once without sound.
- Ask for the least: a tool that only reads names `"project": ["read"]`; a host is named exactly (`api.example.com`), not `*.example.com`, unless it must be.
- Every `harlo.*` call that reaches out returns a promise: `await` it.
- Secrets come from `harlo.settings.get`, declared with `"secret": true`. Never write one into storage, a result or a log.

## Checking it

1. Commit the change; Harlo fetches commits, not the working folder.
2. Add the repository's folder in Settings → Plugins, or press Update on its page.
3. Read what the page says it asks for, and allow it.
4. Ask an agent to call the tool, or run the command. An error names the plugin and carries its last ten `console.log` lines.

The full reference is `docs/plugins.md` in Harlo's repository; `harlo.d.ts` beside `plugin.js` has the types.
