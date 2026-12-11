// How Harlo makes every colour it draws from what a theme file gives: the
// colours a theme leaves out are made from the others, and what must read
// is moved until it does. It follows harlo-core's theme code step for step
// (crates/harlo-core/src/theme.rs and theme/semantic.rs), and harlo-core's
// tests run it on every bundled theme and compare, so the theme builder's
// picture is the window Harlo draws.
//
// Colours here are {r, g, b, a}, each from 0 to 1. Nothing here touches the
// page: it runs in the browser and under node alike.
(function (root) {
  "use strict";

  // ── Harlo's numbers (theme.rs, then semantic.rs) ─────────────────────

  const WELL_STEP = 0.03;
  const CONTROL_FILL = 0.03;
  const FIELD_FILL = 0.55;
  const CONTROL_CONTRAST = 1.3;
  const MOST_CONTRAST = 21;
  const SWITCH_CONTRAST = 1.45;
  const SCRIM = [0.55, 0.26];
  const SHADOW = [0.45, 0.18];
  const SHADOW_WEAK = [0.3, 0.1];
  const LIGHT_SHADE = 0.5;
  const SELECTED_WASH = 0.14;
  const LEGIBLE_STEP = 0.01;
  const LEGIBLE_STEPS = 100;
  const GAMUT_STEPS = 20;
  const GAMUT_SLACK = 0.002;
  const FOCUS_CONTRAST = 3;
  const HOVER_WASH = 0.08;
  const ACTIVE_WASH = 0.14;
  const FILL_HOVER = 0.15;
  const PROMPT_TINT = 0.075;
  const WEAK_FILL = 0.2;
  const SPARE = 0.05;
  const READABLE_STEPS = 10;
  const STANDARD = { body: 4.5, text: 4.5, secondary: 4.5, faint: 4.5, icons: 3 };
  const MORE = { body: 7, text: 7, secondary: 6, faint: 4.5, icons: 4.5 };

  const MADE_MUTED = 0.72;
  const MADE_FAINT = 0.75;
  const MADE_BORDER = 0.2;
  const QUIETER = 0.6;
  const EDGE_HOVER = 0.3;
  const MADE_FILL = 0.08;
  const WASH_KEEPS = 0.85;
  const WASH_STEPS = 20;
  const KEPT_SPARE = 0.02;
  const NEUTRAL = {
    dark: { page: "#1c1c1f", text: "#e4e4e7", accent: "#6aa7ec", success: "#6cc070", warning: "#e0b84c", error: "#f07a72" },
    light: { page: "#fafafa", text: "#27272a", accent: "#2f6fd0", success: "#2f7d32", warning: "#8a6500", error: "#c2372e" },
  };

  // ── Colours (Rgba) ───────────────────────────────────────────────────

  const BLACK = { r: 0, g: 0, b: 0, a: 1 };
  const WHITE = { r: 1, g: 1, b: 1, a: 1 };
  const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));
  // Harlo keeps colours in 32-bit floats; so does this where it changes
  // the colour Harlo ends up with.
  const f32 = Math.fround;

  /** `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`, or null. */
  function parse(text) {
    const m = /^#([0-9a-f]{3,4}|[0-9a-f]{6}|[0-9a-f]{8})$/i.exec(text);
    if (!m) return null;
    const d = m[1];
    const w = d.length <= 4 ? 1 : 2;
    const at = (i) => f32(parseInt(d.slice(i * w, (i + 1) * w), 16) * (w === 1 ? 17 : 1) / 255);
    return { r: at(0), g: at(1), b: at(2), a: d.length === 4 || d.length === 8 ? at(3) : 1 };
  }

  /** `#rrggbb`, or `#rrggbbaa` when translucent, as Harlo writes a colour. */
  function format(c) {
    const byte = (v) => Math.round(f32(clamp(v, 0, 1) * 255)).toString(16).padStart(2, "0");
    return `#${byte(c.r)}${byte(c.g)}${byte(c.b)}${c.a < 1 ? byte(c.a) : ""}`;
  }

  const alpha = (c, a) => ({ ...c, a: f32(a) });
  /** `amount` of `top` mixed into `base`, opaque. */
  const over = (top, base, amount) => {
    amount = f32(amount);
    const mix = (t, b) => f32(b + f32(f32(t - b) * amount));
    return { r: mix(top.r, base.r), g: mix(top.g, base.g), b: mix(top.b, base.b), a: 1 };
  };
  const linear = (v) => { v = clamp(v, 0, 1); return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; };
  const luminance = (c) => 0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b);
  /** WCAG's contrast ratio; opacity is ignored. */
  function contrast(x, y) {
    const [a, b] = [luminance(x), luminance(y)];
    return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
  }

  function oklab(c) {
    const [red, green, blue] = [linear(c.r), linear(c.g), linear(c.b)];
    const long = Math.cbrt(0.41222146 * red + 0.53633255 * green + 0.051445995 * blue);
    const medium = Math.cbrt(0.2119035 * red + 0.6806995 * green + 0.10739696 * blue);
    const short = Math.cbrt(0.08830246 * red + 0.28171885 * green + 0.6299787 * blue);
    return [
      0.21045426 * long + 0.7936178 * medium - 0.004072047 * short,
      1.9779985 * long - 2.4285922 * medium + 0.4505937 * short,
      0.025904037 * long + 0.78277177 * medium - 0.80867577 * short,
    ];
  }
  function lightOf([l, gr, by]) {
    const long = (l + 0.39633778 * gr + 0.21580376 * by) ** 3;
    const medium = (l - 0.105561346 * gr - 0.06385417 * by) ** 3;
    const short = (l - 0.08948418 * gr - 1.2914855 * by) ** 3;
    return [
      4.0767417 * long - 3.3077116 * medium + 0.23096994 * short,
      -1.268438 * long + 2.6097574 * medium - 0.34131938 * short,
      -0.0041960863 * long - 0.7034186 * medium + 1.7076147 * short,
    ];
  }
  function fromOklab(lab) {
    const encoded = (v) => { v = clamp(v, 0, 1); return v <= 0.0031308 ? 12.92 * v : 1.055 * v ** (1 / 2.4) - 0.055; };
    const [r, g, b] = lightOf(lab);
    return { r: encoded(r), g: encoded(g), b: encoded(b), a: 1 };
  }
  /** `c`'s hue at Oklab `lightness`, as strong as a screen can show it. */
  function atLightness(c, lightness) {
    const [, gr, by] = oklab(c);
    for (let n = 0; n <= GAMUT_STEPS; n++) {
      const keep = 1 - n / GAMUT_STEPS;
      const lab = [lightness, gr * keep, by * keep];
      if (lightOf(lab).every((v) => v >= -GAMUT_SLACK && v <= 1 + GAMUT_SLACK)) return fromOklab(lab);
    }
    return fromOklab([lightness, 0, 0]);
  }
  /** `c` `step` lighter (darker below zero) in Oklab. */
  function lit(c, step) {
    const [l, gr, by] = oklab(c);
    return fromOklab([clamp(l + step, 0, 1), gr, by]);
  }

  // ── How colours are moved (theme.rs) ─────────────────────────────────

  const washed = (wash, surfaces) => surfaces.map((s) => over(wash, s, wash.a));
  const grounds = (surfaces, washes) => surfaces.concat(...washes.map((w) => washed(w, surfaces)));

  /** `color` moved towards `toward` in tenths until it reads on all of `against`. */
  function readable(color, toward, min, against) {
    const reads = (c) => against.every((b) => contrast(c, b) >= min);
    if (reads(color)) return color;
    for (let step = 1; step <= READABLE_STEPS; step++) {
      const c = over(toward, color, step / READABLE_STEPS);
      if (reads(c)) return c;
    }
    return toward;
  }

  /** `color` held within `[lo, hi]` of what it is drawn `on`. */
  function toned(color, toward, on, lo, hi) {
    if (!on.length) return color;
    const first = on[0];
    const steps = (from, to) => Array.from({ length: READABLE_STEPS * 2 + 1 }, (_, s) => over(to, from, s / (READABLE_STEPS * 2)));
    const near = steps(color, first).find((c) => contrast(c, first) <= hi) || first;
    return steps(near, toward).find((c) => on.every((u) => contrast(c, u) >= lo)) || toward;
  }

  /** `color`, or its lightness moved away from the surfaces until `reads`. */
  function shifted(color, mode, reads) {
    color = alpha(color, 1);
    if (reads(color)) return color;
    const [l] = oklab(color);
    const [step, end] = mode === "dark" ? [LEGIBLE_STEP, WHITE] : [-LEGIBLE_STEP, BLACK];
    for (let n = 1; n <= LEGIBLE_STEPS; n++) {
      const c = atLightness(color, clamp(l + step * n, 0, 1));
      if (reads(c)) return c;
    }
    return end;
  }
  const legible = (color, min, against, mode) => shifted(color, mode, (c) => against.every((b) => contrast(c, b) >= min));

  /** The text for `fills`: the page's colour or the text's, else black or white. */
  function onFills(fills, background, brightest, min) {
    const least = (c) => Math.min(...fills.map((f) => contrast(c, f)));
    const best = (a, b) => (least(a) >= least(b) ? a : b);
    return [best(background, brightest), best(BLACK, WHITE)].find((c) => least(c) >= min) || null;
  }

  // ── A theme's colours (semantic.rs) ──────────────────────────────────

  /**
   * What each of a file's keys sets, by Harlo's names for its colours:
   * `colors` from `keys` ([name, required, tokens]), then code and the
   * terminal.
   */
  function style(theme, keys) {
    const palette = new Map(Object.entries(theme.palette || {}).map(([k, v]) => [k, parse(v)]));
    const written = (value) => {
      if (typeof value !== "string") return null;
      if (!value.startsWith("$")) return parse(value);
      const [name, percent] = value.slice(1).split("/");
      const c = palette.get(name);
      if (!c) return null;
      if (percent === undefined) return c;
      if (!/^\d{1,3}$/.test(percent) || Number(percent) > 100) return null;
      return alpha(c, Number(percent) / 100);
    };
    const out = new Map();
    const tokens = new Map(keys.map(([k, , t]) => [k, t]));
    for (const [k, v] of Object.entries(theme.colors || {})) {
      const c = written(v);
      if (c && tokens.has(k)) for (const t of tokens.get(k)) out.set(t, c);
    }
    for (const [k, v] of Object.entries(theme.syntax || {})) { const c = written(v); if (c) out.set(`syntax-${k}`, c); }
    for (const [k, v] of Object.entries(theme.terminal || {})) { const c = written(v); if (c) out.set(`terminal-${k.replace(/_/g, "-")}`, c); }
    return out;
  }

  const surfaces = (t) => ["background-base", "background-stronger", "surface-inset-base", "surface-raised-base",
    "surface-composer", "surface-dialog", "surface-menu"].map((k) => t[k]);

  /** Every colour as the theme gives it, or as made where it gives none. */
  function given(s, mode, look) {
    const needs = look.needs;
    const dark = mode === "dark";
    const byMode = ([d, l]) => (dark ? d : l);
    const neutral = NEUTRAL[mode];
    const fixed = (h) => parse(h) || WHITE;
    const e = (token) => s.get(token) || null;
    const or = (token, made) => e(token) || (typeof made === "function" ? made() : made);

    const page = or("background-base", () => fixed(neutral.page));
    const text = or("text-base", () => fixed(neutral.text));
    const strong = or("text-strong", text);
    const step = dark ? WELL_STEP : -WELL_STEP;
    const side = or("background-stronger", page);
    const raised = or("surface-raised-base", () => lit(page, step));
    const well = or("surface-inset-base", () => lit(page, -step));
    const composer = or("surface-composer", raised);
    const dialog = or("surface-dialog", raised);
    const menu = or("surface-menu", raised);
    const fill = or("surface-raised-strong", () => over(text, page, MADE_FILL));
    const plain = [page, side, well, raised, composer, dialog, menu];

    const accent = or("surface-interactive-base", () => fixed(neutral.accent));
    const primary = or("surface-brand-base", accent);
    const hoverWash = or("surface-base-hover", alpha(text, HOVER_WASH));
    const activeWash = or("surface-base-active", alpha(text, ACTIVE_WASH));
    const selectedWash = or("surface-selected", alpha(accent, SELECTED_WASH));
    const controlWash = or("surface-control", alpha(text, CONTROL_FILL));
    const flat = grounds(plain, [hoverWash, controlWash]);
    const selected = washed(selectedWash, plain);
    const held = washed(activeWash, plain);
    const items = flat.concat(selected);
    const chosen = selected.concat(held);

    const muted = or("text-weak", () => readable(over(text, page, MADE_MUTED), text, needs.secondary, items));
    const faint = or("text-weaker", () => readable(over(muted, page, MADE_FAINT), muted, needs.faint, plain));
    const accentText = or("text-interactive-base", accent);
    const agent = or("text-accent", accentText);

    const border = or("border-base", () => over(text, page, MADE_BORDER));
    const borderWeak = or("border-weak-base", () => over(border, page, QUIETER));
    const borderControl = or("border-control", border);
    const focus = or("border-interactive-focus", accent);

    const error = or("icon-critical-base", () => fixed(neutral.error));
    const warning = or("icon-warning-base", () => fixed(neutral.warning));
    const success = or("icon-success-base", () => fixed(neutral.success));
    const info = or("icon-info-base", accentText);
    const ownDiff = look.diff !== "alt";
    const forDiff = (token) => (ownDiff ? e(token) : null);
    const [added, removed] = ownDiff
      ? [or("diff-added", success), or("diff-removed", error)]
      : [or("diff-alt-added", info), or("diff-alt-removed", warning)];
    const addedText = forDiff("text-added") || added;
    const removedText = forDiff("text-removed") || removed;

    const hovered = (f) => over(text, f, FILL_HOVER);
    const accentHover = or("surface-interactive-hover", () => hovered(accent));
    const primaryHover = or("surface-brand-hover", () => hovered(primary));
    const ink = (f, h) => onFills([f, h], page, text, needs.text)
      || (contrast(BLACK, f) >= contrast(WHITE, f) ? BLACK : WHITE);

    const shade = dark ? BLACK : over(BLACK, text, LIGHT_SHADE);

    const t = {
      "background-base": page,
      "background-stronger": side,
      "surface-inset-base": well,
      "surface-raised-base": raised,
      "surface-raised-strong": fill,
      "surface-composer": composer,
      "surface-dialog": dialog,
      "surface-menu": menu,
      "surface-field": or("surface-field", alpha(page, FIELD_FILL)),
      "surface-control": controlWash,
      "surface-switch": or("surface-switch", border),
      "surface-prompt": or("surface-prompt", () => over(accent, page, PROMPT_TINT)),
      "surface-panel": or("surface-panel", () => page),
      "surface-bar": or("surface-bar", () => page),
      "surface-base-hover": hoverWash,
      "surface-base-active": activeWash,
      "surface-brand-base": primary,
      "surface-brand-hover": primaryHover,
      "surface-interactive-base": accent,
      "surface-interactive-hover": accentHover,
      "surface-interactive-weak": or("surface-interactive-weak", () => over(accent, page, WEAK_FILL)),
      "surface-selected": selectedWash,
      "border-weaker-base": or("border-weaker-base", () => over(borderWeak, page, QUIETER)),
      "border-weak-base": borderWeak,
      "border-base": border,
      "border-input": or("border-input", border),
      "border-control": borderControl,
      "border-control-hover": or("border-control-hover", () => over(text, borderControl, EDGE_HOVER)),
      "border-card": or("border-card", border),
      "scrim": or("scrim", alpha(shade, byMode(SCRIM))),
      "shadow-base": or("shadow-base", alpha(shade, byMode(SHADOW))),
      "shadow-weak": or("shadow-weak", alpha(shade, byMode(SHADOW_WEAK))),
      "text-strong": strong,
      "text-base": text,
      "text-weak": muted,
      "text-weaker": faint,
      "text-interactive-base": accentText,
      "text-interactive-selected": or("text-interactive-selected", () => legible(accentText, needs.text, items, mode)),
      "text-accent": agent,
      "text-added": addedText,
      "text-removed": removedText,
      "text-added-selected": forDiff("text-added-selected") || legible(addedText, needs.text, chosen, mode),
      "text-removed-selected": forDiff("text-removed-selected") || legible(removedText, needs.text, chosen, mode),
      "text-on-brand-base": or("text-on-brand-base", () => ink(primary, primaryHover)),
      "text-on-interactive-base": or("text-on-interactive-base", () => ink(accent, accentHover)),
      "border-interactive-base": or("border-interactive-base", focus),
      "border-interactive-hover": or("border-interactive-hover", accent),
      "border-interactive-focus": focus,
      "accent-base": or("accent-base", agent),
      "icon-base": or("icon-base", text),
      "icon-weak-base": or("icon-weak-base", muted),
      "icon-selected": or("icon-selected", strong),
      "icon-success-base": success,
      "icon-warning-base": warning,
      "icon-critical-base": error,
      "diff-added": added,
      "diff-removed": removed,
      "icon-info-base": info,
      "markdown-heading": or("markdown-heading", strong),
      "markdown-strong": or("markdown-strong", strong),
      "markdown-emph": or("markdown-emph", text),
      "markdown-code": or("markdown-code", agent),
      "markdown-quote": or("markdown-quote", muted),
      "markdown-link": or("markdown-link", accentText),
    };
    madeCode(s, mode, t);
    return t;
  }

  /**
   * Sets the code and terminal colours `s` gives, and makes the ones it
   * leaves out from `t`'s text and status colours.
   */
  function madeCode(s, mode, t) {
    const dark = mode === "dark";
    const text = t["text-base"];
    const code = (kind) => s.get(`syntax-${kind}`) || text;
    const ansi = (name, made) => s.get(`terminal-${name}`) || made;
    const [black, white] = dark ? [t["surface-raised-strong"], text] : [text, t["surface-raised-strong"]];
    const red = ansi("red", t["icon-critical-base"]);
    const green = ansi("green", t["icon-success-base"]);
    const yellow = ansi("yellow", t["icon-warning-base"]);
    const blue = ansi("blue", t["icon-info-base"]);
    const magenta = ansi("magenta", t["text-accent"]);
    const cyan = ansi("cyan", t["icon-info-base"]);
    const extreme = dark ? WHITE : t["background-base"];
    t["syntax-comment"] = s.get("syntax-comment") || t["text-weaker"];
    for (const k of ["keyword", "string", "function", "property", "type", "constant", "operator", "punctuation", "variable"]) {
      t[`syntax-${k}`] = code(k);
    }
    Object.assign(t, {
      "terminal-black": ansi("black", black),
      "terminal-red": red,
      "terminal-green": green,
      "terminal-yellow": yellow,
      "terminal-blue": blue,
      "terminal-magenta": magenta,
      "terminal-cyan": cyan,
      "terminal-white": ansi("white", white),
      "terminal-bright-black": ansi("bright-black", dark ? t["text-weaker"] : t["text-weak"]),
      "terminal-bright-red": ansi("bright-red", red),
      "terminal-bright-green": ansi("bright-green", green),
      "terminal-bright-yellow": ansi("bright-yellow", yellow),
      "terminal-bright-blue": ansi("bright-blue", blue),
      "terminal-bright-magenta": ansi("bright-magenta", magenta),
      "terminal-bright-cyan": ansi("bright-cyan", cyan),
      "terminal-bright-white": ansi("bright-white", extreme),
    });
  }

  /** Whether `color` has `least` on all of `on`, with a given colour's spare. */
  const kept = (color, least, on) => on.every((g) => contrast(color, g) >= least - SPARE + KEPT_SPARE);
  const keptOr = (color, least, on, moved) => (kept(color, least, on) ? color : moved(color, on));

  /** Moves what must read in `t` until it does, as Harlo's `sharpen`. */
  function sharpen(t, s, look, mode) {
    const needs = look.needs;
    thinWashes(t);
    sharpenText(t, needs, mode);
    sharpenControls(t, needs);
    sharpenFills(t, needs, mode);
    madeCode(s, mode, t);
    if (look.contrast === "more") {
      t["syntax-comment"] = keptOr(t["syntax-comment"], needs.faint, [t["surface-inset-base"]],
        (c, on) => readable(c, t["text-weak"], needs.faint, on));
    }
  }

  function thinWashes(t) {
    const plain = surfaces(t);
    const text = t["text-base"];
    const bearable = (wash) => plain.every((s) => {
      const least = Math.min(STANDARD.text, contrast(text, s) * WASH_KEEPS);
      return contrast(text, over(wash, s, wash.a)) >= least;
    });
    for (const k of ["surface-base-hover", "surface-base-active", "surface-selected"]) {
      const g = t[k];
      const thinned = (n) => alpha(g, g.a * (1 - n / WASH_STEPS));
      let found = thinned(WASH_STEPS - 1);
      for (let n = 0; n < WASH_STEPS; n++) if (bearable(thinned(n))) { found = thinned(n); break; }
      t[k] = found;
    }
  }

  function sharpenText(t, needs, mode) {
    const read = (c, toward, least, on) => keptOr(c, least, on, (c2, on2) => readable(c2, toward, least, on2));
    const leg = (c, least, on) => keptOr(c, least, on, (c2, on2) => legible(c2, least, on2, mode));
    const extreme = mode === "dark" ? WHITE : BLACK;
    const plain = surfaces(t);
    const flat = grounds(plain, [t["surface-base-hover"], t["surface-control"]]);
    const selected = washed(t["surface-selected"], plain);
    const held = washed(t["surface-base-active"], plain);
    const chip = t["surface-raised-strong"];
    const items = flat.concat(selected);
    const secondary = items.concat([chip]);
    const hover = t["surface-base-hover"];
    const filled = secondary.concat([over(hover, chip, hover.a)]);
    const named = filled.concat(held);
    const anywhere = items.concat(held);
    const chosen = selected.concat(held);

    t["text-strong"] = read(t["text-strong"], extreme, Math.max(needs.body, needs.text), named);
    t["text-base"] = read(t["text-base"], t["text-strong"], needs.text, named);
    t["text-weak"] = read(t["text-weak"], t["text-base"], needs.secondary, secondary);
    t["text-weaker"] = read(t["text-weaker"], t["text-weak"], needs.faint, plain);
    t["icon-base"] = read(t["icon-base"], t["text-base"], needs.icons, filled);
    t["icon-weak-base"] = read(t["icon-weak-base"], t["text-weak"], needs.icons, anywhere);
    t["icon-selected"] = read(t["icon-selected"], t["text-strong"], needs.icons, named);
    for (const k of ["text-interactive-base", "text-accent", "text-added", "text-removed",
      "icon-success-base", "icon-warning-base", "icon-critical-base", "icon-info-base"]) {
      t[k] = leg(leg(t[k], needs.text, flat), needs.icons, selected);
    }
    for (const k of ["markdown-heading", "markdown-strong", "markdown-emph", "markdown-code", "markdown-quote", "markdown-link"]) {
      t[k] = leg(t[k], needs.text, plain);
    }
    t["text-interactive-selected"] = leg(t["text-interactive-selected"], needs.text, items);
    t["text-added-selected"] = leg(t["text-added-selected"], needs.text, chosen);
    t["text-removed-selected"] = leg(t["text-removed-selected"], needs.text, chosen);
    t["border-interactive-focus"] = leg(t["border-interactive-focus"], Math.max(FOCUS_CONTRAST, needs.icons), items);
    t["border-interactive-base"] = leg(t["border-interactive-base"], needs.icons, plain);
  }

  function sharpenControls(t, needs) {
    const plain = surfaces(t);
    const under = [t["background-base"], t["background-stronger"], t["surface-raised-base"], t["surface-dialog"]];
    const toward = t["text-base"];
    const shown = (c, least, on) => (on.every((g) => contrast(c, g) >= least) ? c : toned(c, toward, on, least, MOST_CONTRAST));
    if (!kept(t["border-input"], needs.icons, plain)) t["border-input"] = shown(t["border-input"], needs.icons, plain);
    t["border-control"] = shown(t["border-control"], CONTROL_CONTRAST, under);
    t["border-control-hover"] = shown(t["border-control-hover"], CONTROL_CONTRAST, under);
    t["surface-switch"] = shown(t["surface-switch"], SWITCH_CONTRAST, under);
  }

  function sharpenFills(t, needs, mode) {
    const plain = surfaces(t);
    const [page, text] = [t["background-base"], t["text-base"]];
    for (const [fill, hover, ink, apart] of [
      ["surface-brand-base", "surface-brand-hover", "text-on-brand-base", false],
      ["surface-interactive-base", "surface-interactive-hover", "text-on-interactive-base", true],
    ]) {
      const stands = !apart || kept(t[fill], needs.icons, plain);
      if (stands && kept(t[ink], needs.text, [t[fill], t[hover]])) continue;
      const hovered = (f) => over(text, f, FILL_HOVER);
      const found = (f) => onFills([f, hovered(f)], page, text, needs.text);
      const other = stands ? onFills([t[fill], t[hover]], page, text, needs.text) : null;
      if (other) { t[ink] = other; continue; }
      const apartFromAll = (f) => !apart || plain.every((g) => contrast(f, g) >= needs.icons);
      const moved = shifted(t[fill], mode, (f) => found(f) !== null && apartFromAll(f));
      const ink2 = found(moved);
      if (ink2) [t[fill], t[hover], t[ink]] = [moved, hovered(moved), ink2];
    }
  }

  /**
   * Every colour Harlo uses for `theme` (a theme file's object), by Harlo's
   * names for them. `keys` is the builder data's list of a theme's keys.
   * `options`: `contrast` "standard" or "more"; `diff` "first" (green and
   * red) or "alt" (blue and orange); `sharpen` false for the colours as the
   * theme gives or makes them, before any is moved to read.
   */
  function resolve(theme, keys, options = {}) {
    const mode = theme.appearance === "light" ? "light" : "dark";
    const least = options.contrast === "more" ? MORE : STANDARD;
    const needs = Object.fromEntries(Object.entries(least).map(([k, v]) => [k, v + SPARE]));
    const look = { needs, contrast: options.contrast || "standard", diff: options.diff || "first" };
    const s = style(theme, keys);
    const t = given(s, mode, look);
    if (options.sharpen !== false) sharpen(t, s, look, mode);
    return t;
  }

  root.HarloColors = { resolve, parse, format };
})(typeof window !== "undefined" ? window : globalThis);
