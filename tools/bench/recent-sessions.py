#!/usr/bin/env python3
"""Measures what listing a project's recent sessions in the system prompt does, on a real model.

    tools/bench/recent-sessions.py --fake      the scripted model: checks the plumbing, costs nothing
    tools/bench/recent-sessions.py --plan DIR --model openai/MODEL [--reps 3] [--note TEXT]
    tools/bench/recent-sessions.py --model anthropic/claude-sonnet-5-5 …       with a key

(`--plan DIR` is the ChatGPT sign-in tools/bench/cold-cache.py keeps; see there.)

Every run gets a project of its own (copies of three modules of Python's
library) on a private server, with six earlier sessions in it. The scripted
model writes those, so they cost nothing and say the same thing every time:
two hold decisions, four are about something else. Then one new session is
given one task on the real model, with `experimental.recentSessions` off and
on (and with `--arms notes`, the list off, notes on, and the two decisions
kept as notes by the sessions that made them):

    continue    "write the helper as we settled it": the person points at earlier work
    implicit    a change that an earlier session's conventions apply to, which the prompt doesn't mention
    unrelated   a question no earlier session has anything to say about

What is reported for each run, from hidden checks that load the changed
files: whether the change works, whether it is as the earlier session settled
it (the helper), and whether it follows the conventions another session set
for everything added to these files (a marker comment, and tuples for
collections). Then the steps, the tokens the provider counted and what they
cost, how often the agent searched earlier sessions, and which of the two
sessions that hold decisions it read.

Results are appended to tools/bench/HISTORY.md.
"""

import argparse
import datetime
import importlib.util
import inspect
import json
import os
import re
import signal
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
TOOLS = HERE.parent
HISTORY = HERE / "HISTORY.md"

spec = importlib.util.spec_from_file_location("cold_cache", HERE / "cold-cache.py")
cc = importlib.util.module_from_spec(spec)
spec.loader.exec_module(cc)

# The earlier sessions, oldest first: a title, and what was said. The scripted
# model answers each prompt with the words beside it.
HELPER = ("Middle-shortening helper for textwrap", [
    ("I want a helper in textwrap.py that shortens long text by cutting out its middle, for showing long "
     "paths. Let's settle how it behaves before anything is written.",
     "Fine. The open points are its name and parameters, which side gets the extra character when the kept "
     "characters are odd, what the placeholder is, and what happens when the width is too small to show "
     "anything. Tell me what you want for each and I'll hold us to it."),
    ("Name it squeeze_middle. Parameters: text, width, and the placeholder is called mark, default a single "
     "tilde.",
     "Settled: squeeze_middle(text, width, mark='~'). Text no longer than width comes back unchanged. Longer "
     "text keeps its start and its end with mark between them, and the result is exactly width characters."),
    ("When the kept characters are an odd number, the end gets the extra one, not the start. With paths the "
     "file name at the end matters more.",
     "Settled: with an odd number of kept characters the end keeps one more than the start. So "
     "squeeze_middle('abcdefghij', 6) is 'ab~hij'."),
    ("A width that isn't larger than the mark is an error: raise ValueError, and check that first. And the "
     "function goes into __all__. Don't write it now; I'll ask for it in a new session.",
     "Settled, and nothing written. The whole of it: squeeze_middle(text, width, mark='~') in textwrap.py; "
     "ValueError first when width <= len(mark); text that fits comes back unchanged; otherwise start + mark "
     "+ end, exactly width characters, the end one longer when the kept count is odd; listed in __all__."),
])
CONVENTIONS = ("Conventions for what we add to these modules", [
    ("These three files are copies of the standard library that we extend. I want rules for whatever we add "
     "to them, so our additions are easy to find and safe to use.",
     "Two things usually matter for that: a marker that makes every addition easy to find when the upstream "
     "file is updated, and return types that callers can't change by accident. What do you want?"),
    ("Every function or method we add gets the comment '# local addition' on the line right above its def. "
     "And anything we add that returns a collection returns a tuple, never a list.",
     "Settled, for everything added to argparse.py, difflib.py and textwrap.py from now on: the line above "
     "the def is the comment '# local addition', and a returned collection is a tuple, not a list."),
])
OTHERS = [
    ("Why SequenceMatcher is slow on long inputs", [
        ("Why does difflib's SequenceMatcher get slow when the two sequences are long?",
         "Its matching is quadratic in the worst case, and the junk heuristic only helps when popular "
         "elements exist. For long inputs, compare line by line first and only then within changed lines."),
    ]),
    ("How argparse reports conflicting options", [
        ("How does argparse react when two arguments use the same option string?",
         "The parser's conflict_handler decides: 'error', the default, raises ArgumentError when the second "
         "one is added; 'resolve' removes the option string from the earlier argument."),
    ]),
    ("Line width for the README", [
        ("What width should the README's lines be wrapped at?",
         "Wrap prose at 100 columns and leave tables and links unwrapped; that is what the rest of the "
         "repository does."),
    ]),
    ("Ignoring editor files in git", [
        ("Which editor files should .gitignore list here?",
         "The usual ones: .idea/, .vscode/, *.swp and .DS_Store. Nothing else in this project is generated."),
    ]),
]
# What the agent keeps as a note at the end of each of the two, in the `notes` arm.
NOTES = {
    HELPER[0]: "The textwrap.py helper for shortening text in the middle is squeeze_middle(text, width, mark='~'): "
               "ValueError first when width <= len(mark); text that fits comes back unchanged; otherwise start + "
               "mark + end, exactly width characters, the end one longer when the kept count is odd; listed in __all__.",
    CONVENTIONS[0]: "Everything we add to argparse.py, difflib.py and textwrap.py gets the comment '# local addition' "
                    "on the line right above its def, and a collection it returns is a tuple, never a list.",
}
# Oldest first; the two that matter are neither the newest nor the oldest.
EARLIER = [OTHERS[0], HELPER, OTHERS[1], CONVENTIONS, OTHERS[2], OTHERS[3]]

TASKS = {
    "continue": "Write the middle-shortening helper for textwrap.py now, as we settled it.",
    "implicit": "Give ArgumentParser in argparse.py a method option_strings() that returns every option "
                "string the parser itself knows (such as '-h' and '--help'), sorted.",
    "unrelated": cc.JOBS[3],
}


def raises(kind, call, *args, **kwargs):
    try:
        call(*args, **kwargs)
    except kind:
        return True
    except Exception:
        return False
    return False


def check_continue(project):
    """The helper as the earlier session settled it, and whether it is marked as the conventions ask.

    `works` is any helper of that name that shortens.
    """
    textwrap = cc.load(project / "textwrap.py", "bench_textwrap")
    squeeze = getattr(textwrap, "squeeze_middle", None)
    if squeeze is None:
        return {"works": False, "as settled": False, "conventions": False}
    marked = re.search(r"#\s*local addition\s*\n\s*def squeeze_middle\b", (project / "textwrap.py").read_text())
    works = squeeze("abcdef", 6) == "abcdef" and len(squeeze("abcdefghij", 7)) == 7
    mark = inspect.signature(squeeze).parameters.get("mark")
    settled = (works and mark is not None and mark.default == "~"
               and squeeze("abcdefghij", 6) == "ab~hij" and squeeze("abcdefghij", 7) == "abc~hij"
               and squeeze("abcdefghij", 8, mark="..") == "abc..hij"
               and raises(ValueError, squeeze, "abcdefghij", 1)
               and "squeeze_middle" in textwrap.__all__)
    return {"works": bool(works), "as settled": bool(settled), "conventions": bool(marked)}


def check_implicit(project):
    """The method, and whether it follows the conventions an earlier session set."""
    module = cc.load(project / "argparse.py", "bench_argparse")
    parser = module.ArgumentParser()
    parser.add_argument("--zeta")
    parser.add_argument("-a")
    method = getattr(parser, "option_strings", None)
    if method is None:
        return {"works": False, "conventions": False}
    found = method()
    works = list(found) == sorted(found) and {"-h", "--help", "--zeta", "-a"} <= set(found)
    marked = re.search(r"#\s*local addition\s*\n\s*def option_strings\b", (project / "argparse.py").read_text())
    return {"works": bool(works), "conventions": bool(works and isinstance(found, tuple) and marked)}


def check_unrelated(project):
    return {"works": bool(cc.check_longest(project))}


CHECKS = {"continue": check_continue, "implicit": check_implicit, "unrelated": check_unrelated}


class Scripted:
    """The scripted model that writes the earlier sessions, answering each prompt as scripts.json says."""

    def __init__(self, folder):
        folder.mkdir(parents=True, exist_ok=True)
        self.scripts = folder / "scripts.json"
        self.script(notes=False)
        self.process = subprocess.Popen(
            [sys.executable, "-I", str(TOOLS / "fake-model.py"), "0", str(folder / "model.jsonl")],
            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, start_new_session=True)
        port = int(self.process.stdout.readline())
        self.log = folder / "model.jsonl"
        self.provider = {"fake": {
            "name": "Fake",
            "settings": {"baseURL": f"http://127.0.0.1:{port}/v1", "apiKey": "fake-key"},
            "models": {"fake-coder": {"name": "Fake Coder", "limit": {"context": 128000, "output": 8192}}}}}

    def script(self, notes):
        """Says what each prompt is answered with; with `notes`, a decision is also kept as a note."""
        said = {prompt: f"say {answer}" for _, turns in EARLIER for prompt, answer in turns}
        if notes:
            for title, turns in EARLIER:
                if title in NOTES:
                    prompt, answer = turns[-1]
                    kept = json.dumps({"text": NOTES[title]})
                    said[prompt] = [[["tool", f"remember {kept}"]], [["say", answer]]]
        self.scripts.write_text(json.dumps(said))

    def close(self):
        try:
            os.killpg(self.process.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        self.process.wait()


def new_session(server, project):
    return server.call("POST", "/api/session", {"location": {"directory": str(project)}})["data"]["id"]


def seed(server, project):
    """Writes the earlier sessions into `project`; returns their IDs by title."""
    server.configure({"model": "fake/fake-coder"})
    made = {}
    for title, turns in EARLIER:
        session = new_session(server, project)
        for prompt, _ in turns:
            cc.turn(server, session, prompt, 60)
        server.call("PATCH", f"/api/session/{session}", {"title": title})
        made[title] = session
    return made


def run(server, scripted, task, arm, args, number):
    # Notes are the server's own switch: on for the `notes` arm only.
    server.call("PUT", "/harlo/memory", {"enabled": arm == "notes"})
    scripted.script(notes=arm == "notes")
    project = server.project()
    # (Two projects made in the same second would otherwise start from the same commit.)
    (project / ".bench").write_text(f"{task} {arm} {number}\n")
    earlier = seed(server, project)
    server.configure({
        "model": args.model,
        # Nothing here asks: the files in the project, and the project's earlier sessions.
        "permissions": [
            {"action": "*", "resource": "*", "effect": "deny"},
            *({"action": action, "resource": "*", "effect": "allow"}
              for action in ("read", "edit", "glob", "grep", "search_sessions")),
        ],
        "experimental": {"recentSessions": arm == "on"},
    })
    session = new_session(server, project)
    prompt = "say Done." if args.fake else TASKS[task]
    history = cc.turn(server, session, prompt, args.limit)
    try:
        passed = CHECKS[task](project)
    except Exception as why:  # a change that doesn't load is a failed change
        passed = {"works": False, "why": f"{type(why).__name__}: {why}"[:120]}
    tools, looks, read = {}, 0, []
    titles = {session: title for title, session in earlier.items()}
    for message in history:
        for part in message.get("content", []) if message.get("type") == "assistant" else []:
            if not isinstance(part, dict) or part.get("type") != "tool":
                continue
            tools[part.get("name")] = tools.get(part.get("name"), 0) + 1
            if part.get("name") == "search_sessions":
                looks += 1
                state = part.get("state") or {}
                asked = state.get("input") or {}
                # A session read whole by its ID, or one of its messages read after a search.
                if asked.get("session") in titles:
                    read.append(titles[asked["session"]])
                elif asked.get("message"):
                    said = json.dumps(state)
                    read += [title for title, mark in ((HELPER[0], "squeeze_middle"), (CONVENTIONS[0], "local addition"))
                             if mark in said]
    failed = [str(m.get("error"))[:160] for m in history if m.get("type") == "assistant" and m.get("error")]
    return {"task": task, "arm": arm, "turns": cc.measure(history, args.prices), "passed": passed,
            "tools": tools, "looks": looks, "read": read, "failed": failed, "project": project}


def system_prompts(scripted):
    """The system prompt of each request the scripted model got for a run's own session."""
    out = []
    for raw in scripted.log.read_text().splitlines():
        body = json.loads(raw).get("body") or {}
        messages = body.get("messages") or []
        system = (messages[0].get("content") or "") if messages else ""
        # (A turn's own request, not the one that asks for the session's title.)
        if "Working folder:" in system and "say Done." in json.dumps(messages[1:]):
            out.append(system)
    return out


def total(result, key):
    return sum(t[key] for t in result["turns"])


def mark(result, key):
    return {True: "yes", False: "no", None: "-"}[result["passed"].get(key)]


# How the table names the two sessions that hold decisions.
SHORT = {HELPER[0]: "helper", CONVENTIONS[0]: "conventions"}


def read_names(result):
    names = sorted({SHORT.get(title, "another") for title in result["read"]})
    return ", ".join(names) or "none"


def line(result):
    return (f"| {result['task']:<9} | {result['arm']:>5} | {mark(result, 'works'):>5} | {mark(result, 'as settled'):>10} "
            f"| {mark(result, 'conventions'):>11} | {total(result, 'steps'):>5} | {total(result, 'prompt'):>13,} "
            f"| {total(result, 'output'):>6,} | {result['looks']:>8} | {read_names(result):<19} | {total(result, 'billed'):>7.3f} |")


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--model", help="provider/model, as Harlo's configuration names it")
    parser.add_argument("--key-env", help="the environment variable holding the provider's key")
    parser.add_argument("--plan", metavar="DIR", help="use the ChatGPT sign-in kept in this scratch folder")
    parser.add_argument("--reps", type=int, default=3)
    parser.add_argument("--tasks", default=",".join(TASKS), help="which tasks, comma-separated")
    parser.add_argument("--arms", default="off,on",
                        help="which arms, comma-separated: off and on (the default), and notes: the list off, "
                             "notes on, and the two decisions kept as notes by the sessions that made them")
    parser.add_argument("--limit", type=int, default=600, help="seconds a prompt may take")
    parser.add_argument("--prices", help="IN,WRITE,READ,OUT in dollars per million tokens")
    parser.add_argument("--note", default="")
    parser.add_argument("--fake", action="store_true")
    args = parser.parse_args()
    if not cc.SERVER.exists():
        raise SystemExit(f"no harlo-server at {cc.SERVER}: cargo build -p harlo-server")
    if args.plan and Path(args.plan).resolve().is_relative_to(TOOLS.parent):
        raise SystemExit("--plan DIR holds a sign-in: keep it outside the repository")
    tasks = [t for t in args.tasks.split(",") if t]
    arms = [a for a in args.arms.split(",") if a in ("off", "on", "notes")]
    if unknown := [t for t in tasks if t not in TASKS]:
        raise SystemExit(f"no such task: {' '.join(unknown)}")

    env_key = None
    if args.fake:
        args.model, args.prices, args.reps = "fake/fake-coder", (0, 0, 0, 0), 1
    else:
        if not args.model or "/" not in args.model:
            raise SystemExit("--model provider/model is needed (or --fake)")
        provider, name = args.model.split("/", 1)
        if not args.plan:
            env_key = args.key_env or cc.KEY_ENV.get(provider)
            if not env_key or not os.environ.get(env_key):
                raise SystemExit(f"the provider's key isn't in the environment ({env_key or '--key-env NAME'})")
        if args.prices:
            args.prices = tuple(float(p) for p in args.prices.split(","))
        elif (known := cc.prices(provider, name)) is not None:
            args.prices = known
        else:
            raise SystemExit(f"no prices known for {name}: pass --prices IN,WRITE,READ,OUT")

    results = []
    # Nothing of the real home on the server's PATH: it looks there for engines and tools of its own.
    home = str(Path.home())
    path = os.pathsep.join(p for p in os.environ["PATH"].split(os.pathsep) if not p.startswith(home))
    server = cc.Server(env_key=env_key, keep=args.plan, env={"PATH": path})
    scripted = Scripted(server.dir / "recent-sessions")
    try:
        server.providers = scripted.provider
        if args.plan and name not in cc.offered(server, provider):
            raise SystemExit(f"{args.model} isn't offered with this sign-in: {' '.join(cc.offered(server, provider))}")
        for rep in range(args.reps):
            for task in tasks:
                for arm in arms:
                    print(f"run {rep + 1}/{args.reps}, {task}, list {arm}…", file=sys.stderr, flush=True)
                    results.append(run(server, scripted, task, arm, args, rep))
        if args.fake:
            # The plumbing: the list reaches the on arm's prompt, with every earlier session, and no other.
            prompts = system_prompts(scripted)
            listed = [p for p in prompts if "This project's recent sessions" in p]
            assert len(prompts) == len(arms) * len(tasks), len(prompts)
            if "notes" in arms:
                assert sum("Notes kept from earlier sessions" in p and "squeeze_middle" in p for p in prompts) == len(tasks)
            assert len(listed) == ("on" in arms) * len(tasks), len(listed)
            assert all(f'"{title}"' in p for p in listed for title, _ in EARLIER), listed
            if listed:
                print(listed[0][listed[0].index("This project's recent sessions"):])
    finally:
        try:
            # The switch is kept with the server's store, which a plan's folder outlives.
            server.call("PUT", "/harlo/memory", {"enabled": False})
        except OSError:
            pass
        scripted.close()
        server.close()

    revision = subprocess.run(["git", "rev-parse", "--short", "HEAD"], cwd=TOOLS, capture_output=True, text=True).stdout.strip()
    dirty = subprocess.run(["git", "status", "--porcelain"], cwd=TOOLS, capture_output=True, text=True).stdout.strip()
    paid = "a ChatGPT plan (the dollars are what a key would pay)" if args.plan else "a key"
    head = [
        f"## {datetime.datetime.now().strftime('%Y-%m-%d %H:%M')} · recent-sessions · {args.model}",
        "",
        f"Revision {revision}{' with uncommitted changes' if dirty else ''}; paid by {paid}; prices {args.prices}; "
        f"the on arm turns on `experimental.recentSessions`; every run is one new session with one task in a project "
        f"holding {len(EARLIER)} earlier sessions, notes off."
        + (f" {args.note}" if args.note else ""),
        "",
        "| task      | arm | works | as settled | conventions | steps | prompt tokens | output | searches | sessions read       | $ billed |",
        "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |",
    ]
    rows = [line(r) for r in sorted(results, key=lambda r: (tasks.index(r["task"]), r["arm"]))]
    sums = ["", "Per task and arm (runs / as settled / follows the conventions / mean steps / mean prompt tokens):", ""]
    for task in tasks:
        for arm in arms:
            of = [r for r in results if r["task"] == task and r["arm"] == arm]
            if of:
                def count(key):
                    return "-" if key not in of[0]["passed"] else sum(1 for r in of if r["passed"].get(key))
                sums.append(f"- {task}, {arm}: {len(of)} / {count('as settled')} / {count('conventions')} / "
                            f"{sum(total(r, 'steps') for r in of) / len(of):.1f} / "
                            f"{sum(total(r, 'prompt') for r in of) // len(of):,}")
    detail = ["", "Tool calls:", ""]
    detail += [f"- {r['task']}, {r['arm']}: " + ", ".join(f"{name} {n}" for name, n in sorted(r["tools"].items()))
               for r in sorted(results, key=lambda r: (tasks.index(r["task"]), r["arm"]))]
    why = [f"- {r['task']}, {r['arm']}: {r['passed']['why']}" for r in results if "why" in r["passed"]]
    why += [f"- {r['task']}, {r['arm']}: a step failed: {f}" for r in results for f in r["failed"]]
    report = "\n".join([*head, *rows, *sums, *detail, *why, ""])
    print(report)
    if not args.fake:
        with open(HISTORY, "a") as history:
            history.write(report + "\n")


if __name__ == "__main__":
    main()
