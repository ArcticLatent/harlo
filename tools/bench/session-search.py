#!/usr/bin/env python3
"""Measures how well ways of asking SQLite's FTS5 find an earlier message, with no model.

    tools/bench/session-search.py [--crowd] [--note TEXT] [--show] [--dry]

The server's `search_sessions` asked its `message_text` index (FTS5, the
`unicode61` tokenizer) for the messages that hold every word of a query, best
first by bm25. This asks the same index, and others made the same way, in
other ways, and counts how often the message looked for is found. What it
found is why the server now asks for every word and then, the list filled to
ten, for some of them.

The messages are this repository's own commit messages (subject and body:
plain prose about what changed and why, as a conversation's decisions are),
with the paragraphs of README.md, CHANGELOG.md and CONTRIBUTING.md among them
as text about the same things that isn't the answer; `--crowd` adds every
doc comment of the Rust sources, thousands more of those. The questions are
written by hand, a few words each as an agent asks, some with a word the
message doesn't have or in another form ("retry" for "tried again",
"refresh" for "refreshed"). Each names the commit that answers it.

Reported for each way: how many questions got no result at all, how many had
the answer first, in the first 5 and in the first 20 (what the tool lists),
and the mean reciprocal rank.

Three more things are counted. Notes: each commit's subject stands for a
note, and the questions are asked of them as the server looked through notes
(any word as a part of a note, every match listed) and by rank, as it does now. Recall: 16
tasks worded as a person gives them, saying nothing of earlier work, are asked
of the messages by their own words, to see whether what was settled before
comes up first. And with `--scale N`, how long one ask takes in a store N
times as large.

Nothing here runs Harlo. Results are appended to tools/bench/HISTORY.md.
"""

import argparse
import datetime
import re
import sqlite3
import subprocess
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent.parent
HISTORY = Path(__file__).resolve().parent / "HISTORY.md"

# A question, and the commits that answer it.
QUESTIONS = [
    ("why scripts session tools off by default tokens", ["ee6521ed"]),
    ("commands sandbox confined to project", ["ff76a4d6"]),
    ("search service limit fallback", ["5203a375"]),
    ("suggested notes dismissed suggested again", ["0b1da12e"]),
    ("retry when model server overloaded", ["ab0daa14"]),
    ("ChatGPT sign-in expired refresh", ["a36c694a"]),
    ("pause phone notifications", ["27d41ef1"]),
    ("avatar penguins", ["a5e2e60b"]),
    ("unread marks sidebar", ["e8f1bb62"]),
    ("dictation microphone silent", ["619fae63"]),
    ("git ignored paths hang", ["3f37857a"]),
    ("outline long file read first", ["dee96b9f"]),
    ("working session redraw window", ["bce4401b"]),
    ("store small saving messages quickly", ["d44c4209"]),
    ("sessions without a project listed", ["11852e09"]),
    ("database readable owner only", ["4c3f96e2"]),
    ("web search without key", ["dea38894"]),
    ("effort levels models", ["452b8a9f"]),
    ("remote MCP OAuth sign in", ["45707a46"]),
    ("undo turn file", ["a71b8e71"]),
    ("approval decided once", ["732ed591"]),
    ("AGENTS.md given to the agent", ["8f66c50c"]),
    ("reconnecting server restart cut-short answer", ["48df4273"]),
    ("notes decisions between sessions", ["c7ce0ac0"]),
    ("themes Base16", ["c663389e"]),
    ("tray icon window closes quit", ["46c2e661"]),
    ("start Harlo at login", ["cea0730e"]),
    ("comments on diff lines", ["e0f501da"]),
    ("test servers keyring", ["f5bd5028"]),
    ("computers from ssh config", ["60806ae0"]),
    ("sounds for events", ["c9f7aa2f"]),
    ("text contrast 4.5", ["4955235e"]),
    ("scrollbar thin track", ["4bf70368"]),
    ("escape closing menus", ["325bc3b4"]),
    ("refused schedule leaves session", ["d1ab3410"]),
    ("picture returned by tool inside script", ["f4c066dd"]),
    ("background command not running", ["24a614c8", "f186d92a"]),
    ("failed MCP server retried next message", ["236c13e2"]),
    ("switching custom agent instructions", ["07472f63"]),
    ("goal checkpoint resumes", ["202ada8c", "18977739"]),
    ("connection pool fetching pages", ["fa43126b"]),
    ("experimental settings page", ["b5fa8964"]),
    ("ctrl+k find session settings", ["36fbf354"]),
    ("usage ring provider limits", ["f762cc44"]),
    ("plugins git repository javascript tools", ["28796cbe"]),
    ("searching earlier sessions phone window closed", ["c4be8de5"]),
    ("reading files fewer tokens", ["2164da56"]),
    ("several agents at once conflicts", ["13944f90"]),
]

# A task as a person gives it, with nothing said of earlier work, and the commits that settle
# something it touches: what a recall made from a session's first message would have to find.
TASKS = [
    ("Change the phone app so sessions show Harlo's logo instead of the provider's.", ["9cb7c528", "6f7e2239"]),
    ("Let the test servers store provider keys in the desktop keyring.", ["f5bd5028"]),
    ("Make the web search tool require an API key before its first use.", ["dea38894"]),
    ("When the chosen search service runs out of quota, show the user an error.", ["5203a375"]),
    ("Suggest a note again later if the user dismissed it.", ["0b1da12e"]),
    ("Make undo restore the whole project at once instead of file by file.", ["a71b8e71"]),
    ("Keep the window redrawing at the screen's refresh rate while a session works, for smoother motion.",
     ["bce4401b"]),
    ("Hide sessions that were started without a project from the sidebar.", ["11852e09"]),
    ("Ask for each approval again on every client that is connected.", ["732ed591"]),
    ("Drop the cut-short answer when Harlo reconnects after the server restarts.", ["48df4273"]),
    ("Add an option that quits Harlo when its window closes instead of staying in the tray.", ["46c2e661"]),
    ("Only let a command be sent to the background after it has started.", ["f186d92a", "24a614c8"]),
    ("Refresh the ChatGPT sign-in only after a request has been refused.", ["a36c694a"]),
    ("Run scheduled commands outside the sandbox.", ["5b9f2163"]),
    ("Say nothing to the model when the user switches away from a custom agent.", ["07472f63"]),
    ("Read long files whole by default instead of their outline.", ["dee96b9f", "154f86f2"]),
]

# Words that say nothing about what is looked for.
STOP = set("a an and are as at be by for from how in is it of on or that the this to was what when where "
           "which who why with without".split())


def comments():
    """Every doc comment of the Rust sources, as (id, text): a crowd of text about the same features."""
    out = []
    for path in sorted((REPO / "crates").rglob("*.rs")):
        block = []
        for number, line in enumerate([*path.read_text(errors="replace").splitlines(), ""]):
            text = line.strip()
            if text.startswith(("///", "//!")):
                block.append(text[3:].strip())
                continue
            if len(" ".join(block)) >= 80:
                out.append((f"{path.relative_to(REPO)}#{number}", " ".join(block)))
            block = []
    return out


def corpus():
    """(id, text) for every commit, then for every paragraph of the documents."""
    log = subprocess.run(["git", "log", "--format=%h%x1f%s%x1f%b%x1e"], cwd=REPO, capture_output=True,
                         text=True, check=True).stdout
    out = []
    for record in log.split("\x1e"):
        parts = record.strip("\n").split("\x1f")
        if len(parts) == 3 and parts[0]:
            out.append((parts[0], f"{parts[1]}\n\n{parts[2]}".strip()))
    for name in ("README.md", "CHANGELOG.md", "CONTRIBUTING.md"):
        path = REPO / name
        if path.exists():
            for number, paragraph in enumerate(re.split(r"\n\s*\n", path.read_text())):
                if len(paragraph) >= 80:
                    out.append((f"{name}#{number}", paragraph))
    return out


def words(question):
    return [w.lower() for w in re.split(r"[^0-9A-Za-z]+", question) if w]


def quoted(word, prefix=False):
    return f'"{word}"' + ("*" if prefix and len(word) >= 4 else "")


def every(ws, prefix=False):
    return " ".join(quoted(w, prefix) for w in ws)


def any_of(ws, prefix=False):
    return " OR ".join(quoted(w, prefix) for w in ws)


def ask(conn, table, match, limit=20):
    if not match:
        return []
    return [row[0] for row in conn.execute(
        f"SELECT id FROM {table} WHERE {table} MATCH ? ORDER BY rank LIMIT ?", (match, limit))]


def first_all_then_any(conn, table, ws, prefix=False, enough=20):
    """The messages with every word, then, while there is room, those with any, best first."""
    found = ask(conn, table, every(ws, prefix))
    if len(found) < enough:
        found += [i for i in ask(conn, table, any_of(ws, prefix)) if i not in found]
    return found[:20]


def meaning(ws):
    kept = [w for w in ws if w not in STOP]
    return kept or ws


def as_built(conn, table, ws, most=20, fill=10):
    """As the server asks since 2026-11-28: every word; then, the list filled to ten, any word that says something."""
    found = ask(conn, table, every(ws), most)
    if len(found) < fill:
        found += [i for i in ask(conn, table, any_of(meaning(ws)), fill) if i not in found]
        found = found[:fill]
    return found


# name → (table, how the question is asked)
WAYS = {
    "every word (as it was)": ("plain", lambda c, t, ws: ask(c, t, every(ws))),
    "every, then some to ten (as built)": ("plain", lambda c, t, ws: as_built(c, t, ws)),
    "any word": ("plain", lambda c, t, ws: ask(c, t, any_of(ws))),
    "every, then any": ("plain", lambda c, t, ws: first_all_then_any(c, t, ws)),
    "every, then any; no filler words": ("plain", lambda c, t, ws: first_all_then_any(c, t, meaning(ws))),
    "every, then any; word starts": ("plain", lambda c, t, ws: first_all_then_any(c, t, meaning(ws), prefix=True)),
    "stems: every word": ("stems", lambda c, t, ws: ask(c, t, every(ws))),
    "stems: any word": ("stems", lambda c, t, ws: ask(c, t, any_of(meaning(ws)))),
    "stems: every, then any; no filler words": ("stems", lambda c, t, ws: first_all_then_any(c, t, meaning(ws))),
}


def notes_now(notes, ws):
    """As the server looks through notes now: any word as a substring, in the order kept."""
    return [i for i, text in notes if any(w in text.lower() for w in ws)]


def timed(conn, table, match, times=20):
    """Milliseconds one ask takes."""
    import time
    start = time.perf_counter()
    for _ in range(times):
        ask(conn, table, match)
    return (time.perf_counter() - start) * 1000 / times


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--note", default="")
    parser.add_argument("--show", action="store_true", help="print each question's rank under each way")
    parser.add_argument("--dry", action="store_true", help="don't record the result")
    parser.add_argument("--scale", type=int, default=0, metavar="N",
                        help="also time an ask in a store holding the messages N times over")
    parser.add_argument("--crowd", action="store_true",
                        help="add every doc comment of the Rust sources: thousands of messages about the same things")
    args = parser.parse_args()

    messages = corpus()
    if args.crowd:
        messages += comments()
    known = {i for i, _ in messages}
    missing = [h for _, hashes in QUESTIONS for h in hashes if h not in known]
    if missing:
        raise SystemExit(f"commits not in this history: {' '.join(missing)}")
    conn = sqlite3.connect(":memory:")
    # As the server makes its index, and the same with words reduced to their stems.
    conn.execute("CREATE VIRTUAL TABLE plain USING fts5(text, id UNINDEXED)")
    conn.execute("CREATE VIRTUAL TABLE stems USING fts5(text, id UNINDEXED, tokenize = 'porter unicode61')")
    for table in ("plain", "stems"):
        conn.executemany(f"INSERT INTO {table} (id, text) VALUES (?, ?)", messages)

    rows, ranks = [], {}
    for name, (table, way) in WAYS.items():
        none = first = five = twenty = 0
        reciprocal = 0.0
        for question, answers in QUESTIONS:
            found = way(conn, table, words(question))
            place = next((n for n, i in enumerate(found, 1) if i in answers), None)
            ranks.setdefault(question, []).append(place)
            none += not found
            first += place == 1
            five += place is not None and place <= 5
            twenty += place is not None
            reciprocal += 1 / place if place else 0
        n = len(QUESTIONS)
        rows.append(f"| {name:<40} | {none:>10} | {first:>5} | {five:>7} | {twenty:>8} | {reciprocal / n:>5.2f} |")

    # Notes: each commit's subject as a note, one line as a note is, oldest first.
    notes = [(i, text.split("\n")[0]) for i, text in reversed(messages) if "#" not in i]
    conn.execute("CREATE VIRTUAL TABLE notes USING fts5(text, id UNINDEXED)")
    conn.executemany("INSERT INTO notes (id, text) VALUES (?, ?)", notes)
    listed = found_now = ranked5 = 0
    for question, answers in QUESTIONS:
        now = notes_now(notes, words(question))
        listed += len(now)
        found_now += any(i in answers for i in now)
        ranked5 += any(i in answers for i in first_all_then_any(conn, "notes", meaning(words(question)))[:5])
    n = len(QUESTIONS)
    note_rows = [
        "",
        f"Notes ({len(notes)}: each commit's subject as a note). As it was, any word as a part of a note and every "
        f"match listed, oldest first: {listed / n:.0f} notes listed for a question on average, the answer among "
        f"them for {found_now} of {n}. By rank, the best 5 only: the answer among them for {ranked5} of {n}.",
    ]

    # Recall from a first message: the task's words, any of them, best first.
    one = three = five = 0
    for task, answers in TASKS:
        found = ask(conn, "plain", any_of(meaning(words(task))))
        place = next((k for k, i in enumerate(found, 1) if i in answers), None)
        one += place == 1
        three += place is not None and place <= 3
        five += place is not None and place <= 5
    task_rows = [
        "",
        f"Recall from a task's own words ({len(TASKS)} tasks that say nothing of earlier work; any word, best "
        f"first): the commit that settles it is first for {one}, in the first 3 for {three}, in the first 5 for {five}.",
    ]

    # How long an ask takes in a store of many messages: the same messages, many times over.
    speed_rows = []
    if args.scale:
        big = sqlite3.connect(":memory:")
        big.execute("CREATE VIRTUAL TABLE plain USING fts5(text, id UNINDEXED)")
        for copy in range(args.scale):
            big.executemany("INSERT INTO plain (id, text) VALUES (?, ?)", ((f"{i}/{copy}", t) for i, t in messages))
        ws = meaning(words(TASKS[6][0]))
        speed_rows = [
            "",
            f"In a store of {len(messages) * args.scale:,} messages one ask takes "
            f"{timed(big, 'plain', every(ws[:4])):.1f} ms for every one of 4 words, "
            f"{timed(big, 'plain', any_of(ws[:4])):.1f} ms for any of 4, and "
            f"{timed(big, 'plain', any_of(ws)):.1f} ms for any of a task's {len(ws)} words.",
        ]

    revision = subprocess.run(["git", "rev-parse", "--short", "HEAD"], cwd=REPO, capture_output=True, text=True).stdout.strip()
    head = [
        f"## {datetime.datetime.now().strftime('%Y-%m-%d %H:%M')} · session-search · no model",
        "",
        f"Revision {revision}; SQLite {sqlite3.sqlite_version}; {len(messages)} messages "
        f"({sum(1 for i, _ in messages if '#' not in i)} commit messages, the rest paragraphs of the documents"
        f"{' and doc comments of the sources' if args.crowd else ''}); "
        f"{len(QUESTIONS)} questions written by hand." + (f" {args.note}" if args.note else ""),
        "",
        "| how the index is asked                   | no result | first | first 5 | first 20 | MRR |",
        "| --- | --- | --- | --- | --- | --- |",
    ]
    report = "\n".join([*head, *rows, *note_rows, *task_rows, *speed_rows, ""])
    print(report)
    if args.show:
        print("\n".join(f"{' '.join('-' if r is None else str(r) for r in places):<28} {q}" for q, places in ranks.items()))
    if not args.dry:
        with open(HISTORY, "a") as history:
            history.write(report + "\n")


if __name__ == "__main__":
    main()
