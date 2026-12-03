// What a Harlo plugin's plugin.js can use. Reference it from plugin.js:
//   // @ts-check
//   /// <reference path="./harlo.d.ts" />

/** A value that travels as JSON. */
type Json = null | boolean | number | string | Json[] | { [key: string]: Json };

/** What every function of a plugin is given beside its own argument. */
interface HarloContext {
  /** The plugin: its name and the version its plugin.json gives. */
  plugin: { name: string; version: string | null };
  /** The session the call is for, with its folder. */
  session: { id: string; directory: string } | null;
  /** The folder the call is for: the session's, or the one a panel is drawn for. */
  directory: string | null;
}

/** How a part's words are coloured. */
type HarloTone = "muted" | "good" | "bad" | "warning" | "accent";

/** What pressing something does: an action of the plugin's, or one of Harlo's own. */
interface HarloPress {
  action?: string | "harlo.copy" | "harlo.open" | "harlo.insert";
  args?: Json;
}

/** A picture: an address on a host the plugin may reach, a file in its folders or the view's folder, or `data:` text. */
interface HarloPicture extends HarloPress {
  src: string;
  alt?: string;
}

/** A form's field. */
interface HarloField {
  key: string;
  label?: string;
  type?: "text" | "number" | "select" | "toggle" | "slider";
  value?: string | number | boolean;
  placeholder?: string;
  options?: (string | { value: string | number; label?: string })[];
  min?: number;
  max?: number;
  step?: number;
}

/** A part of a view a plugin draws. */
type HarloPart =
  | { type: "stack" | "row"; children: HarloPart[] }
  | { type: "section"; title?: string; children: HarloPart[] }
  | { type: "heading" | "markdown" | "empty"; text: string }
  | { type: "text"; text: string; tone?: HarloTone; mono?: boolean }
  | { type: "badge"; text: string; tone?: HarloTone }
  | { type: "progress"; value?: number; label?: string; action?: string; args?: Json; button?: string }
  | ({ type: "image" } & HarloPicture)
  | { type: "gallery"; images: HarloPicture[] }
  | { type: "video"; src: string; caption?: string; autoplay?: boolean; loop?: boolean; muted?: boolean }
  | { type: "keyvalue"; items: { key: string; value: string | number | boolean; tone?: HarloTone }[] }
  | { type: "table"; columns: string[]; rows: (string | number | boolean)[][] }
  | { type: "list"; items: ({ text: string; detail?: string; badge?: string; tone?: HarloTone } & HarloPress)[] }
  | ({ type: "button"; label: string; tone?: HarloTone } & HarloPress)
  | { type: "form"; action: string; submit?: string; fields: HarloField[] }
  | { type: "divider" }
  | { type: "log"; lines: string[] };

/** A view: a part, or parts one under another. */
type HarloView = HarloPart | HarloPart[];

/** What a turn ended as, given to `harlo.on("turn.ended", …)`. */
interface HarloTurnEnded {
  /** How the turn ended, such as "succeeded" or "failed". */
  outcome: string;
  /** Why it failed, when it did. */
  error: string | null;
  session: { id: string; directory: string; title: string | null; parentID: string | null };
}

/** What a call would do, said for the person asked to allow it. */
interface HarloDescription {
  wants?: string;
  /** Names and values; `full` is the whole of a value shortened to show, which the card offers to copy. */
  details?: { key: string; value: string | number; full?: string }[];
}

/** An answer to `harlo.fetch`. */
interface HarloResponse {
  status: number;
  /** Whether the status is 200 to 299. */
  ok: boolean;
  /** The address that answered, after redirects. */
  url: string;
  headers: Record<string, string>;
  /** The body as text, cut at 2 MiB. */
  body: string;
  /** Whether the body was cut. */
  truncated: boolean;
  text(): string;
  json(): any;
}

interface Harlo {
  /** Registers the code of a tool that plugin.json names under `tools`. */
  tool(name: string, run: (args: any, context: HarloContext) => Json | Promise<Json>): void;
  /** Registers the code of a command that plugin.json names under `commands`. It returns the prompt to send. */
  command(name: string, run: (text: string, context: HarloContext) => string | Promise<string>): void;
  /** Registers code for something plugin.json names under `events`. */
  on(event: "turn.ended", run: (event: HarloTurnEnded, context: HarloContext) => void | Promise<void>): void;
  /** Registers the code that draws a panel plugin.json names under `panels`. */
  panel(name: string, draw: (context: HarloContext) => HarloView | Promise<HarloView>): void;
  /** Registers what pressing something in its views does; it may return a view to show. */
  action(name: string, run: (args: any, context: HarloContext) => HarloView | void | Promise<HarloView | void>): void;
  /** Registers the code that draws calls of its own MCP server's tool, named under `renders` as `server.tool`. */
  render(
    tool: string,
    draw: (call: { tool: string; args: any; result: any }, context: HarloContext) => HarloView | Promise<HarloView>,
  ): void;
  /**
   * Registers what a call of a tool named under `renders` would do, in words, for the card asking
   * the person to allow it: `wants` completes "Allow the agent to …", and up to eight details show
   * as names and values.
   */
  describe(
    tool: string,
    say: (
      call: { tool: string; args: any },
      context: HarloContext,
    ) => HarloDescription | Promise<HarloDescription>,
  ): void;

  /** Asks a host that `permissions.network` names. `https` only, or `http` to this computer. */
  fetch(
    url: string,
    init?: {
      method?: "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD";
      headers?: Record<string, string>;
      body?: string;
    },
  ): Promise<HarloResponse>;

  /**
   * What a person filled in for the settings plugin.json names, or the
   * setting's default: a toggle as a boolean, a number as a number.
   */
  settings: { get(key: string): Promise<string | number | boolean | null> };

  /** 256 KiB of the plugin's own, kept on the server between calls. */
  storage: {
    get(key: string): Promise<Json>;
    set(key: string, value: Json): Promise<null>;
    delete(key: string): Promise<null>;
  };

  /**
   * The session's own tools, for those `permissions.project` names. Only a
   * tool an agent's script called has them. The session's rules decide each
   * call, and a person is asked where they say to.
   */
  project: {
    read(args: { path: string; offset?: number; limit?: number }): Promise<string>;
    grep(args: { pattern: string; path?: string; include?: string; filesOnly?: boolean }): Promise<string>;
    glob(args: { pattern: string; path?: string }): Promise<string[]>;
    edit(args: { path: string; oldString: string; newString: string; replaceAll?: boolean }): Promise<string>;
    write(args: { path: string; content: string }): Promise<string>;
    shell(args: { command: string; timeout?: number; background?: boolean }): Promise<string>;
  };

  /**
   * Calls a tool of the plugin's own MCP server that `permissions.mcp`
   * names, as `<server>.<tool>`, on the server as it's connected for the
   * session's or panel's folder. No one is asked. Gives the tool's answer.
   */
  mcp(tool: string, args?: Json): Promise<any>;

  plugin: HarloContext["plugin"];
  session: HarloContext["session"];
}

declare const harlo: Harlo;
