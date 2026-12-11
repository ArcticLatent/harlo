// The theme builder: a Harlo theme edited colour by colour, drawn on a
// picture of Harlo's window as it changes, checked the way Harlo checks it,
// and saved as the file Harlo imports (Settings → Appearance → Import).
// The bundled themes and the keys Harlo reads come from builder-themes.js.
"use strict";
{
  const DATA = window.HARLO_THEMES;
  const STORE = "harlo-theme-builder";
  /** How many undo steps outlive a reload. */
  const KEPT = 60;
  const SYNTAX = ["comment", "keyword", "string", "function", "property", "type", "constant", "operator", "punctuation", "variable"];
  const ANSI = ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"];
  const TERMINAL = [...ANSI, ...ANSI.map((name) => `bright_${name}`)];
  /** A narrow screen pins the picture over the colours; a finger has no keyboard to spare. */
  const narrow = matchMedia("(max-width: 1100px)");
  const coarse = matchMedia("(pointer: coarse)");
  const REQUIRED = new Map(DATA.keys);
  /** Keys the picture has no part for; the diff's other colours show with Blue and orange. */
  const UNSHOWN = new Set(["text.added.selected", "text.removed.selected"]);
  /** The surfaces text is drawn on, besides the workspace. */
  const TEXT_SURFACES = ["sidebar", "card", "composer", "dialog", "menu", "message.user", "chip"];

  // What each colour is for, as the editor names it.
  const LABELS = {
    workspace: ["Workspace", "The chat and the editor."],
    sidebar: ["Sidebar", "The sessions' sidebar."],
    well: ["Well", "Code blocks and the terminal."],
    card: ["Card", "Tool cards and raised panels."],
    chip: ["Chip", "Small filled tags, such as the model's."],
    composer: ["Composer", "Where you write to the agent."],
    dialog: ["Dialog", "Settings and other dialogs."],
    menu: ["Menu", "Menus and pop-ups."],
    field: ["Field", "Text fields."],
    control: ["Control", "A button at rest."],
    "switch.off": ["Switch, off", "A switch's track while off."],
    "message.user": ["Your message", "What you sent, in the chat."],
    panel: ["Panel", "A tool panel beside the chat."],
    bar: ["Bars", "The tabs over the chat and the bar along the bottom."],
    "item.hover": ["Under the pointer", "Laid over any surface: usually translucent."],
    "item.pressed": ["Pressed", "Laid over any surface while held."],
    "item.selected": ["Selected", "The open session, the chosen row."],
    primary: ["Main button", "Send, Update: the main action."],
    "primary.hover": ["Main button, hovered", ""],
    "primary.foreground": ["On the main button", "Its label and icon."],
    accent: ["Accent", "A switch turned on, a chosen option."],
    "accent.hover": ["Accent, hovered", ""],
    "accent.foreground": ["On the accent", "A switch's knob, a label on the accent."],
    "accent.subtle": ["Accent tint", "Quiet tags and the chosen choice."],
    "border.faint": ["Faintest outline", "Lines between parts."],
    "border.subtle": ["Subtle outline", "Under the tabs, around wells."],
    border: ["Outline", "Cards and panels."],
    "border.field": ["Field outline", ""],
    "border.control": ["Button outline", ""],
    "border.control.hover": ["Button outline, hovered", ""],
    "border.popover": ["Menu outline", "Menus, pop-ups and dialogs."],
    "border.accent": ["Accent outline", "A button in the accent."],
    "border.accent.hover": ["Accent outline, hovered", ""],
    focus: ["Keyboard focus", "The ring around what the keyboard is on."],
    "text.strong": ["Strong text", "Titles and names."],
    text: ["Text", "What you read."],
    "text.muted": ["Secondary text", "Lines under names."],
    "text.faint": ["Faint text", "Times, hints, placeholders."],
    "text.accent": ["Accent text", "Links in the window, accent labels."],
    "text.agent": ["The agent's name", "Over each reply."],
    "text.added": ["Added", "Counts and signs of added lines."],
    "text.removed": ["Removed", "Counts and signs of removed lines."],
    icon: ["Icon", ""],
    "icon.muted": ["Quiet icon", "The bar along the bottom, a chip's icon."],
    success: ["Success", ""],
    warning: ["Warning", ""],
    error: ["Error", ""],
    info: ["Information", ""],
    "diff.added": ["Added lines", "Tinted behind added lines."],
    "diff.removed": ["Removed lines", "Tinted behind removed lines."],
    "diff.alt.added": ["Added lines, second colours", "With Diff colours: Blue and orange."],
    "diff.alt.removed": ["Removed lines, second colours", "With Diff colours: Blue and orange."],
    "markdown.heading": ["Heading", ""],
    "markdown.strong": ["Bold", ""],
    "markdown.emphasis": ["Italic", ""],
    "markdown.code": ["Inline code", ""],
    "markdown.quote": ["Quote", ""],
    "markdown.link": ["Link", ""],
    "text.accent.selected": ["Accent text, selected", "On the selected row."],
    "text.added.selected": ["Added, selected", ""],
    "text.removed.selected": ["Removed, selected", ""],
    "icon.selected": ["Icon, selected", "A check, the open page's button."],
    scrim: ["Shade", "Behind a dialog."],
    shadow: ["Shadow", "Under menus and dialogs."],
    "shadow.subtle": ["Light shadow", "Under cards and the composer."],
  };

  const GROUPS = [
    ["Surfaces", ["workspace", "sidebar", "well", "card", "chip", "composer", "dialog", "menu", "field", "control", "switch.off", "message.user", "panel", "bar"]],
    ["States", ["item.hover", "item.pressed", "item.selected"]],
    ["Actions", ["primary", "primary.hover", "primary.foreground", "accent", "accent.hover", "accent.foreground", "accent.subtle"]],
    ["Outlines", ["border.faint", "border.subtle", "border", "border.field", "border.control", "border.control.hover", "border.popover", "border.accent", "border.accent.hover", "focus"]],
    ["Text", ["text.strong", "text", "text.muted", "text.faint", "text.accent", "text.agent", "text.added", "text.removed"]],
    ["Icons and status", ["icon", "icon.muted", "success", "warning", "error", "info"]],
    ["Diffs", ["diff.added", "diff.removed", "diff.alt.added", "diff.alt.removed"]],
    ["Replies", ["markdown.heading", "markdown.strong", "markdown.emphasis", "markdown.code", "markdown.quote", "markdown.link"]],
    ["Code", SYNTAX.map((k) => `syntax.${k}`)],
    ["Terminal", TERMINAL.map((k) => `terminal.${k}`)],
    ["Made by Harlo when empty", ["text.accent.selected", "text.added.selected", "text.removed.selected", "icon.selected", "scrim", "shadow", "shadow.subtle"],
      "Harlo makes these from the others when a theme leaves them empty."],
  ];

  // What Harlo checks, at its standard contrast: a colour that falls short
  // on what it's drawn on is moved until it reads.

  const $ = (id) => document.getElementById(id);
  const ui = {
    start: $("start"), name: $("name"), author: $("author"), groups: $("groups"), refs: $("refs"),
    find: $("find"), checks: $("checks"), preview: $("preview"), tip: $("tip"), said: $("said"),
    undo: $("undo"), redo: $("redo"), file: $("file"), again: $("again"), own: null,
  };

  // ── Colours ─────────────────────────────────────────────────────────

  /** `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa` as {r, g, b, a}, or null. */
  function hex(text) {
    const m = /^#([0-9a-f]{3,4}|[0-9a-f]{6}|[0-9a-f]{8})$/i.exec(text.trim());
    if (!m) return null;
    let d = m[1];
    if (d.length <= 4) d = [...d].map((c) => c + c).join("");
    const at = (i) => parseInt(d.slice(i, i + 2), 16);
    return { r: at(0), g: at(2), b: at(4), a: d.length === 8 ? at(6) / 255 : 1 };
  }

  /** A value as Harlo reads it: a hex colour, `$name` or `$name/40`. */
  function color(value, palette = state.palette) {
    if (typeof value !== "string" || value.trim() === "") return null;
    const v = value.trim();
    if (!v.startsWith("$")) return hex(v);
    const [name, percent] = v.slice(1).split("/");
    const found = palette.find(([n]) => n === name);
    const base = found && hex(found[1]);
    if (!base) return null;
    if (percent === undefined) return base;
    if (!/^\d{1,3}$/.test(percent) || Number(percent) > 100) return null;
    return { ...base, a: Number(percent) / 100 };
  }

  const css = (c) => `rgb(${c.r} ${c.g} ${c.b} / ${+c.a.toFixed(3)})`;
  const toHex = (c, alpha = c.a < 1) => "#" + [c.r, c.g, c.b, ...(alpha ? [Math.round(c.a * 255)] : [])]
    .map((v) => v.toString(16).padStart(2, "0")).join("");

  // ── The theme ───────────────────────────────────────────────────────

  /** The key whose value is being typed, until the typing pauses. */
  let typing = null;
  let typingTimer = 0;

  /** What the status line's "Not saved" is about, while it says so. */
  let blocked = null;
  let saidTimer = 0;

  /** The checks' sum as screen readers last heard it, or will. */
  let heard = null;
  let hearTimer = 0;

  let state;
  let history = [];
  let future = [];

  /** The theme `t`, as a file gives it, in the builder's shape. */
  /** The first "My <name>" none of Harlo's themes is called. */
  function mine(name) {
    const called = (n) => DATA.themes.some((t) => t.name.toLowerCase() === n.toLowerCase());
    let own = `My ${name}`;
    for (let n = 2; called(own); n++) own = `My ${name} ${n}`;
    return own;
  }

  function from(t) {
    const bundled = DATA.themes.some((b) => b.id === t.id);
    return {
      // A theme of Harlo's is a start, named so the one made from it can
      // be imported beside it.
      name: bundled ? mine(t.name) : t.name || "My theme",
      // A theme of Harlo's is a start: the one made from it is the user's.
      author: DATA.themes.some((b) => b.id === t.id) ? "" : t.author || "",
      appearance: t.appearance === "light" ? "light" : "dark",
      palette: Object.entries(t.palette || {}),
      colors: { ...(t.colors || {}) },
      syntax: { ...(t.syntax || {}) },
      terminal: { ...(t.terminal || {}) },
      start: t.id || "",
    };
  }

  /** The value the editor's `key` holds: `colors`, `syntax.` or `terminal.`. */
  function get(key) {
    if (key.startsWith("syntax.")) return state.syntax[key.slice(7)] ?? "";
    if (key.startsWith("terminal.")) return state.terminal[key.slice(9)] ?? "";
    return state.colors[key] ?? "";
  }
  function set(key, value) {
    const [table, name] = key.startsWith("syntax.") ? [state.syntax, key.slice(7)]
      : key.startsWith("terminal.") ? [state.terminal, key.slice(9)] : [state.colors, key];
    if (value.trim() === "") delete table[name]; else table[name] = value.trim();
  }

  const slug = (name) => name.toLowerCase().normalize("NFKD").replace(/[^\p{L}\p{N}]+/gu, "-").replace(/^-+|-+$/g, "") || "theme";

  /** The theme as the file Harlo imports, its keys in Harlo's order. */
  function file() {
    const ordered = (table, keys) => Object.fromEntries(keys.filter((k) => table[k]).map((k) => [k, table[k]]));
    const theme = {
      id: slug(state.name),
      name: state.name.trim() || "My theme",
      author: state.author.trim(),
      appearance: state.appearance,
      palette: Object.fromEntries(state.palette.filter(([n, v]) => n && v)),
      colors: ordered(state.colors, DATA.keys.map(([k]) => k)),
      syntax: ordered(state.syntax, SYNTAX),
      terminal: ordered(state.terminal, TERMINAL),
    };
    if (!theme.author) delete theme.author;
    if (!Object.keys(theme.palette).length) delete theme.palette;
    return JSON.stringify(theme, null, 2) + "\n";
  }

  /** Every key the editor has a row for. */
  const ALL = [...DATA.keys.map(([k]) => k), ...SYNTAX.map((k) => `syntax.${k}`), ...TERMINAL.map((k) => `terminal.${k}`)];

  /** What a complete theme gives that this one leaves empty. */
  function missing() {
    return ALL.filter((k) => REQUIRED.get(k) !== false && get(k) === "");
  }

  /** The values Harlo couldn't read, which would stop it importing the file. */
  function unreadable() {
    return ALL.filter((k) => get(k) !== "" && !color(get(k)));
  }

  /** Palette colours that aren't colours (a file can bring them). */
  function unreadablePalette() {
    return state.palette.filter(([n, v]) => n && v && !hex(v)).map(([n]) => n);
  }

  /** Whether the theme differs from the bundled theme it started from. */
  function edited(s = state) {
    const start = DATA.themes.find((t) => t.id === s.start);
    return !start || JSON.stringify(from(start)) !== JSON.stringify(s);
  }

  // ── Undo, and keeping the work ──────────────────────────────────────

  const snapshot = () => JSON.stringify(state);
  let last = "";
  /** Keeps the theme as it is now, to come back to with Undo. */
  /**
   * Gives a theme still called like one of Harlo's a name of its own at its
   * first change, so the file is ready to import beside the one it started
   * from. Not when the change is the name itself.
   */
  function ownName() {
    const called = (name) => DATA.themes.find((t) => t.name.toLowerCase() === name.trim().toLowerCase());
    const bundled = called(state.name);
    if (!bundled || !edited()) return;
    const name = mine(bundled.name);
    state.name = name;
    ui.name.value = name;
    ui.name.removeAttribute("aria-invalid");
    say(`Named it ${name}, so Harlo keeps it beside ${bundled.name}. Change the name any time.`);
  }

  function commit(named = false) {
    if (named !== true) ownName();
    const now = snapshot();
    if (now === last) return;
    history.push(last);
    if (history.length > 200) history.shift();
    future = [];
    last = now;
    save();
  }
  function step(back) {
    const [from_, to] = back ? [history, future] : [future, history];
    if (!from_.length) return;
    to.push(last);
    const was = JSON.parse(last);
    last = from_.pop();
    state = JSON.parse(last);
    save();
    render();
    say(`${back ? "Undone" : "Redone"}: ${what(was, state)}.`);
  }

  /** What differs from `a` in `b`, as the status line says it: `b` as it now is. */
  function what(a, b) {
    const said = [];
    const value = (v) => v || "made by Harlo";
    for (const [key] of DATA.keys) {
      const at = (t) => (key.startsWith("syntax.") ? t.syntax[key.slice(7)] : key.startsWith("terminal.") ? t.terminal[key.slice(9)] : t.colors[key]) || "";
      if (at(a) !== at(b)) said.push(`${label(key)[0]} is ${value(at(b))}`);
    }
    if (JSON.stringify(a.palette) !== JSON.stringify(b.palette)) {
      const names = (t) => new Set(t.palette.map(([n]) => n));
      const [had, has] = [names(a), names(b)];
      const back = [...has].filter((n) => !had.has(n));
      const gone = [...had].filter((n) => !has.has(n));
      said.push(back.length === 1 && !gone.length ? `${back[0]} is in the palette` : gone.length === 1 && !back.length ? `${gone[0]} is out of the palette` : "the palette is as it was");
    }
    if (a.name !== b.name) said.push(`the name is ${b.name}`);
    if (a.author !== b.author) said.push(b.author ? `by ${b.author}` : "no author");
    if (a.appearance !== b.appearance) said.push(`a ${b.appearance} theme`);
    if (said.length > 3) return `${said.length} changes`;
    return said.join(", ") || "nothing to see";
  }
  /** Keeps the theme and the last of its undo steps in this browser. */
  function save() {
    try {
      localStorage.setItem(STORE, last);
      localStorage.setItem(`${STORE}-undo`, JSON.stringify({ history: history.slice(-KEPT), future: future.slice(-KEPT) }));
    } catch {}
    ui.undo.disabled = !history.length;
    ui.redo.disabled = !future.length;
    for (const b of document.querySelectorAll("#quickbar [data-proxy]")) if (b.dataset.proxy !== "download") b.disabled = $(b.dataset.proxy).disabled;
    fillStart();
  }

  /** Starts over from `theme`; Undo goes back to what was there. */
  function load(theme, message) {
    const was = edited() ? state.name : "";
    state = from(theme);
    commit();
    render();
    say(was ? `${message} Undo brings back ${was}, even after a reload.` : message);
  }

  // ── The editor ──────────────────────────────────────────────────────

  const svg = (path) => `<svg viewBox="0 0 24 24" aria-hidden="true">${path}</svg>`;
  const ICON = {
    error: '<circle cx="12" cy="12" r="9"/><path d="m15 9-6 6M9 9l6 6"/>',
    short: '<path d="M12 9v4M12 17h.01"/><path d="M10.3 3.9 1.8 18a2 2 0 0 0 1.7 3h17a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0Z"/>',
  };
  /** A colour's relative luminance, 0 for black to 1 for white. */
  function brightness(c) {
    const h = toHex(c);
    const lin = (i) => { const v = parseInt(h.slice(i, i + 2), 16) / 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; };
    return 0.2126 * lin(1) + 0.7152 * lin(3) + 0.0722 * lin(5);
  }
  const escape = (s) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

  function label(key) {
    if (key.startsWith("syntax.")) return [key.slice(7)[0].toUpperCase() + key.slice(8), ""];
    if (key.startsWith("terminal.")) {
      const name = key.slice(9).replace("bright_", "bright ");
      return [name[0].toUpperCase() + name.slice(1), ""];
    }
    return LABELS[key] || [key, ""];
  }

  /** Builds the editor's rows once; [`render`] fills them. */
  function build() {
    // Each group folds; the palette starts folded to a strip of its colours,
    // so the parts of the window come first.
    const fold = (title, extra = "") => `<summary><span class="chev">${svg('<path d="m9 6 6 6-6 6"/>')}</span><h2>${title}</h2>${extra}</summary>`;
    const palette = `<details class="group palette" id="palette-group">
      ${fold("Palette", '<span class="strip" id="strip" aria-hidden="true"></span><span class="count" id="palette-count"></span>')}
      <p class="note">Colours said once and used by name: write <code>$name</code>, or <code>$name/40</code> for it at 40%. <a href="/docs#theme-values">Writing a colour</a>.</p>
      <div id="palette"></div>
      <button class="btn small ghost" type="button" id="add-colour">${svg('<path d="M12 5v14M5 12h14"/>')}Add a colour</button>
    </details>`;
    // The groups most themes change start open; the rest wait folded.
    const groups = GROUPS.map(([title, keys, note]) => `<details class="group"${["Surfaces", "Actions", "Text"].includes(title) ? " open" : ""}>
      ${fold(title, `<span class="count">${keys.length}</span>`)}${note ? `<p class="note">${note}</p>` : ""}
      ${keys.map((key) => {
        const [name, what] = label(key);
        const id = `c-${key.replace(/\./g, "-")}`;
        return `<div class="row" data-key="${key}">
          <label class="sw" title="Pick a colour (Alt+P from its field)"><span></span><input type="color" tabindex="-1" aria-label="Pick ${escape(name)}"></label>
          <div class="nm"><label for="${id}">${escape(name)}</label><code>${key}</code><span class="hexof"></span>${what ? `<small>${escape(what)}</small>` : ""}${UNSHOWN.has(key) ? `<small class="unshown">Not in the picture.</small>` : ""}</div>
          <input class="val input mono" id="${id}" list="refs" spellcheck="false" autocomplete="off" aria-describedby="${id}-note" aria-keyshortcuts="Alt+P"
            ${REQUIRED.get(key) === false ? 'placeholder="Made by Harlo"' : ""}>
          <p class="warn" id="${id}-note" hidden></p>
        </div>`;
      }).join("")}
    </details>`).join("");
    ui.groups.innerHTML = `<p class="only" id="only" hidden></p>` + palette + groups + `<p class="none" id="none" hidden></p>`;

    // A colour is one stop for Tab: its field. Alt+P there opens the picker
    // the swatch opens for a pointer.
    ui.groups.addEventListener("keydown", (e) => {
      if (!e.altKey || e.ctrlKey || e.metaKey || e.code !== "KeyP") return;
      const picker = e.target.closest?.(".row, .prow")?.querySelector('input[type="color"]');
      if (!picker || !e.target.matches(".val, .pval")) return;
      e.preventDefault();
      try { picker.showPicker(); } catch { picker.click(); }
    });
    ui.groups.addEventListener("input", (e) => {
      const row = e.target.closest(".row");
      if (row && e.target.matches(".val")) {
        set(row.dataset.key, e.target.value);
        // A value half typed isn't called wrong until the typing pauses.
        typing = row.dataset.key;
        clearTimeout(typingTimer);
        typingTimer = setTimeout(() => { typing = null; paint(); }, 700);
        paint();
      } else if (row && e.target.type === "color") {
        // A colour from the palette loses its name to a picked one: kept, to offer it back.
        if (!row.dataset.ref && get(row.dataset.key).startsWith("$")) row.dataset.ref = get(row.dataset.key);
        const was = color(get(row.dataset.key));
        const picked = hex(e.target.value);
        if (was && was.a < 1) picked.a = was.a;
        set(row.dataset.key, toHex(picked));
        row.querySelector(".val").value = get(row.dataset.key);
        paint();
      } else if (e.target.closest(".prow")) {
        paletteInput(e);
      }
    });
    ui.groups.addEventListener("change", (e) => {
      const changedIn = e.target.closest("details");
      if (changedIn) changedIn.dataset.changed = "1";
      listByWorkspace();
      if (typing && e.target.matches(".val")) { clearTimeout(typingTimer); typing = null; paint(); }
      // A palette name left unusable goes back to the one the theme keeps.
      if (e.target.matches(".pname")) {
        const row = e.target.closest(".prow");
        e.target.value = state.palette[row.dataset.at][0];
        e.target.removeAttribute("aria-invalid");
        row.querySelector(".pnote").hidden = true;
      }
      commit();
      if (listed) {
        say(`Made for a ${listed} window now, since its workspace is ${listed}: Harlo fills in its missing colours and adjusts any too faint to read to suit one, and lists it with the ${listed} themes. Undo takes it back.`);
        listed = null;
        render();
      }
      const row = e.target.closest(".row");
      if (row && e.target.type === "color" && row.dataset.ref) offerPalette(row);
    });
    ui.groups.addEventListener("click", (e) => {
      if (e.target.closest("#add-colour")) {
        let n = state.palette.length + 1;
        while (state.palette.some(([name]) => name === `colour-${n}`)) n++;
        state.palette.push([`colour-${n}`, "#888888"]);
        commit();
        render();
        $("palette").querySelector(".prow:last-child .pname").select();
      }
      const remove = e.target.closest(".premove");
      if (remove) removeColour(Number(remove.closest(".prow").dataset.at));
      const uses = e.target.closest(".uses");
      if (uses) {
        ui.find.value = `$${state.palette[uses.closest(".prow").dataset.at][0]}`;
        filter(ui.find.value);
        ui.groups.closest(".editor").scrollTop = 0;
        ui.find.focus();
      }
    });
  }

  /** How many colours use palette colour `name`, at any opacity. */
  const usesOf = (name) => ALL.filter((k) => get(k) === `$${name}` || get(k).startsWith(`$${name}/`)).length;

  /** The folded palette's strip of colours, and each colour's uses. */
  function fillStrip() {
    $("strip").innerHTML = state.palette.map(([, v]) => {
      const c = hex(v);
      return `<i${c ? ` data-c="${toHex(c, c.a < 1)}"` : ""}></i>`;
    }).join("");
    for (const i of $("strip").children) if (i.dataset.c) i.style.background = css(hex(i.dataset.c));
    const n = state.palette.length;
    $("palette-count").textContent = n === 1 ? "1 colour" : `${n} colours`;
    for (const row of $("palette").children) {
      const used = usesOf(state.palette[row.dataset.at][0]);
      const b = row.querySelector(".uses");
      b.textContent = used ? `used by ${used}` : "not used";
      b.disabled = !used;
    }
  }

  /** A change to a palette colour's name or value. */
  function paletteInput(e) {
    const row = e.target.closest(".prow");
    const at = Number(row.dataset.at);
    const entry = state.palette[at];
    if (e.target.matches(".pname")) {
      const name = e.target.value.trim().replace(/[^\w-]/g, "");
      const old = entry[0];
      const note = row.querySelector(".pnote");
      const taken = state.palette.some(([n], i) => n === name && i !== at);
      if (!name || taken) {
        e.target.setAttribute("aria-invalid", "true");
        note.hidden = false;
        note.innerHTML = svg(ICON.error) + `<span>${taken
          ? `${escape(name)} is taken: two colours can't share a name. Leaving the field keeps ${escape(old)}.`
          : `A name needs a letter or a digit. Leaving the field keeps ${escape(old)}.`}</span>`;
        return;
      }
      e.target.removeAttribute("aria-invalid");
      note.hidden = true;
      entry[0] = name;
      // Every use of the old name follows it.
      const rename = (v) => v.replace(new RegExp(`^\\$${old.replace(/[-]/g, "\\-")}(?=$|/)`), `$${name}`);
      for (const table of [state.colors, state.syntax, state.terminal]) {
        for (const k of Object.keys(table)) table[k] = rename(table[k]);
      }
      fillRows();
      fillRefs();
    } else {
      const value = e.target.type === "color" ? e.target.value : e.target.value.trim();
      if (!hex(value)) { e.target.setAttribute("aria-invalid", "true"); return; }
      e.target.removeAttribute("aria-invalid");
      entry[1] = value;
      if (e.target.type === "color") row.querySelector(".pval").value = value;
      row.querySelector(".sw span").style.background = css(hex(value));
      fillRows();
    }
    paint();
  }

  /**
   * After a colour was picked for a row that used the palette: says so, and
   * offers to change the palette colour itself, so every use follows.
   */
  function offerPalette(row) {
    const ref = row.dataset.ref;
    delete row.dataset.ref;
    const key = row.dataset.key;
    const [name] = ref.slice(1).split("/");
    const at = state.palette.findIndex(([n]) => n === name);
    const picked = color(get(key));
    if (at < 0 || !picked) return;
    const uses = ALL.filter((k) => k !== key && get(k).replace(/\/\d+$/, "") === `$${name}`).length;
    say(`${label(key)[0]} has a colour of its own now, not ${ref}.`, false, [{
      label: uses ? `Change ${name} instead, for all ${uses + 1} uses` : `Change ${name} instead`,
      run: () => {
        // The palette colour keeps its own opacity; `/40` stays with the use.
        const base = hex(state.palette[at][1]);
        state.palette[at][1] = toHex({ ...picked, a: base ? base.a : 1 });
        set(key, ref);
        commit();
        render();
        say(`Changed ${name}, and ${label(key)[0]} uses it again.`);
      },
    }]);
  }

  /** Removes palette colour `at`; its uses keep its colour, written out. */
  function removeColour(at) {
    const [name, value] = state.palette[at];
    const base = hex(value);
    const used = usesOf(name);
    for (const table of [state.colors, state.syntax, state.terminal]) {
      for (const k of Object.keys(table)) {
        const m = new RegExp(`^\\$${name.replace(/[-]/g, "\\-")}(?:/(\\d+))?$`).exec(table[k]);
        if (m && base) table[k] = m[1] ? toHex({ ...base, a: Number(m[1]) / 100 }, true) : toHex(base, base.a < 1);
      }
    }
    state.palette.splice(at, 1);
    commit();
    render();
    say(used
      ? `Removed ${name}: ${used === 1 ? "the colour that used it keeps" : `the ${used} colours that used it keep`} ${value}, written out.`
      : `Removed ${name}.`, false, [{ label: "Undo", run: () => { step(true); } }]);
  }

  function fillPalette() {
    $("palette").innerHTML = state.palette.map(([name, value], at) => `<div class="prow" data-at="${at}">
      <label class="sw" title="Pick a colour (Alt+P from its field)"><span></span><input type="color" tabindex="-1" aria-label="Pick ${escape(name)}"></label>
      <input class="pname input mono" value="${escape(name)}" aria-label="Name" spellcheck="false" autocomplete="off">
      <input class="pval input mono" value="${escape(value)}" aria-label="${escape(name)}'s colour" aria-keyshortcuts="Alt+P" spellcheck="false" autocomplete="off">
      <button class="icon-btn premove" type="button" aria-label="Remove ${escape(name)}" title="Remove">${svg('<path d="M6 6l12 12M18 6 6 18"/>')}</button>
      <button class="uses" type="button" title="Find the colours that use it"></button>
      <p class="warn bad pnote" hidden></p>
    </div>`).join("");
    for (const row of $("palette").children) {
      const c = hex(state.palette[row.dataset.at][1]);
      if (c) {
        row.querySelector(".sw span").style.background = css(c);
        row.querySelector("input[type=color]").value = toHex(c, false);
      }
    }
    fillStrip();
  }

  function fillRefs() {
    // Each suggestion says the colour its name stands for.
    ui.refs.innerHTML = state.palette.map(([name, value]) => `<option value="$${escape(name)}" label="${escape(value)}">`).join("");
  }

  /** Each row's value and swatch, from the theme. */
  function fillRows() {
    for (const row of ui.groups.querySelectorAll(".row")) {
      const key = row.dataset.key;
      const input = row.querySelector(".val");
      // A field shows the theme's value, the focused one too: an opened
      // file replaces what was there. Only a value that differs is written,
      // so typing keeps its place.
      if (input.value !== get(key)) input.value = get(key);
    }
  }

  /** Where the theme started: a bundled theme as it is, or changed from it. */
  function fillStart() {
    const start = DATA.themes.find((t) => t.id === state.start);
    const changed = !start || edited();
    ui.own.textContent = start && changed ? `${start.name}, changed` : "Your own";
    ui.start.value = changed ? "" : start.id;
    ui.again.hidden = !(start && changed);
  }

  /** Everything, from the theme. */
  function render() {
    ui.name.value = state.name;
    ui.author.value = state.author;
    $("appearance").value = state.appearance;
    fillDetails();
    roving();
    fillStart();
    fillPalette();
    fillRefs();
    fillRows();
    paint();
  }

  // ── The picture of the window ───────────────────────────────────────

  /** The theme as a file gives it, for Harlo's colour rules. */
  const asFile = () => ({
    appearance: state.appearance, palette: Object.fromEntries(state.palette),
    colors: state.colors, syntax: state.syntax, terminal: state.terminal,
  });
  /** Harlo's colour named `token` in `t`, as {r, g, b, a} with 0–255 channels. */
  const byte = (t, token) => {
    const c = t[token];
    const v = (x) => Math.round(Math.fround(Math.min(1, Math.max(0, x)) * 255));
    return { r: v(c.r), g: v(c.g), b: v(c.b), a: c.a };
  };
  /** Which of Harlo's colours a builder key shows. */
  function token(key, alt) {
    if (key.startsWith("syntax.")) return `syntax-${key.slice(7)}`;
    if (key.startsWith("terminal.")) return `terminal-${key.slice(9).replace(/_/g, "-")}`;
    if (key.startsWith("diff.alt.") || key.startsWith("diff.")) return key.endsWith("added") ? "diff-added" : "diff-removed";
    return TOKENS.get(key);
  }
  const TOKENS = new Map(DATA.keys.map(([k, , t]) => [k, t[0]]));

  /**
   * Every colour of the picture by builder key, by Harlo's own rules: as it
   * draws them, or as the theme writes them (`written`), made where empty.
   */
  function resolved(written = drawn === "written") {
    const t = HarloColors.resolve(asFile(), DATA.keys, { diff, sharpen: !written });
    const out = {};
    for (const k of ALL) out[k] = byte(t, token(k));
    return out;
  }

  /** Whether the picture shows the colours as Harlo draws them or as written. */
  let drawn = "harlo";
  let diff = "first";

  /** Gives the preview the theme's colours, and checks what must read. */
  function paint() {
    const c = resolved();
    const s = ui.preview.style;
    for (const [k, v] of Object.entries(c)) s.setProperty(`--${k.replace(/\./g, "-")}`, css(v));
    s.setProperty("--line-added", css(c["diff.added"]));
    s.setProperty("--line-removed", css(c["diff.removed"]));
    ui.preview.dataset.mode = state.appearance;
    ui.groups.style.setProperty("--ws", css(c.workspace));
    const made = drawn === "written" ? c : resolved(true);
    for (const row of ui.groups.querySelectorAll(".row")) {
      const given = color(get(row.dataset.key));
      const sw = row.querySelector(".sw span");
      // An empty colour shows the one Harlo makes for it.
      const shown = given || made[row.dataset.key];
      sw.style.background = css(shown);
      const value = get(row.dataset.key);
      // One Harlo can't read is struck through, not shown as made.
      const wrong = value !== "" && !given && row.dataset.key !== typing;
      sw.parentElement.classList.toggle("empty", !given && !wrong);
      sw.parentElement.classList.toggle("bad", wrong);
      if (wrong) sw.style.background = "";
      const val = row.querySelector(".val");
      val.placeholder = `Made: ${toHex(made[row.dataset.key])}`;
      val.title = given ? get(row.dataset.key) : `Empty: Harlo makes it, as ${toHex(made[row.dataset.key])}`;
      if (given) row.querySelector("input[type=color]").value = toHex(given, false);
      // A palette name shows the colour it stands for.
      row.querySelector(".hexof").textContent = given && get(row.dataset.key).trim().startsWith("$") ? toHex(given) : "";
      if (wrong) row.querySelector(".val").setAttribute("aria-invalid", "true");
      else row.querySelector(".val").removeAttribute("aria-invalid");
    }
    check(drawn === "written" ? resolved(false) : c, made);
    if (blocked === "colours") {
      if (!unreadable().length && !unreadablePalette().length) say("Fixed: Harlo can read every colour now. Ready to download.");
      else sayUnreadable(false);
    }
    fillStrip();
  }

  /**
   * Lists the theme with the dark or the light themes as its workspace is,
   * when an edit takes the workspace across; Undo takes both back.
   */
  function listByWorkspace() {
    const w = color(get("workspace"));
    if (!w) return;
    const kind = brightness(w) < 0.18 ? "dark" : "light";
    if (kind === state.appearance) return;
    state.appearance = kind;
    $("appearance").value = kind;
    listed = kind;
  }
  /** Set when an edit moved the listing, to say so once it's kept. */
  let listed = null;

  /** Marks each colour that falls short of what Harlo needs, and sums them up. */
  function check(c, made) {
    const short = [];
    const note = (warn, bad, text) => {
      warn.hidden = false;
      warn.className = bad ? "warn bad" : "warn";
      warn.innerHTML = svg(bad ? ICON.error : ICON.short) + `<span>${escape(text)}</span>`;
    };
    for (const row of ui.groups.querySelectorAll(".row")) {
      const warn = row.querySelector(".warn");
      const value = get(row.dataset.key);
      warn.hidden = true;
      if (value !== "" && !color(value) && row.dataset.key !== typing) {
        note(warn, true, value.startsWith("$")
          ? "Not in the palette, so Harlo can't import the file. Write $name, or $name/40 for it at 40%."
          : CSS.supports("color", value)
            ? "Harlo reads hex colours, not colour names, so it can't import the file. Write #rrggbb, #rrggbbaa, or $name from the palette."
            : "Not a colour, so Harlo can't import the file. Write #rrggbb, #rrggbbaa, or $name from the palette.");
      }
    }
    // A dark workspace listed with the light themes, or the other way round:
    // Harlo moves text the wrong way, and it still won't read.
    const kind = brightness(c.workspace) < 0.18 ? "dark" : "light";
    const wrongWay = kind !== state.appearance;
    // Harlo makes text read on the workspace; a surface on the other side of
    // dark and light (a dark sidebar on a light workspace) leaves it unread
    // there. Each surface is measured as drawn, over the workspace.
    const ratio = (a, b) => { const [x, y] = [brightness(a), brightness(b)].sort((p, q) => q - p); return (x + 0.05) / (y + 0.05); };
    const over = (top, under) => ({ r: Math.round(top.r * top.a + under.r * (1 - top.a)), g: Math.round(top.g * top.a + under.g * (1 - top.a)), b: Math.round(top.b * top.a + under.b * (1 - top.a)), a: 1 });
    const unread = wrongWay ? [] : TEXT_SURFACES.filter((key) => c[key] && ratio(c.text, over(c[key], c.workspace)) < 3);
    const places = unread.map((k) => label(k)[0]);
    const placed = places.length > 1 ? `${places.slice(0, -1).join(", ")} and ${places.at(-1)}` : places[0];
    // What Harlo moves: a colour the theme gives that it draws otherwise.
    for (const key of ALL) {
      if (!color(get(key)) || key.startsWith("diff.alt.") !== (diff === "alt") && key.startsWith("diff.")) continue;
      if (toHex(made[key]) === toHex(c[key])) continue;
      short.push(key);
      note(ui.groups.querySelector(`.row[data-key="${key}"] .warn`), false, wrongWay
        ? `Harlo draws it as ${toHex(c[key])}, for a ${state.appearance} window, so on this ${kind} workspace it still won't read. Make the theme for a ${kind} window.`
        : unread.length
          ? `Harlo draws it as ${toHex(c[key])}, so that it reads on the workspace; on ${placed} it won't.`
          : `Harlo draws it as ${toHex(c[key])}, so that it reads where it is used. Give a colour that reads there to keep your own.`);
    }
    const gaps = missing();
    const bad = unreadable().filter((k) => k !== typing);
    const badPalette = unreadablePalette();
    const lines = [];
    if (bad.length || badPalette.length) {
      const count = bad.length + badPalette.length;
      lines.push(`<p class="check bad-line">${svg(ICON.error)}
        <span>Harlo can't read ${count === 1 ? "one colour" : `${count} colours`}, so it won't import this theme until ${count === 1 ? "it is" : "they are"} fixed:
        ${[...bad.map((k) => `<a href="#" data-goto="${k}">${escape(label(k)[0])}</a>`),
          ...badPalette.map((n) => `the palette's <a href="#" data-goto="palette:${escape(n)}">${escape(n)}</a>`)].join(", ")}.</span></p>`);
    }
    if (wrongWay) {
      lines.push(`<p class="check warn-line">${svg(ICON.short)}
        <span>Its workspace is ${kind}, but it's made for a ${state.appearance} window, so Harlo fills in and adjusts its colours to suit one${short.length ? ", and its text won't read" : ""}.
        <button type="button" class="said-action" data-act="list">Make it for a ${kind} window</button></span></p>`);
    }
    if (unread.length) {
      lines.push(`<p class="check warn-line">${svg(ICON.short)}
        <span>${escape(placed)} ${unread.length === 1 ? "is" : "are"} ${kind === "light" ? "dark" : "light"} on a ${kind} workspace, so the text on ${unread.length === 1 ? "it" : "them"} won't read: Harlo makes text for the workspace.
        <button type="button" class="said-action" data-act="match" data-keys="${unread.join(" ")}">Make ${unread.length === 1 ? "it" : "them"} ${kind} like the workspace</button>
        ${history.length ? `<button type="button" class="said-action" data-act="undo">Undo the last change</button>` : ""}</span></p>`);
    }
    if (short.length) {
      lines.push(`<p class="check warn-line">${svg(ICON.short)}
        <span>${short.length === 1 ? "One colour falls" : `${short.length} colours fall`} short of the contrast Harlo needs; ${wrongWay ? `Harlo can't make ${short.length === 1 ? "it" : "them"} read while the theme is made for a ${state.appearance} window` : unread.length ? `Harlo adjusts ${short.length === 1 ? "it" : "them"} for the workspace, but on ${escape(placed)} ${short.length === 1 ? "it" : "they"} still won't read` : `it will adjust ${short.length === 1 ? "it" : "them"}`}:
        ${short.slice(0, 6).map((k) => `<a href="#" data-goto="${k}">${escape(label(k)[0])}</a>`).join(", ")}${short.length > 6 ? `, and <button type="button" class="said-action" data-act="only" data-keys="${short.join(" ")}" data-what="the colours Harlo moves">${short.length - 6} more</button>` : ""}.</span></p>`);
    }
    if (gaps.length) {
      lines.push(`<p class="check">${svg('<circle cx="12" cy="12" r="9"/><path d="M12 8h.01M11 12h1v4h1"/>')}
        <span>${gaps.length === 1 ? "One colour is" : `${gaps.length} colours are`} empty; Harlo makes ${gaps.length === 1 ? "it" : "them"} from the others:
        ${gaps.slice(0, 6).map((k) => `<a href="#" data-goto="${k}">${escape(label(k)[0])}</a>`).join(", ")}${gaps.length > 6 ? `, and <button type="button" class="said-action" data-act="only" data-keys="${gaps.join(" ")}" data-what="the colours the theme leaves out">${gaps.length - 6} more</button>` : ""}.</span></p>`);
    }
    if (!lines.length) {
      lines.push(`<p class="check fine">${svg('<path d="m5 12 5 5 9-10"/>')}<span>Every colour is given, and all of it reads.</span></p>`);
    }
    ui.checks.innerHTML = lines.join("");
    // Screen readers hear the sum when it changes and the edits pause.
    const n = (count, what) => (count ? `${count === 1 ? "One colour" : `${count} colours`} ${what}.` : "");
    const sum = [n(bad.length + badPalette.length, "Harlo can't read"), n(short.length, "Harlo moves to read"), n(gaps.length, "empty, made by Harlo")]
      .filter(Boolean).join(" ") || "Every colour is given, and all of it reads.";
    if (heard === null) heard = sum;
    else if (sum !== heard) {
      heard = sum;
      clearTimeout(hearTimer);
      hearTimer = setTimeout(() => { $("checks-said").textContent = sum; }, 1000);
    }
  }

  /** The group goTo last opened, to fold again. */
  let opened = null;
  /** Brings `key`'s row into view and puts the keyboard on its value. */
  function goTo(key) {
    const name = key.startsWith("palette:") ? key.slice(8) : null;
    const row = name === null
      ? ui.groups.querySelector(`.row[data-key="${CSS.escape(key)}"]`)
      : [...$("palette").children].find((r) => state.palette[r.dataset.at]?.[0] === name);
    if (!row) return;
    ui.find.value = "";
    filter("");
    // A group opened only to show this colour folds again when the next
    // colour is elsewhere, unless something in it was changed.
    const group = row.closest("details");
    if (opened && opened !== group && !opened.dataset.changed) opened.open = false;
    if (!group.open) { group.open = true; opened = group; delete group.dataset.changed; } else if (opened !== group) opened = null;
    const behavior = matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth";
    if (narrow.matches) {
      // Under the pinned picture on a narrow screen, the row goes just below it.
      row.scrollIntoView({ block: "start", behavior });
    } else {
      // On a wide one the two panes fill the window, and the colours' pane
      // scrolls the row to its middle; the page itself goes no further.
      const editor = ui.groups.closest(".editor");
      const away = undocked();
      if (Math.abs(away) > 1) window.scrollBy({ top: away, behavior });
      const top = editor.scrollTop + row.getBoundingClientRect().top - editor.getBoundingClientRect().top;
      editor.scrollTo({ top: top - (editor.clientHeight - row.offsetHeight) / 2, behavior });
    }
    if (name === null) show(key);
    row.classList.remove("flash");
    void row.offsetWidth;
    row.classList.add("flash");
    // A finger gets the row, not a keyboard over it.
    if (!coarse.matches) row.querySelector(name === null ? ".val" : ".pval").focus({ preventScroll: true });
  }

  /** Which groups were open before a search opened the ones it found in. */
  let folds = null;

  /**
   * Shows the colours whose name, key or value has `text` in it; with
   * `only`, just the colours in `only.keys`, which the checks name.
   */
  function filter(text, only = null) {
    const needle = text.trim().toLowerCase();
    const narrowed = !!needle || !!only;
    const groups = [...ui.groups.querySelectorAll(".group")];
    if (narrowed && !folds) folds = groups.map((g) => g.open);
    let found = 0;
    groups.forEach((group, i) => {
      let any = false;
      for (const row of group.querySelectorAll(".row, .prow")) {
        const values = [...row.querySelectorAll("input:not([type=color])")].map((input) => input.value).join(" ");
        const hit = only
          ? only.keys.has(row.dataset.key)
          : !needle || `${row.textContent} ${values} ${row.dataset.key || ""}`.toLowerCase().includes(needle);
        row.hidden = !hit;
        any ||= hit;
        if (hit && narrowed) found++;
      }
      group.hidden = !any && narrowed;
      if (narrowed && any) group.open = true;
      else if (!narrowed && folds) group.open = folds[i];
    });
    if (!narrowed) folds = null;
    const none = $("none");
    none.hidden = !needle || found > 0;
    none.textContent = `No colour matches “${text.trim()}”. Try a part of the window, such as Sidebar, a key such as text.muted, or a value such as #1d1c19.`;
    const showing = $("only");
    showing.hidden = !only;
    if (only) {
      showing.replaceChildren(`Showing ${found === 1 ? "the one colour" : `the ${found} colours`}: ${only.what}. `);
      const all = Object.assign(document.createElement("button"), { type: "button", className: "said-action", textContent: "Show every colour" });
      all.addEventListener("click", () => { filter(""); ui.find.focus(); });
      showing.append(all);
    }
  }

  // ── Opening and saving files ────────────────────────────────────────

  /**
   * `text` read as Harlo reads it, comments and trailing commas allowed.
   * They are blanked rather than cut, so an error's place is the file's.
   */
  function jsonc(text) {
    const blank = (s) => s.replace(/[^\n]/g, " ");
    let out = "";
    for (let i = 0; i < text.length;) {
      if (text[i] === '"') {
        let j = i + 1;
        while (j < text.length && text[j] !== '"') j += text[j] === "\\" ? 2 : 1;
        out += text.slice(i, j + 1);
        i = j + 1;
      } else if (text.startsWith("//", i)) {
        const end = text.indexOf("\n", i);
        const to = end < 0 ? text.length : end;
        out += blank(text.slice(i, to));
        i = to;
      } else if (text.startsWith("/*", i)) {
        const end = text.indexOf("*/", i + 2);
        const to = end < 0 ? text.length : end + 2;
        out += blank(text.slice(i, to));
        i = to;
      } else {
        out += text[i++];
      }
    }
    return JSON.parse(out.replace(/,(\s*[}\]])/g, " $1"));
  }

  /** Where in `text` the parser stopped, from its message: { line, column }. */
  function place(text, message) {
    const lc = /line (\d+) column (\d+)/i.exec(message);
    if (lc) return { line: Number(lc[1]), column: Number(lc[2]) };
    const at = /position (\d+)/i.exec(message);
    if (!at) return null;
    const before = text.slice(0, Number(at[1])).split("\n");
    return { line: before.length, column: before.at(-1).length + 1 };
  }

  function open(text, name) {
    let theme;
    try {
      theme = jsonc(text);
    } catch (e) {
      const at = place(text, e.message);
      say(text.trim() === ""
        ? `${name} is empty.`
        : `${name} isn't a theme file Harlo can read${at ? `: something is wrong on line ${at.line}, near column ${at.column}` : ""}.`, true);
      return;
    }
    if (theme && Array.isArray(theme.themes)) {
      say(`${name} is a family of Zed themes, which the builder can't open. Harlo uses it as it is: Settings → Appearance → Import….`, true);
      return;
    }
    if (!theme || typeof theme.colors !== "object" || !theme.name) {
      say(`${name} isn't a Harlo theme: it has no name or no colors.`, true);
      return;
    }
    // A file of another app's colours shares the shape, not the keys.
    const KNOWN = new Set(DATA.keys.map(([k]) => k));
    const known = Object.keys(theme.colors).filter((k) => KNOWN.has(k)).length
      + Object.keys(theme.syntax || {}).filter((k) => KNOWN.has(`syntax.${k}`)).length
      + Object.keys(theme.terminal || {}).filter((k) => KNOWN.has(`terminal.${k}`)).length;
    if (!known) {
      say(`${name} has no colours Harlo knows, so it looks like another app's theme. Your work is as it was.`, true);
      return;
    }
    load(theme, known < 12
      ? `Opened ${theme.name}: only ${known} of its colours are Harlo's; Harlo makes the rest.`
      : `Opened ${theme.name}.`);
  }

  /**
   * Says `text` in the status line. `links` follow it: `{ label, goto }`
   * finds a colour, `{ label, run }` is a button that does something.
   */

  function say(text, bad = false, links = []) {
    blocked = null;
    clearTimeout(saidTimer);
    ui.said.replaceChildren(text);
    links.forEach((link, i) => {
      ui.said.append(i ? ", " : " ");
      const el = link.run
        ? Object.assign(document.createElement("button"), { type: "button", className: "said-action", textContent: link.label })
        : Object.assign(document.createElement("a"), { href: link.href || "#", textContent: link.label });
      if (link.run) el.addEventListener("click", link.run);
      else if (link.goto) el.dataset.goto = link.goto;
      ui.said.append(el);
    });
    if (links.length && links.at(-1).goto) ui.said.append(".");
    ui.said.classList.toggle("bad", bad);
    ui.said.classList.remove("done");
    // On a narrow screen it floats over the work: a note goes after a
    // while, one with a button later, and what stops the download stays
    // until it's fixed or pressed away.
    if (narrow.matches && !bad) saidTimer = setTimeout(() => ui.said.replaceChildren(), links.some((l) => l.run) ? 10000 : 5000);
  }

  /** Whether the theme can be saved as a file Harlo imports; says why not. */
  // On a phone the theme's name, author and window fold under one button,
  // so the picture comes soon after Start from.
  const details = $("details-toggle");
  function showDetails(open = true) {
    document.querySelector(".bar").classList.toggle("details-open", open);
    details.setAttribute("aria-expanded", String(open));
  }
  details.addEventListener("click", () => showDetails(details.getAttribute("aria-expanded") !== "true"));
  function fillDetails() {
    $("details-sum").textContent = `${state.name.trim() || "My theme"} · ${state.appearance} window`;
  }

  /** What stopped the last save: "Not saved" or "Not copied". */
  let blockedAs = "Not saved";
  /** The colours the status line last named, so it's said again only when they change. */
  let blockedList = "";
  /**
   * Says which colours Harlo can't read, as they stand now; with `move`,
   * goes to the first.
   */
  function sayUnreadable(move) {
    const bad = unreadable();
    const badPalette = unreadablePalette();
    const list = [...bad, ...badPalette.map((n) => `palette:${n}`)].join(" ");
    if (!move && list === blockedList) return;
    blockedList = list;
    const count = bad.length + badPalette.length;
    say(`${blockedAs}: Harlo can't read ${count === 1 ? "one colour" : `${count} colours`} and wouldn't import the file. Fix ${count === 1 ? "it" : "them"} first:`, true, [
      ...bad.map((k) => ({ label: label(k)[0], goto: k })),
      ...badPalette.map((n) => ({ label: n, goto: `palette:${n}` })),
    ]);
    blocked = "colours";
    if (move) goTo(bad.length ? bad[0] : `palette:${badPalette[0]}`);
  }

  /** The id Harlo will know the theme by, made from its name. */
  const idOf = () => slug(state.name.trim() || "My theme");
  /** Why the name won't do as it is, or nothing when it will. */
  function nameProblem() {
    const name = state.name.trim();
    if (name && !/[\p{L}\p{N}]/u.test(name)) return "Harlo makes the theme's id from its name, and this one has no letter or digit. Give it a word or a number.";
    const id = idOf();
    const bundled = DATA.themes.find((t) => t.id === id || t.name.toLowerCase() === (name || "My theme").toLowerCase());
    if (!bundled) return null;
    return bundled.name.toLowerCase() === (name || "My theme").toLowerCase()
      ? `Harlo already has a theme called ${bundled.name}. Give this one a name of its own.`
      : `Harlo would know it as ${id}, the id of its own ${bundled.name}, and replace that. Give it a name of its own.`;
  }
  /** Marks the name field and says what's wrong with the name. */
  function sayName(problem, not) {
    say(not ? `${not}: ${problem}` : problem, true);
    ui.name.setAttribute("aria-invalid", "true");
    blocked = "name";
  }

  function ready(not = "Not saved") {
    if (unreadable().length || unreadablePalette().length) {
      blockedAs = not;
      sayUnreadable(true);
      return false;
    }
    const problem = nameProblem();
    if (problem) {
      sayName(problem, not);
      showDetails();
      ui.name.focus();
      ui.name.select();
      return false;
    }
    return true;
  }

  // ── Wiring ──────────────────────────────────────────────────────────

  ui.start.innerHTML = `<option value="" disabled>Your own</option>` + ["dark", "light"].map((mode) =>
    `<optgroup label="${mode === "dark" ? "Dark" : "Light"}">${DATA.themes.filter((t) => t.appearance === mode)
      .map((t) => `<option value="${t.id}">${escape(t.name)}</option>`).join("")}</optgroup>`).join("");
  ui.own = ui.start.options[0];
  ui.start.addEventListener("change", () => {
    const theme = DATA.themes.find((t) => t.id === ui.start.value);
    if (theme) load(theme, `Started from ${theme.name}.`);
  });
  ui.again.addEventListener("click", () => {
    const theme = DATA.themes.find((t) => t.id === state.start);
    if (theme) load(theme, `Started ${theme.name} again.`);
  });

  ui.name.addEventListener("input", () => {
    state.name = ui.name.value;
    fillDetails();
    // The name is checked as it is typed: Harlo knows a theme by the id
    // made from it.
    const problem = nameProblem();
    if (problem) sayName(problem);
    else {
      ui.name.removeAttribute("aria-invalid");
      if (blocked === "name") say("A name of its own: ready to download.");
    }
    save();
  });
  ui.author.addEventListener("input", () => { state.author = ui.author.value; save(); });
  ui.name.addEventListener("change", () => commit(true));
  ui.author.addEventListener("change", commit);
  $("appearance").addEventListener("change", () => {
    state.appearance = $("appearance").value;
    commit();
    render();
    say(`Made for a ${state.appearance} window: Harlo fills in its missing colours, and adjusts any too faint to read, to suit one. Settings lists it with the ${state.appearance} themes.`);
  });
  for (const b of document.querySelectorAll("[data-drawn]")) {
    b.addEventListener("click", () => {
      drawn = b.dataset.drawn;
      for (const o of document.querySelectorAll("[data-drawn]")) o.setAttribute("aria-checked", String(o === b));
      caption();
      roving();
      paint();
    });
  }
  /** Says under the toggles what the picture shows, where it can be seen. */
  function caption() {
    $("caption").textContent = (drawn === "written"
      ? "Every colour as the theme gives it, before Harlo adjusts any to read."
      : "Colours the theme leaves out are filled in, and any too faint to read are adjusted.")
      + (diff === "alt" ? " Diffs in blue and orange, for people who can’t tell green from red." : "");
  }
  for (const b of document.querySelectorAll("[data-diff]")) {
    b.addEventListener("click", () => {
      diff = b.dataset.diff;
      for (const o of document.querySelectorAll("[data-diff]")) o.setAttribute("aria-checked", String(o === b));
      caption();
      roving();
      paint();
    });
  }
  /** A group of radio buttons is one stop for Tab: the chosen one. */
  function roving() {
    for (const b of document.querySelectorAll(".segmented button")) b.tabIndex = b.getAttribute("aria-checked") === "true" ? 0 : -1;
  }
  // The arrow keys move along a group of radio buttons, round from the
  // end; Home and End go to its first and last.
  for (const group of document.querySelectorAll(".segmented")) {
    group.addEventListener("keydown", (e) => {
      const all = [...group.querySelectorAll("button")];
      const at = all.indexOf(document.activeElement);
      const to = { ArrowRight: at + 1, ArrowDown: at + 1, ArrowLeft: at - 1, ArrowUp: at - 1, Home: 0, End: all.length - 1 }[e.key];
      if (to === undefined || at < 0) return;
      e.preventDefault();
      const next = all[(to + all.length) % all.length];
      next.focus();
      next.click();
    });
  }

  ui.undo.addEventListener("click", () => step(true));
  ui.redo.addEventListener("click", () => step(false));
  // "/" finds a colour, from anywhere but a field; Ctrl+S downloads the theme.
  document.addEventListener("keydown", (e) => {
    if (e.key === "/" && !e.ctrlKey && !e.metaKey && !e.altKey && !(e.target instanceof Element && e.target.matches("input, select, textarea"))) {
      e.preventDefault();
      ui.find.focus();
      ui.find.select();
      // On a narrow screen the bar goes wholly out of sight, not half under the header.
      const bar = $("dock").getBoundingClientRect();
      if (narrow.matches && bar.top < head() && bar.bottom > head()) window.scrollBy({ top: bar.bottom - head(), behavior: "instant" });
    } else if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === "s") {
      e.preventDefault();
      $("download").click();
    }
  });
  document.addEventListener("keydown", (e) => {
    if (!(e.ctrlKey || e.metaKey) || e.key.toLowerCase() !== "z") return;
    if (e.target.matches("input:not([type=color]), select")) return;
    e.preventDefault();
    step(!e.shiftKey);
  });

  $("open-file").addEventListener("click", () => ui.file.click());
  ui.file.addEventListener("change", async () => {
    const f = ui.file.files[0];
    if (f) open(await f.text(), f.name);
    ui.file.value = "";
  });
  // A theme file dropped anywhere on the page opens.
  document.addEventListener("dragover", (e) => { if (e.dataTransfer.types.includes("Files")) e.preventDefault(); });
  document.addEventListener("drop", async (e) => {
    const f = e.dataTransfer.files[0];
    if (!f) return;
    e.preventDefault();
    open(await f.text(), f.name);
  });

  $("download").addEventListener("click", () => {
    if (!ready()) return;
    const name = `${slug(state.name)}.json`;
    const url = URL.createObjectURL(new Blob([file()], { type: "application/json" }));
    const a = Object.assign(document.createElement("a"), { href: url, download: name });
    document.body.append(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
    const gaps = missing().length;
    say(`Downloaded ${name}. In Harlo: Settings → Appearance → Import.${gaps ? ` Harlo makes the ${gaps === 1 ? "colour" : `${gaps} colours`} left empty.` : ""}`, false,
      [{ label: "How importing works", href: "/docs.html#themes" }]);
    ui.said.classList.add("done");
  });
  $("copy").addEventListener("click", async () => {
    if (!ready("Not copied")) return;
    try {
      await navigator.clipboard.writeText(file());
      say("Copied the theme file. Save it as a .json file to import it in Harlo.");
    } catch {
      say("This browser didn't allow copying. Download the file instead.", true);
    }
  });

  ui.find.addEventListener("input", () => filter(ui.find.value));
  for (const area of [ui.checks, ui.said]) {
    area.addEventListener("click", (e) => {
      const link = e.target.closest("[data-goto]");
      if (link) { e.preventDefault(); goTo(link.dataset.goto); }
    });
  }
  ui.checks.addEventListener("click", (e) => {
    const act = e.target.closest("[data-act]");
    if (act?.dataset.act === "list") {
      $("appearance").value = state.appearance === "dark" ? "light" : "dark";
      $("appearance").dispatchEvent(new Event("change"));
    } else if (act?.dataset.act === "match") {
      const keys = act.dataset.keys.split(" ");
      for (const key of keys) set(key, get("workspace"));
      commit();
      render();
      say(`${keys.map((k) => label(k)[0]).join(", ")} now ${keys.length === 1 ? "takes" : "take"} the workspace's colour. Undo takes ${keys.length === 1 ? "it" : "them"} back.`);
    } else if (act?.dataset.act === "undo") {
      $("undo").click();
    } else if (act?.dataset.act === "only") {
      ui.find.value = "";
      filter("", { keys: new Set(act.dataset.keys.split(" ")), what: act.dataset.what });
      // The line that says what is shown comes into view, under Find on a
      // wide screen (the page stays docked) or under the picture on a narrow one.
      const only = $("only");
      if (narrow.matches) {
        only.scrollIntoView({ block: "start" });
      } else {
        const away = undocked();
        if (Math.abs(away) > 1) window.scrollBy({ top: away, behavior: "instant" });
        const editor = ui.groups.closest(".editor");
        editor.scrollTo({ top: editor.scrollTop + only.getBoundingClientRect().top - editor.getBoundingClientRect().top - 64, behavior: "instant" });
      }
      ui.groups.querySelector(".row:not([hidden]) .val")?.focus({ preventScroll: true });
    }
  });

  // The preview: the pointer names a part's colour; pressing it finds it.
  /**
   * The part under the pointer and the colour it shows. A part's edge can
   * show a colour of its own (a field's border), and the band just under a
   * raised part shows its shadow.
   */
  function pick(e) {
    const near = (r, x, y, d) => x >= r.left - d && x <= r.right + d && y >= r.top - d && y <= r.bottom + d;
    for (const el of ui.preview.querySelectorAll("[data-shadow]")) {
      const r = el.getBoundingClientRect();
      if (e.clientY > r.bottom && e.clientY <= r.bottom + 7 && e.clientX >= r.left + 6 && e.clientX <= r.right - 6) return { key: el.dataset.shadow, el };
    }
    const part = e.target.closest("[data-k]");
    if (!part) return null;
    const edge = e.target.closest("[data-edge]");
    if (edge) {
      const r = edge.getBoundingClientRect();
      if (!near({ left: r.left + 4, right: r.right - 4, top: r.top + 4, bottom: r.bottom - 4 }, e.clientX, e.clientY, 0)) return { key: edge.dataset.edge, el: edge };
    }
    return { key: part.dataset.k, el: part };
  }

  ui.preview.addEventListener("pointermove", (e) => {
    const part = pick(e);
    for (const old of ui.preview.querySelectorAll(".lit")) old.classList.remove("lit");
    if (!part) { ui.tip.hidden = true; return; }
    part.el.classList.add("lit");
    const [name] = label(part.key);
    ui.tip.textContent = `${name} · ${part.key}`;
    ui.tip.hidden = false;
    const stage = ui.tip.parentElement.getBoundingClientRect();
    ui.tip.style.left = `${Math.min(e.clientX - stage.left + 14, stage.width - ui.tip.offsetWidth - 8)}px`;
    ui.tip.style.top = `${e.clientY - stage.top + 18}px`;
  });
  ui.preview.addEventListener("pointerleave", () => {
    ui.tip.hidden = true;
    for (const old of ui.preview.querySelectorAll(".lit")) old.classList.remove("lit");
  });
  // A row shows where its colour is in the picture: an outline round each
  // part, and the picture brought round to the first when it's focused. The
  // model menu opens only while it shows the colour, or the pointer is on
  // its chip.
  let shownKey = null;
  function show(key, scroll = false) {
    if (key === shownKey && !scroll) return;
    shownKey = key;
    for (const old of ui.preview.querySelectorAll(".shown")) old.classList.remove("shown");
    if (!key) { ui.preview.classList.remove("menu-open"); return; }
    const q = CSS.escape(key);
    const parts = [...ui.preview.querySelectorAll(`[data-k="${q}"], [data-edge="${q}"], [data-shadow="${q}"]`)];
    const menu = ui.preview.querySelector(".menu");
    // The menu's own colours: itself, its shadow, its rows and its tick.
    const own = [menu, ...menu.querySelectorAll(":scope > [data-k], :scope > * > svg[data-k]")]
      .flatMap((el) => [el.dataset.k, el.dataset.shadow]);
    ui.preview.classList.toggle("menu-open", own.includes(key));
    const frame = ui.preview.getBoundingClientRect();
    parts.forEach((p) => {
      const r = p.getBoundingClientRect();
      p.classList.add("shown");
      p.classList.toggle("flush", r.left - frame.left < 3 || frame.right - r.right < 3 || r.top - frame.top < 3);
    });
    if (!scroll || !parts.length) return;
    const fitBox = $("fit");
    const r = parts[0].getBoundingClientRect();
    const f = fitBox.getBoundingClientRect();
    if (r.top >= f.top && r.bottom <= f.bottom && r.left >= f.left && r.right <= f.right) return;
    fitBox.scrollTo({
      top: fitBox.scrollTop + r.top - f.top - Math.max(8, (f.height - r.height) / 2),
      left: fitBox.scrollLeft + r.left - f.left - Math.max(8, (f.width - r.width) / 2),
      behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth",
    });
  }
  const rowKey = (el) => el?.closest?.(".row")?.dataset.key ?? null;
  ui.groups.addEventListener("focusin", (e) => { const key = rowKey(e.target); if (key) show(key, true); });
  ui.groups.addEventListener("focusout", (e) => { if (!rowKey(e.relatedTarget)) show(null); });
  ui.groups.addEventListener("pointerover", (e) => { const key = rowKey(e.target); if (key) show(key); });
  ui.groups.addEventListener("pointerleave", () => show(rowKey(document.activeElement)));
  ui.preview.addEventListener("pointerover", (e) => {
    ui.preview.classList.toggle("menu-hover", !!e.target.closest(".chip.model, .menu"));
  });
  ui.preview.addEventListener("pointerleave", () => ui.preview.classList.remove("menu-hover"));

  // Where no pointer hovers, the bar over the picture names what was pressed
  // for a moment; on a phone the hint then makes way for good.
  const hint = document.querySelector(".stage-bar .hint");
  let hintText = hint.textContent;
  let hintTimer = 0;
  function named(key) {
    if (!narrow.matches && !coarse.matches) return;
    clearTimeout(hintTimer);
    hint.textContent = `${label(key)[0]} · ${key}`;
    // A phone keeps the last name there; wider screens go back to the hint.
    if (!matchMedia("(max-width: 620px)").matches) hintTimer = setTimeout(() => { hint.textContent = hintText; }, 2500);
  }
  // Pressing the same part again steps out to the part around it (text,
  // then its row, then the panel), so a background a finger can't hit
  // alone is still in reach; after the outermost it starts over.
  let picked = null;
  ui.preview.addEventListener("click", (e) => {
    if (e.target.closest(".chip.model")) ui.preview.classList.toggle("menu-hover");
    let part = pick(e);
    if (!part) return;
    if (picked && picked.base === part.el && Date.now() - picked.at < 4000) {
      const out = picked.el.parentElement?.closest("[data-k]");
      if (out && ui.preview.contains(out)) part = { key: out.dataset.k, el: out };
      picked = { base: picked.base, el: part.el, at: Date.now() };
    } else {
      picked = { base: part.el, el: part.el, at: Date.now() };
    }
    goTo(part.key);
    named(part.key);
  });

  // The picture is drawn at 960px wide and scaled to the room it has. Pinned
  // over the colours on a narrow screen, it stays large enough to read and
  // scrolls within itself instead.
  if (/Mac|iPhone|iPad/.test(navigator.platform)) {
    $("save-keys").textContent = "⌘ S";
    $("download").title = "Download the theme file (⌘S)";
    $("download").setAttribute("aria-keyshortcuts", "Meta+S");
  }
  const fit = () => {
    // The scroll box's 2px padding each side holds the picked part's outline,
    // so the picture itself fits inside it.
    const box = $("fit");
    const pad = parseFloat(getComputedStyle(box).paddingLeft) + parseFloat(getComputedStyle(box).paddingRight);
    const room = box.clientWidth - pad;
    // On a wide screen the whole window fits the pane when that keeps it at
    // least nine tenths of its size; below that it keeps its width and
    // scrolls. Actual size draws it as Harlo does.
    const wide = Math.min(1.35, room / 960);
    const tall = (box.clientHeight - pad) / 740;
    const scale = actual ? 1
      : narrow.matches ? Math.min(1, Math.max(room / 960, 0.72))
      : Math.min(wide, Math.max(tall, Math.min(wide, 0.9)));
    ui.preview.style.zoom = String(+scale.toFixed(3));
  };
  let actual = false;
  $("actual").addEventListener("click", () => {
    actual = !actual;
    $("actual").setAttribute("aria-pressed", String(actual));
    fit();
  });
  new ResizeObserver(fit).observe($("fit"));
  // The picture's box comes wholly into view when it takes the keyboard.
  $("fit").addEventListener("focus", () => {
    const r = $("fit").getBoundingClientRect();
    if (r.bottom > innerHeight || r.top < head()) $("fit").scrollIntoView({ block: "nearest" });
  });
  narrow.addEventListener("change", fit);
  // The heights the sticky parts leave room for.
  new ResizeObserver(([e]) => document.body.style.setProperty("--dock", `${Math.ceil(e.borderBoxSize[0].blockSize)}px`)).observe($("dock"));
  new ResizeObserver(([e]) => document.body.style.setProperty("--stage", `${Math.ceil(e.borderBoxSize[0].blockSize)}px`)).observe(ui.tip.parentElement);

  /** The header's height. */
  const head = () => parseFloat(getComputedStyle(document.body).getPropertyValue("--head")) || 80;
  /** How far the page is from where the bar meets the header and the panes fill the window. */
  function undocked() {
    const work = document.querySelector(".work").getBoundingClientRect();
    return work.top - head() - $("dock").offsetHeight - 8;
  }
  // What the keyboard reaches is never left under what is pinned: the bar
  // on a wide screen, the picture on a narrow one.
  function padding() {
    // On a narrow screen the group's heading sticks under the picture too.
    const pinned = narrow.matches ? ui.tip.parentElement.offsetHeight + 44 : $("dock").offsetHeight;
    document.documentElement.style.scrollPaddingTop = `${head() + pinned + 12}px`;
  }
  // Tab on a narrow screen: what takes the keyboard ends between the pinned
  // picture (and its group's heading) and the bottom bar, even where the
  // browser's own scrolling leaves it under one of them (a sticky heading).
  let tabbing = false;
  addEventListener("keydown", (e) => { if (e.key === "Tab") tabbing = true; }, true);
  addEventListener("keyup", (e) => { if (e.key === "Tab") tabbing = false; }, true);
  ui.groups.closest(".editor").addEventListener("focusin", (e) => {
    if (!tabbing || !narrow.matches) return;
    requestAnimationFrame(() => {
      const r = e.target.getBoundingClientRect();
      const top = ui.tip.parentElement.getBoundingClientRect().bottom + (e.target.matches("summary") ? 0 : 44);
      const quick = $("quickbar");
      const floor = quick && !quick.hidden ? quick.getBoundingClientRect().top : innerHeight;
      if (r.bottom > floor - 8) window.scrollBy({ top: r.bottom - floor + 8, behavior: "instant" });
      else if (r.top < top + 4) window.scrollBy({ top: r.top - top - 4, behavior: "instant" });
    });
  });
  new ResizeObserver(padding).observe(ui.tip.parentElement);
  new ResizeObserver(padding).observe($("dock"));
  narrow.addEventListener("change", padding);
  // On a wide screen the wheel scrolls the intro away and stops where the
  // bar meets the header: over a pane it gets there first and only then
  // scrolls the pane; anywhere else it doesn't overshoot. At the top of a
  // pane, the wheel goes on up the page.
  window.addEventListener("wheel", (e) => {
    if (narrow.matches || e.ctrlKey || !e.deltaY) return;
    const dy = e.deltaY * (e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? innerHeight : 1);
    const pane = e.target instanceof Element ? e.target.closest(".work .editor, .work .fit") : null;
    const away = undocked();
    if (dy > 0 && away > 1 && (pane || dy > away)) {
      e.preventDefault();
      window.scrollBy({ top: Math.min(dy, away), behavior: "instant" });
    } else if (dy < 0 && pane && pane.scrollTop <= 0 && scrollY > 0) {
      e.preventDefault();
      window.scrollBy({ top: dy, behavior: "instant" });
    }
  }, { passive: false });

  // On a phone the theme's actions wait at the bottom once the bar's have
  // scrolled away.
  const phone = matchMedia("(max-width: 620px)");
  const quick = $("quickbar");
  let actionsSeen = true;
  const showQuick = () => {
    // Always on a phone, whose bar leaves Undo and Download to it; on a
    // wider narrow screen once the bar's own have scrolled away.
    const was = quick.hidden;
    quick.hidden = !(phone.matches || (narrow.matches && !actionsSeen));
    // Nor is anything left under it, and what the page says floats above it.
    const room = quick.hidden ? 0 : quick.offsetHeight + 12;
    document.documentElement.style.scrollPaddingBottom = room ? `${room + 12}px` : "";
    document.body.style.setProperty("--quick", `${room}px`);
    // It comes up as the page scrolls on, after the browser has brought what
    // took the keyboard into view; that is lifted clear of it.
    const focused = document.activeElement;
    if (was && !quick.hidden && focused instanceof Element && focused !== document.body && !focused.closest(".quickbar, .stage")) {
      const r = focused.getBoundingClientRect();
      const top = quick.getBoundingClientRect().top;
      // Only what it now covers: in sight above the bar's bottom, no taller than the room.
      if (r.height && r.top < innerHeight && r.bottom > top - 8 && r.top - (r.bottom - top + 8) > head()) {
        window.scrollBy({ top: r.bottom - top + 8, behavior: "instant" });
      }
    }
  };
  new IntersectionObserver(([e]) => { actionsSeen = e.isIntersecting; showQuick(); }, { rootMargin: "-64px 0px 0px 0px" })
    .observe(document.querySelector(".bar-group.actions"));
  phone.addEventListener("change", showQuick);
  narrow.addEventListener("change", showQuick);
  showQuick();
  // Pressing what the page says puts it away.
  ui.said.addEventListener("click", (e) => {
    if (narrow.matches && !e.target.closest("a, button")) { clearTimeout(saidTimer); ui.said.replaceChildren(); }
  });
  // The picture folds away to give the colours the room, and comes back.
  // A button goes down the picture to the Settings dialog, and back up.
  const below = $("below");
  const settings = document.querySelector(".hw.settings");
  const atSettings = () => settings.getBoundingClientRect().top < $("fit").getBoundingClientRect().bottom - 80;
  const seenBelow = () => {
    below.innerHTML = atSettings() ? 'The window <span aria-hidden="true">↑</span>' : 'Settings dialog <span aria-hidden="true">↓</span>';
  };
  $("fit").addEventListener("scroll", seenBelow, { passive: true });
  below.addEventListener("click", () => {
    const fit = $("fit");
    const top = atSettings() ? 0 : fit.scrollTop + settings.getBoundingClientRect().top - fit.getBoundingClientRect().top - 12;
    fit.scrollTo({ top, behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });
  });
  // On a phone what the picture shows waits behind View.
  let viewAt = 0;
  $("view").addEventListener("click", () => {
    const open = document.querySelector(".stage-bar").classList.toggle("open");
    $("view").setAttribute("aria-expanded", String(open));
    viewAt = scrollY;
  });
  // It closes again once the colours are scrolled, to give them the room.
  addEventListener("scroll", () => {
    const bar = document.querySelector(".stage-bar");
    if (bar.classList.contains("open") && !bar.contains(document.activeElement) && Math.abs(scrollY - viewAt) > 120) {
      bar.classList.remove("open");
      $("view").setAttribute("aria-expanded", "false");
    }
  }, { passive: true });
  $("fold").addEventListener("click", () => {
    const folded = document.querySelector(".stage").classList.toggle("folded");
    $("fold").setAttribute("aria-expanded", String(!folded));
    $("fold").textContent = folded ? "Show picture" : "Hide picture";
  });
  quick.addEventListener("click", (e) => {
    const b = e.target.closest("[data-proxy]");
    if (b) $(b.dataset.proxy).click();
  });
  if (matchMedia("(pointer: coarse)").matches) {
    hintText = "Tap a part to find its colour; drag to look around.";
    hint.textContent = hintText;
  }

  // ── Start ───────────────────────────────────────────────────────────

  build();
  let kept = null;
  try { kept = JSON.parse(localStorage.getItem(STORE)); } catch {}
  if (kept && kept.colors) {
    state = kept;
    last = snapshot();
    try {
      const steps = JSON.parse(localStorage.getItem(`${STORE}-undo`));
      if (Array.isArray(steps?.history)) history = steps.history.filter((s) => typeof s === "string");
      if (Array.isArray(steps?.future)) future = steps.future.filter((s) => typeof s === "string");
    } catch {}
    save();
    render();
    if (edited()) say(`${state.name}, as you left it. Start from another theme to begin again.`);
  } else {
    const first = DATA.themes.find((t) => t.id === "harlo-dark") || DATA.themes[0];
    state = from(first);
    last = snapshot();
    save();
    render();
  }
}
