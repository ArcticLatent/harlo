// The theme builder: a Harlo theme edited colour by colour, drawn on a
// picture of Harlo's window as it changes, checked the way Harlo checks it,
// and saved as the file Harlo imports (Settings → Appearance → Import).
// The bundled themes and the keys Harlo reads come from builder-themes.js.
"use strict";
{
  const DATA = window.HARLO_THEMES;
  const STORE = "harlo-theme-builder";
  const SYNTAX = ["comment", "keyword", "string", "function", "property", "type", "constant", "operator", "punctuation", "variable"];
  const ANSI = ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"];
  const TERMINAL = [...ANSI, ...ANSI.map((name) => `bright_${name}`)];
  const REQUIRED = new Map(DATA.keys);

  // What each colour is for, as the editor names it.
  const LABELS = {
    workspace: ["Workspace", "The chat and the editor."],
    sidebar: ["Sidebar", "The sidebar and the rails."],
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
    "icon.muted": ["Quiet icon", "The rails, a chip's icon."],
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
    "icon.selected": ["Icon, selected", "A check, the open rail button."],
    scrim: ["Shade", "Behind a dialog."],
    shadow: ["Shadow", "Under menus and dialogs."],
    "shadow.subtle": ["Light shadow", "Under cards and the composer."],
  };

  const GROUPS = [
    ["Surfaces", ["workspace", "sidebar", "well", "card", "chip", "composer", "dialog", "menu", "field", "control", "switch.off", "message.user"]],
    ["States", ["item.hover", "item.pressed", "item.selected"]],
    ["Actions", ["primary", "primary.hover", "primary.foreground", "accent", "accent.hover", "accent.foreground", "accent.subtle"]],
    ["Outlines", ["border.faint", "border.subtle", "border", "border.field", "border.control", "border.control.hover", "border.popover", "border.accent", "border.accent.hover", "focus"]],
    ["Text", ["text.strong", "text", "text.muted", "text.faint", "text.accent", "text.agent", "text.added", "text.removed"]],
    ["Icons and status", ["icon", "icon.muted", "success", "warning", "error", "info"]],
    ["Diffs", ["diff.added", "diff.removed", "diff.alt.added", "diff.alt.removed"]],
    ["Replies", ["markdown.heading", "markdown.strong", "markdown.emphasis", "markdown.code", "markdown.quote", "markdown.link"]],
    ["Code", SYNTAX.map((k) => `syntax.${k}`)],
    ["Terminal", TERMINAL.map((k) => `terminal.${k}`)],
    ["Left to Harlo", ["text.accent.selected", "text.added.selected", "text.removed.selected", "icon.selected", "scrim", "shadow", "shadow.subtle"],
      "Harlo makes these from the others when a theme leaves them empty."],
  ];

  // What Harlo checks, at its standard contrast: a colour that falls short
  // on what it's drawn on is moved until it reads.
  const PLAIN = ["workspace", "sidebar", "well", "card", "composer", "dialog", "menu"];
  const CHECKS = [
    ...["text.strong", "text", "text.muted", "text.faint", "text.accent", "text.agent", "text.added", "text.removed",
      "success", "warning", "error", "info", "markdown.heading", "markdown.strong", "markdown.emphasis",
      "markdown.code", "markdown.quote", "markdown.link"].map((k) => [k, 4.5, PLAIN]),
    ...["icon", "icon.muted", "focus", "border.accent", "border.field"].map((k) => [k, 3, PLAIN]),
    ["primary.foreground", 4.5, ["primary"]],
    ["accent.foreground", 4.5, ["accent"]],
  ];

  const $ = (id) => document.getElementById(id);
  const ui = {
    start: $("start"), name: $("name"), author: $("author"), groups: $("groups"), refs: $("refs"),
    find: $("find"), checks: $("checks"), preview: $("preview"), tip: $("tip"), said: $("said"),
    undo: $("undo"), redo: $("redo"), file: $("file"),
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
  /** `top` laid over the opaque `under`. */
  const over = (top, under) => {
    const mix = (a, b) => Math.round(b + (a - b) * top.a);
    return { r: mix(top.r, under.r), g: mix(top.g, under.g), b: mix(top.b, under.b), a: 1 };
  };
  const luminance = (c) => {
    const lift = (v) => { v /= 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; };
    return 0.2126 * lift(c.r) + 0.7152 * lift(c.g) + 0.0722 * lift(c.b);
  };
  const contrast = (a, b) => {
    const [x, y] = [luminance(a), luminance(b)];
    return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
  };

  // ── The theme ───────────────────────────────────────────────────────

  let state;
  let history = [];
  let future = [];

  /** The theme `t`, as a file gives it, in the builder's shape. */
  function from(t) {
    return {
      name: t.name || "My theme",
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

  /** What a complete theme gives that this one doesn't. */
  function missing() {
    return [
      ...DATA.keys.filter(([k, required]) => required && !color(state.colors[k])).map(([k]) => k),
      ...SYNTAX.filter((k) => !color(state.syntax[k])).map((k) => `syntax.${k}`),
      ...TERMINAL.filter((k) => !color(state.terminal[k])).map((k) => `terminal.${k}`),
    ];
  }

  // ── Undo, and keeping the work ──────────────────────────────────────

  const snapshot = () => JSON.stringify(state);
  let last = "";
  /** Keeps the theme as it is now, to come back to with Undo. */
  function commit() {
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
    last = from_.pop();
    state = JSON.parse(last);
    save();
    render();
  }
  function save() {
    try { localStorage.setItem(STORE, last); } catch {}
    ui.undo.disabled = !history.length;
    ui.redo.disabled = !future.length;
  }

  /** Starts over from `theme`; Undo goes back to what was there. */
  function load(theme, message) {
    state = from(theme);
    commit();
    render();
    if (message) say(message);
  }

  // ── The editor ──────────────────────────────────────────────────────

  const svg = (path) => `<svg viewBox="0 0 24 24" aria-hidden="true">${path}</svg>`;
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
    const palette = `<section class="group" data-group="palette">
      <h2>Palette</h2>
      <p class="note">Colours said once and used by name: write <code>$name</code>, or <code>$name/40</code> for it at 40%.</p>
      <div id="palette"></div>
      <button class="btn small ghost" type="button" id="add-colour">${svg('<path d="M12 5v14M5 12h14"/>')}Add a colour</button>
    </section>`;
    const groups = GROUPS.map(([title, keys, note]) => `<section class="group">
      <h2>${title}</h2>${note ? `<p class="note">${note}</p>` : ""}
      ${keys.map((key) => {
        const [name, what] = label(key);
        const id = `c-${key.replace(/\./g, "-")}`;
        return `<div class="row" data-key="${key}">
          <label class="sw" title="Pick a colour"><span></span><input type="color" tabindex="-1" aria-label="Pick ${escape(name)}"></label>
          <div class="nm"><label for="${id}">${escape(name)}</label><code>${key}</code>${what ? `<small>${escape(what)}</small>` : ""}</div>
          <input class="val input mono" id="${id}" list="refs" spellcheck="false" autocomplete="off"
            ${REQUIRED.get(key) === false ? 'placeholder="Made by Harlo"' : ""}>
          <p class="warn" hidden></p>
        </div>`;
      }).join("")}
    </section>`).join("");
    ui.groups.innerHTML = palette + groups;

    ui.groups.addEventListener("input", (e) => {
      const row = e.target.closest(".row");
      if (row && e.target.matches(".val")) {
        set(row.dataset.key, e.target.value);
        paint();
      } else if (row && e.target.type === "color") {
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
    ui.groups.addEventListener("change", () => commit());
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
    });
  }

  /** A change to a palette colour's name or value. */
  function paletteInput(e) {
    const row = e.target.closest(".prow");
    const at = Number(row.dataset.at);
    const entry = state.palette[at];
    if (e.target.matches(".pname")) {
      const name = e.target.value.trim().replace(/[^\w-]/g, "");
      const old = entry[0];
      if (!name || state.palette.some(([n], i) => n === name && i !== at)) {
        e.target.setAttribute("aria-invalid", "true");
        return;
      }
      e.target.removeAttribute("aria-invalid");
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

  /** Removes palette colour `at`; its uses keep its colour, written out. */
  function removeColour(at) {
    const [name, value] = state.palette[at];
    const base = hex(value);
    for (const table of [state.colors, state.syntax, state.terminal]) {
      for (const k of Object.keys(table)) {
        const m = new RegExp(`^\\$${name.replace(/[-]/g, "\\-")}(?:/(\\d+))?$`).exec(table[k]);
        if (m && base) table[k] = m[1] ? toHex({ ...base, a: Number(m[1]) / 100 }, true) : toHex(base, base.a < 1);
      }
    }
    state.palette.splice(at, 1);
    commit();
    render();
  }

  function fillPalette() {
    $("palette").innerHTML = state.palette.map(([name, value], at) => `<div class="prow" data-at="${at}">
      <label class="sw" title="Pick a colour"><span></span><input type="color" tabindex="-1" aria-label="Pick ${escape(name)}"></label>
      <input class="pname input mono" value="${escape(name)}" aria-label="Name" spellcheck="false" autocomplete="off">
      <input class="pval input mono" value="${escape(value)}" aria-label="${escape(name)}'s colour" spellcheck="false" autocomplete="off">
      <button class="icon-btn premove" type="button" aria-label="Remove ${escape(name)}" title="Remove">${svg('<path d="M6 6l12 12M18 6 6 18"/>')}</button>
    </div>`).join("");
    for (const row of $("palette").children) {
      const c = hex(state.palette[row.dataset.at][1]);
      if (c) {
        row.querySelector(".sw span").style.background = css(c);
        row.querySelector("input[type=color]").value = toHex(c, false);
      }
    }
  }

  function fillRefs() {
    ui.refs.innerHTML = state.palette.map(([name]) => `<option value="$${escape(name)}">`).join("");
  }

  /** Each row's value and swatch, from the theme. */
  function fillRows() {
    for (const row of ui.groups.querySelectorAll(".row")) {
      const key = row.dataset.key;
      const input = row.querySelector(".val");
      if (document.activeElement !== input) input.value = get(key);
    }
  }

  /** Everything, from the theme. */
  function render() {
    ui.name.value = state.name;
    ui.author.value = state.author;
    for (const b of document.querySelectorAll("[data-appearance]")) {
      b.setAttribute("aria-checked", String(b.dataset.appearance === state.appearance));
    }
    ui.start.value = state.start && DATA.themes.some((t) => t.id === state.start) ? state.start : "";
    fillPalette();
    fillRefs();
    fillRows();
    paint();
  }

  // ── The picture of the window ───────────────────────────────────────

  /** The colours the preview uses: given, or made as Harlo would for the few it may. */
  function resolved() {
    const out = {};
    for (const [k] of DATA.keys) out[k] = color(state.colors[k]);
    for (const k of SYNTAX) out[`syntax.${k}`] = color(state.syntax[k]);
    for (const k of TERMINAL) out[`terminal.${k}`] = color(state.terminal[k]);
    const dark = state.appearance === "dark";
    const page = out.workspace || hex(dark ? "#1c1c1f" : "#fafafa");
    const text = out.text || hex(dark ? "#e4e4e7" : "#27272a");
    out.workspace = page;
    out.text = text;
    const or = (k, fallback) => { if (!out[k]) out[k] = fallback; };
    or("text.strong", text);
    or("text.muted", { ...text, a: 0.72 });
    or("text.faint", { ...text, a: 0.54 });
    for (const k of PLAIN.concat(["field", "control", "chip", "message.user"])) or(k, page);
    or("accent", hex(dark ? "#6aa7ec" : "#2f6fd0"));
    or("primary", out.accent);
    or("text.accent", out.accent);
    or("text.accent.selected", out["text.accent"]);
    or("text.added.selected", out["text.added"]);
    or("text.removed.selected", out["text.removed"]);
    or("icon", text);
    or("icon.selected", out.icon);
    const shade = (a) => (dark ? { r: 0, g: 0, b: 0, a } : { ...over({ ...out["text.strong"], a: 0.5 }, { r: 0, g: 0, b: 0, a: 1 }), a });
    or("scrim", shade(dark ? 0.55 : 0.26));
    or("shadow", shade(dark ? 0.45 : 0.18));
    or("shadow.subtle", shade(dark ? 0.3 : 0.1));
    for (const k of Object.keys(out)) or(k, { ...text, a: 0.5 });
    return out;
  }

  let diff = "first";

  /** Gives the preview the theme's colours, and checks what must read. */
  function paint() {
    const c = resolved();
    const s = ui.preview.style;
    for (const [k, v] of Object.entries(c)) s.setProperty(`--${k.replace(/\./g, "-")}`, css(v));
    const [added, removed] = diff === "alt" ? ["diff.alt.added", "diff.alt.removed"] : ["diff.added", "diff.removed"];
    s.setProperty("--line-added", css(c[added]));
    s.setProperty("--line-removed", css(c[removed]));
    ui.preview.dataset.mode = state.appearance;
    for (const row of ui.groups.querySelectorAll(".row")) {
      const given = color(get(row.dataset.key));
      const sw = row.querySelector(".sw span");
      sw.style.background = given ? css(given) : "";
      sw.parentElement.classList.toggle("empty", !given);
      if (given) row.querySelector("input[type=color]").value = toHex(given, false);
      const value = get(row.dataset.key);
      row.querySelector(".val").toggleAttribute("aria-invalid", value !== "" && !given);
    }
    check(c);
  }

  /** Marks each colour that falls short of what Harlo needs, and sums them up. */
  function check(c) {
    const short = [];
    for (const row of ui.groups.querySelectorAll(".row")) {
      const warn = row.querySelector(".warn");
      const value = get(row.dataset.key);
      warn.hidden = true;
      if (value !== "" && !color(value)) {
        warn.hidden = false;
        warn.className = "warn bad";
        warn.textContent = value.startsWith("$")
          ? "Not in the palette. Write $name, or $name/40 for it at 40%."
          : "Not a colour. Write #rrggbb, #rrggbbaa, or $name from the palette.";
      }
    }
    for (const [key, least, grounds] of CHECKS) {
      if (!state.colors[key] || !color(state.colors[key])) continue;
      let worst = null;
      for (const g of grounds) {
        const ground = over(c[g], c.workspace);
        const ratio = contrast(over(c[key], ground), ground);
        if (ratio < least - 0.005 && (!worst || ratio < worst.ratio)) worst = { ratio, on: g };
      }
      if (!worst) continue;
      short.push(key);
      const warn = ui.groups.querySelector(`.row[data-key="${key}"] .warn`);
      warn.hidden = false;
      warn.className = "warn";
      warn.textContent = `${worst.ratio.toFixed(1)}:1 on ${label(worst.on)[0].toLowerCase()}, under the ${least}:1 it needs: Harlo will move it until it reads.`;
    }
    const gaps = missing();
    const lines = [];
    if (short.length) {
      lines.push(`<p class="check warn-line">${svg('<path d="M12 9v4M12 17h.01"/><path d="M10.3 3.9 1.8 18a2 2 0 0 0 1.7 3h17a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0Z"/>')}
        <span>${short.length === 1 ? "One colour falls" : `${short.length} colours fall`} short of the contrast Harlo needs; it will adjust ${short.length === 1 ? "it" : "them"}:
        ${short.map((k) => `<a href="#" data-goto="${k}">${escape(label(k)[0])}</a>`).join(", ")}.</span></p>`);
    }
    if (gaps.length) {
      lines.push(`<p class="check">${svg('<circle cx="12" cy="12" r="9"/><path d="M12 8h.01M11 12h1v4h1"/>')}
        <span>${gaps.length === 1 ? "One colour is" : `${gaps.length} colours are`} empty; Harlo makes ${gaps.length === 1 ? "it" : "them"} from the others:
        ${gaps.slice(0, 6).map((k) => `<a href="#" data-goto="${k}">${escape(label(k)[0])}</a>`).join(", ")}${gaps.length > 6 ? "…" : ""}.</span></p>`);
    }
    if (!lines.length) {
      lines.push(`<p class="check fine">${svg('<path d="m5 12 5 5 9-10"/>')}<span>Every colour is given, and all of it reads.</span></p>`);
    }
    ui.checks.innerHTML = lines.join("");
  }

  /** Brings `key`'s row into view and puts the keyboard on its value. */
  function goTo(key) {
    const row = ui.groups.querySelector(`.row[data-key="${CSS.escape(key)}"]`);
    if (!row) return;
    ui.find.value = "";
    filter("");
    row.scrollIntoView({ block: "center", behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });
    row.classList.remove("flash");
    void row.offsetWidth;
    row.classList.add("flash");
    row.querySelector(".val").focus({ preventScroll: true });
  }

  function filter(text) {
    const needle = text.trim().toLowerCase();
    for (const group of ui.groups.querySelectorAll(".group")) {
      let any = false;
      for (const row of group.querySelectorAll(".row, .prow")) {
        const hit = !needle || row.textContent.toLowerCase().includes(needle)
          || (row.dataset.key || "").includes(needle);
        row.hidden = !hit;
        any ||= hit;
      }
      group.hidden = !any && !!needle;
    }
  }

  // ── Opening and saving files ────────────────────────────────────────

  /** `text` without comments or trailing commas, as Harlo reads it. */
  function jsonc(text) {
    let out = "";
    for (let i = 0; i < text.length;) {
      if (text[i] === '"') {
        let j = i + 1;
        while (j < text.length && text[j] !== '"') j += text[j] === "\\" ? 2 : 1;
        out += text.slice(i, j + 1);
        i = j + 1;
      } else if (text.startsWith("//", i)) {
        const end = text.indexOf("\n", i);
        i = end < 0 ? text.length : end;
      } else if (text.startsWith("/*", i)) {
        const end = text.indexOf("*/", i + 2);
        i = end < 0 ? text.length : end + 2;
      } else {
        out += text[i++];
      }
    }
    return JSON.parse(out.replace(/,(\s*[}\]])/g, "$1"));
  }

  function open(text, name) {
    let theme;
    try {
      theme = jsonc(text);
    } catch (e) {
      say(`${name} isn't JSON: ${e.message}`, true);
      return;
    }
    if (theme && Array.isArray(theme.themes)) {
      say(`${name} is a family of Zed themes. Import it in Harlo (Settings → Appearance → Import), then Export there to change it here.`, true);
      return;
    }
    if (!theme || typeof theme.colors !== "object" || !theme.name) {
      say(`${name} isn't a Harlo theme: it has no name or no colors.`, true);
      return;
    }
    load(theme, `Opened ${theme.name}. Undo goes back.`);
  }

  function say(text, bad = false) {
    ui.said.textContent = text;
    ui.said.classList.toggle("bad", bad);
  }

  // ── Wiring ──────────────────────────────────────────────────────────

  ui.start.innerHTML = `<option value="" disabled>Your own</option>` + ["dark", "light"].map((mode) =>
    `<optgroup label="${mode === "dark" ? "Dark" : "Light"}">${DATA.themes.filter((t) => t.appearance === mode)
      .map((t) => `<option value="${t.id}">${escape(t.name)}</option>`).join("")}</optgroup>`).join("");
  ui.start.addEventListener("change", () => {
    const theme = DATA.themes.find((t) => t.id === ui.start.value);
    if (theme) load(theme, `Started from ${theme.name}. Undo goes back.`);
  });

  ui.name.addEventListener("input", () => { state.name = ui.name.value; save(); });
  ui.author.addEventListener("input", () => { state.author = ui.author.value; save(); });
  ui.name.addEventListener("change", commit);
  ui.author.addEventListener("change", commit);
  for (const b of document.querySelectorAll("[data-appearance]")) {
    b.addEventListener("click", () => { state.appearance = b.dataset.appearance; commit(); render(); });
  }
  for (const b of document.querySelectorAll("[data-diff]")) {
    b.addEventListener("click", () => {
      diff = b.dataset.diff;
      for (const o of document.querySelectorAll("[data-diff]")) o.setAttribute("aria-checked", String(o === b));
      paint();
    });
  }
  // Arrow keys move along a group of radio buttons.
  for (const group of document.querySelectorAll(".segmented")) {
    group.addEventListener("keydown", (e) => {
      if (!["ArrowLeft", "ArrowRight"].includes(e.key)) return;
      const all = [...group.querySelectorAll("button")];
      const next = all[(all.indexOf(document.activeElement) + (e.key === "ArrowRight" ? 1 : all.length - 1)) % all.length];
      next.focus();
      next.click();
    });
  }

  ui.undo.addEventListener("click", () => step(true));
  ui.redo.addEventListener("click", () => step(false));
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
    const name = `${slug(state.name)}.json`;
    const url = URL.createObjectURL(new Blob([file()], { type: "application/json" }));
    const a = Object.assign(document.createElement("a"), { href: url, download: name });
    document.body.append(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
    const gaps = missing().length;
    say(`Downloaded ${name}. In Harlo: Settings → Appearance → Import.${gaps ? ` Harlo makes the ${gaps === 1 ? "colour" : `${gaps} colours`} left empty.` : ""}`);
  });
  $("copy").addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(file());
      say("Copied the theme file. Save it as a .json file to import it in Harlo.");
    } catch {
      say("This browser didn't allow copying. Download the file instead.", true);
    }
  });

  ui.find.addEventListener("input", () => filter(ui.find.value));
  ui.checks.addEventListener("click", (e) => {
    const link = e.target.closest("[data-goto]");
    if (link) { e.preventDefault(); goTo(link.dataset.goto); }
  });

  // The preview: the pointer names a part's colour; pressing it finds it.
  ui.preview.addEventListener("pointermove", (e) => {
    const part = e.target.closest("[data-k]");
    for (const old of ui.preview.querySelectorAll(".lit")) old.classList.remove("lit");
    if (!part) { ui.tip.hidden = true; return; }
    part.classList.add("lit");
    const [name] = label(part.dataset.k);
    ui.tip.textContent = `${name} · ${part.dataset.k}`;
    ui.tip.hidden = false;
    const stage = ui.tip.parentElement.getBoundingClientRect();
    ui.tip.style.left = `${Math.min(e.clientX - stage.left + 14, stage.width - ui.tip.offsetWidth - 8)}px`;
    ui.tip.style.top = `${e.clientY - stage.top + 18}px`;
  });
  ui.preview.addEventListener("pointerleave", () => {
    ui.tip.hidden = true;
    for (const old of ui.preview.querySelectorAll(".lit")) old.classList.remove("lit");
  });
  ui.preview.addEventListener("click", (e) => {
    const part = e.target.closest("[data-k]");
    if (part) goTo(part.dataset.k);
  });

  // The picture is drawn at 960px wide and scaled to the room it has.
  const fit = () => {
    const room = ui.preview.parentElement.clientWidth;
    const scale = Math.min(1.35, room / 960);
    ui.preview.style.transform = `scale(${scale})`;
    ui.preview.parentElement.style.setProperty("--fit", `${ui.preview.offsetHeight * scale}px`);
  };
  new ResizeObserver(fit).observe(ui.preview.parentElement);

  // ── Start ───────────────────────────────────────────────────────────

  build();
  let kept = null;
  try { kept = JSON.parse(localStorage.getItem(STORE)); } catch {}
  if (kept && kept.colors) {
    state = kept;
    last = snapshot();
    save();
    render();
    say("Your theme from last time. Start from another theme to begin again.");
  } else {
    const first = DATA.themes.find((t) => t.id === "kanagawa-dragon") || DATA.themes[0];
    state = from(first);
    last = snapshot();
    save();
    render();
  }
}
