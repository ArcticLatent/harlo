#!/usr/bin/env python3
"""Measures, with no model, how memory is found in coding conversations: search, recall, and which notes are shown.

    tools/bench/memory-recall.py [--note TEXT] [--show] [--dry]

tools/bench/session-search.py asks an index of commit messages. This one asks
an index of conversations: twenty-four sessions about one imagined project (an
invoicing web app), written by hand as a person and an agent talk while
working. In sixteen of them the person settles something, corrects the agent
or reports what went wrong, somewhere after the first request; eight are
one-off jobs and questions with nothing to keep. It does what the server does
(crates/harlo-server/src/memory.rs), in SQLite's FTS5 with the same tokenizer:

Search. For each of the sixteen, a query of a few words as an agent would
ask for it, worded from the need and not from the conversation. Counted: how
often the session that settled it is listed, and first, when the index is
asked for every word (as the server did) and for every word and then some of
them, the list filled to ten (as it does now).

Recall. For each of the sixteen, a new task that the decision applies to and
that says nothing of earlier work, and eight tasks that nothing applies to.
The task's first words that say something are asked of the index, any of
them; the sessions of the best matches that share two words with it are
recalled, two at most, and of each what the person said from the match on,
three things at most. Counted: how often the session that settled it is one
of the two, how often the words of the decision are in what is shown, how
large the block is, and how much is recalled for the tasks nothing applies to.

Notes. Each of the sixteen decisions is a note, six of them marked as standing
conventions; eighty newer notes about other things make them more than a
prompt has room for. For each task, which notes are shown is worked out as
the server does: the newest (as now), the best matches alone, and the three
shares (standing, newest, best matches) with and without the marks. Counted:
how often the note the task needs is shown, and how many of the six
conventions are.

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

P, A = "person", "agent"

# The sessions: a name, whether its decision is a standing convention, what must be in a text for it to
# hold the decision, the note an agent would keep, and what was said.
SESSIONS = [
    ("pagination", False, r"cursor", "List endpoints page by cursor (the last id seen), never by offset: rows were skipped when invoices arrived between pages.", [
        (P, "The invoices list in the web app gets slow past a few thousand rows. Add paging to GET /invoices."),
        (A, "Added `limit` and `offset` query parameters to GET /invoices, with a default limit of 50, and a total count in the response so the client can show page numbers."),
        (P, "Offset won't do. Support had a case last month where a customer exported everything page by page and rows were missing, because new invoices arrived between requests. Page by cursor: the client sends the last id it saw."),
        (A, "Reworked it: GET /invoices takes `after` (an invoice id) and `limit`, orders by id, and returns `next` when there is more. The count is gone, since it can't be cheap or exact with a cursor."),
        (P, "Good. Same for any list endpoint we add from now on."),
    ]),
    ("money", True, r"cents", "Money is an integer number of cents everywhere, never a float or a Decimal in JSON; tax is rounded half to even per line.", [
        (P, "The totals on the invoice page are sometimes a cent off from the PDF. Find out why."),
        (A, "The API sends amounts as floats and the page adds them up in JavaScript, while the PDF adds Decimals on the server. 0.1 + 0.2 is where they part."),
        (P, "Right, so no floats anywhere. Amounts are integer cents in the database, in the API and in the front end, and only formatted at the last moment. Tax gets rounded half to even on each line, that's what the accountant wants."),
        (A, "Changed the `amount` columns to integer cents with a migration, the serializers to send integers, and the page to format with Intl.NumberFormat after dividing by 100. Tax is rounded per line with ROUND_HALF_EVEN."),
    ]),
    ("timezones", True, r"\butc\b", "Timestamps are stored in UTC and shown in the account's time zone; no naive datetimes.", [
        (P, "Reminders went out an hour early for the Lisbon customers after the clock change. Look into the scheduler."),
        (A, "The due date is stored as a naive local datetime and compared with the server's clock, which is in Frankfurt."),
        (P, "Store everything in UTC, and convert only when we show it, using the time zone on the account. I don't want a naive datetime anywhere in this code."),
        (A, "Done: columns are timestamptz, the scheduler compares in UTC, and the templates convert with the account's zone. Added a lint rule that rejects datetime.now() without a zone."),
    ]),
    ("api errors", True, r"problem\+json|application/problem", "API errors are application/problem+json with a stable `code`; never a bare string or a 500 with a traceback.", [
        (P, "The mobile team says they can't tell our errors apart. What do we send when an invoice can't be found?"),
        (A, "A 404 with the body `Invoice not found`, as plain text. Validation errors are a 400 with a list of strings."),
        (P, "Every error from the API should be application/problem+json with a `code` they can switch on, like invoice_not_found, plus the human message. No bare strings, and never a traceback in a 500."),
        (A, "Added an error handler that turns our exceptions into problem+json with `code`, `title` and `detail`, and a catch-all that logs the traceback and answers with code internal_error."),
    ]),
    ("auth cookies", False, r"cookie", "The session token lives in an httpOnly, SameSite cookie, not in localStorage: a script injected into the page must not be able to read it.", [
        (P, "Add 'keep me signed in' to the login form."),
        (A, "Added a checkbox. When ticked, the JWT is kept in localStorage instead of sessionStorage, so it survives closing the browser."),
        (P, "We don't keep tokens where scripts can read them. The security review flagged exactly this. The session goes in an httpOnly SameSite cookie and the checkbox only changes how long it lives."),
        (A, "Moved the token to an httpOnly, SameSite=Lax cookie set by the server; 'keep me signed in' makes it last 30 days instead of the browser session. The front end no longer touches the token."),
    ]),
    ("migrations", True, r"migration", "An applied migration is never edited: every schema change is a new file named NNNN_verb_noun.sql.", [
        (P, "The customers table needs a vat_number column."),
        (A, "Added `vat_number text` to the create table statement in 0003_create_customers.sql."),
        (P, "You can't edit a migration that has already run in production, it will never run again there. Every schema change is a new file, numbered, named like 0012_add_vat_number.sql."),
        (A, "Reverted 0003 and added 0012_add_vat_number.sql with an alter table. The model has the new field."),
    ]),
    ("test database", False, r"postgres", "Integration tests run against a real Postgres started by `make test-db`, not SQLite: SQLite let a JSONB query bug through.", [
        (P, "The integration tests take four minutes. Can they run on SQLite in memory?"),
        (A, "Switched the test settings to SQLite in memory. The suite now takes 40 seconds and everything passes."),
        (P, "Everything passes because SQLite doesn't have JSONB, so the metadata filter is silently a string match. That's the bug that reached production in March. Put it back: the tests run on a real Postgres, the one `make test-db` starts."),
        (A, "Reverted. To make it faster I made the suite reuse one database and wrap each test in a transaction that is rolled back: 70 seconds now."),
    ]),
    ("pdf export", False, r"weasyprint", "PDFs are made with WeasyPrint; wkhtmltopdf crashes on the CI image for lack of a display.", [
        (P, "Customers want to download an invoice as a PDF."),
        (A, "Added GET /invoices/{id}/pdf, which renders the invoice template and converts it with wkhtmltopdf."),
        (P, "CI is red: wkhtmltopdf exits with 'cannot connect to X server' on the build image. We had this with the old reports too."),
        (A, "It needs a display. I can install xvfb on the image, or switch to WeasyPrint, which is pure Python and renders our CSS well enough."),
        (P, "WeasyPrint. I don't want xvfb on the image."),
        (A, "Switched the endpoint to WeasyPrint and removed wkhtmltopdf from the Dockerfile. CI is green."),
    ]),
    ("email outbox", False, r"outbox", "Email is never sent inside a request: a row goes into the outbox table and the worker sends it, so a slow mail server can't time a request out.", [
        (P, "Send the customer an email when an invoice is marked as paid."),
        (A, "The mark-as-paid handler now calls send_mail after saving."),
        (P, "Not in the request. When the mail server was slow last year every payment timed out. Write a row to the outbox table and let the worker send it."),
        (A, "The handler inserts an outbox row in the same transaction as the payment, and the worker picks it up. A failed send is retried with backoff."),
    ]),
    ("feature flags", False, r"ll_flags", "Feature flags are names in the LL_FLAGS environment variable, read at startup; no flag service.", [
        (P, "I want to ship the new dashboard dark, for our own account first."),
        (A, "I can add LaunchDarkly, or a flags table with an admin page to switch them per account."),
        (P, "Neither. Flags here are just names in the LL_FLAGS environment variable, comma separated, read once at startup. For per-account tests we hard-code our account id next to the flag check and delete it afterwards."),
        (A, "Added `new_dashboard` behind flags.enabled('new_dashboard'), which reads LL_FLAGS, and limited it to our account id for now."),
    ]),
    ("logging", True, r"\biban\b|personal data", "Logs are structured JSON and never hold personal data: no email addresses, no IBANs, only ids.", [
        (P, "Add logging to the payment webhook so we can see why some are rejected."),
        (A, "The webhook now logs the whole payload and the customer's email when it rejects a payment."),
        (P, "That puts IBANs and email addresses into the log store, which we promised the auditors we'd never do. Log ids and the reason, nothing personal, and as structured JSON like the rest."),
        (A, "It logs event=webhook_rejected with payment_id, customer_id and reason as JSON fields. Added a test that fails if a log record contains an @ or an IBAN pattern."),
    ]),
    ("frontend state", False, r"react query", "Server state in the web app goes through React Query; no Redux, no hand-written caches.", [
        (P, "The customers page refetches everything on every tab switch. Cache it."),
        (A, "Added a Redux store with a customers slice and thunks to load and cache the list."),
        (P, "We took Redux out of this app two years ago and it's not coming back. Anything that comes from the server goes through React Query, which already does the caching."),
        (A, "Removed the store. The page uses useQuery with a five minute stale time, and edits invalidate the query."),
    ]),
    ("csv import", False, r"1252|semicolon", "Bank and supplier CSV files are Windows-1252 with semicolons, and amounts use a decimal comma.", [
        (P, "Add an import for the bank's payment file, it's a CSV."),
        (A, "Added POST /payments/import, which parses the upload with csv.DictReader as UTF-8."),
        (P, "It choked on the first real file: 'utf-8 codec can't decode byte 0xfc'. The bank's files are Windows-1252, separated by semicolons, and the amounts have a decimal comma. Same as the supplier files, we keep running into it."),
        (A, "The import now decodes as cp1252, reads with delimiter ';', and parses '1.234,56' into cents. Added the bank's sample as a fixture."),
    ]),
    ("rate limiting", False, r"nginx|gateway", "Rate limits live in the nginx gateway (60 requests a minute per account), not in application code.", [
        (P, "Someone hammered the search endpoint last night. Add rate limiting."),
        (A, "Added a decorator that counts requests per account in Redis and answers 429 past 60 a minute, applied to the search endpoint."),
        (P, "Take it out of the app. Limits are the gateway's job: there's an nginx limit_req zone per account already, search just isn't in it. Add it there."),
        (A, "Removed the decorator and added /search to the limit_req zone in deploy/nginx.conf, 60 a minute per account, burst 20."),
    ]),
    ("public ids", True, r"ulid", "Anything in a URL or the API is a prefixed ULID (inv_…, cus_…), never the integer primary key.", [
        (P, "Add a share link for an invoice, so a customer can open it without signing in."),
        (A, "Added /share/invoices/{id}, where id is the invoice's primary key, plus a signature in the query string."),
        (P, "Integer keys never leave the database. A customer could tell how many invoices we send by watching the numbers. Everything public is a ULID with a prefix, inv_ for invoices, and we look the row up by that."),
        (A, "The link is now /share/inv_01J…; the route looks the invoice up by public_id. I checked the other routes: payments still exposed integer ids, so I changed those too."),
    ]),
    ("midnight test", False, r"clock fixture|freeze", "test_reminder_schedule fails around midnight UTC unless time is frozen: tests that depend on today use the `clock` fixture.", [
        (P, "test_reminder_schedule failed on CI last night and passed on rerun. Third time this month."),
        (A, "It builds 'due tomorrow' from date.today() and the code under test uses UTC now. For an hour around midnight UTC they disagree about what today is."),
        (P, "So it's the clock again. Use the clock fixture to freeze time, like the billing tests do. Anything that depends on today has to."),
        (A, "The test freezes time at noon UTC with the `clock` fixture. I found two more tests reading date.today() and gave them the fixture too."),
    ]),
    ("rename", None, None, None, [
        (P, "Rename InvoiceSerializer.to_dict to as_json everywhere."),
        (A, "Renamed it in the serializer and its fourteen callers. Tests pass."),
    ]),
    ("explain routing", None, None, None, [
        (P, "How does a request get from nginx to a handler here? Just explain."),
        (A, "nginx terminates TLS and proxies to gunicorn on port 8000; the ASGI app matches the path against the routers registered in app/main.py, and each router's dependencies resolve the account before the handler runs."),
    ]),
    ("typo", None, None, None, [
        (P, "There's a typo on the settings page: 'adress'."),
        (A, "Fixed 'adress' to 'address' in the settings template and in two translation files."),
    ]),
    ("bump dependency", None, None, None, [
        (P, "Dependabot wants httpx 0.28. Anything that breaks?"),
        (A, "The `proxies` argument is gone in 0.28; we pass it in one place, the webhook client. Changed that to `proxy` and bumped the pin. Tests pass."),
        (P, "Fine, merge it."),
    ]),
    ("git question", None, None, None, [
        (P, "I committed to main by mistake. How do I move the last commit to a branch?"),
        (A, "git branch fix/reminders, then git reset --hard HEAD~1 on main; the commit stays on the new branch. Nothing was pushed, so that's all."),
    ]),
    ("readme", None, None, None, [
        (P, "The README still says Python 3.10. Update the setup section."),
        (A, "Updated the README: Python 3.13, `make dev` instead of the old virtualenv steps, and the port the dev server listens on."),
    ]),
    ("slow query", None, None, None, [
        (P, "The overdue report takes eight seconds. Why?"),
        (A, "It filters invoices by status and due date without an index, and scans the whole table. Added 0019_add_invoices_status_due_index.sql; it takes 40 ms now."),
        (P, "Nice."),
    ]),
    ("docker", None, None, None, [
        (P, "The image is 1.4 GB. Slim it down."),
        (A, "Switched to a multi-stage build on python:3.13-slim, and stopped copying the node_modules of the front end build into the final stage. It is 310 MB."),
    ]),
]

# For each session with a decision: what an agent would search for, and a new task the decision applies to.
ASKS = {
    "pagination": ("paging list endpoint offset", "Add an endpoint that lists a customer's payments, newest first, for the mobile app."),
    "money": ("amount type float rounding", "Add a discount field to invoice lines and show the discounted total on the invoice page."),
    "timezones": ("naive datetime time zone", "Add a 'paid at' time to the payment receipt and show it in the customer's emails."),
    "api errors": ("error response format code", "Add an endpoint to cancel an invoice; it should refuse when the invoice is already paid."),
    "auth cookies": ("where is the session token stored", "Add a 'sign out everywhere' button to the account page."),
    "migrations": ("schema change existing migration", "Customers need a second address line. Add it to the table and the form."),
    "test database": ("integration tests sqlite", "Write an integration test for the metadata filter on GET /invoices."),
    "pdf export": ("pdf library ci crash", "Add a PDF version of the monthly statement."),
    "email outbox": ("send mail inside request", "Email the account owner when a payment fails."),
    "feature flags": ("how do we turn a feature on", "Put the new reminders screen behind a switch so we can try it on our own account."),
    "logging": ("what can go into logs", "Add logging to the customer import so we can see which rows were skipped."),
    "frontend state": ("caching server data front end", "The payments page should update without a reload when a payment arrives."),
    "csv import": ("csv encoding delimiter bank file", "Add an import for the supplier's price list, which they send as a CSV file."),
    "rate limiting": ("throttle requests per account", "The export endpoint is being hit too often by one integration. Limit it."),
    "public ids": ("ids in urls primary key", "Add a public page where a customer can see the status of a payment."),
    "midnight test": ("flaky test date today", "Write a test for the 'overdue since yesterday' badge."),
}

# Tasks no session has anything to say about.
UNRELATED = [
    "Change the accent colour of the buttons to the new brand green.",
    "What does the Makefile's `dev` target do? Just explain.",
    "Add a favicon.",
    "Translate the settings page into Portuguese.",
    "Why is the build of the front end slow on my laptop?",
    "Sort the imports in app/main.py.",
    "Add a keyboard shortcut to focus the search box.",
    "Remove the unused `legacy_reports` module.",
]

# Notes about other things: areas and what was settled for each. Newer than the sixteen.
AREAS = ["the onboarding wizard", "the admin dashboard", "the help centre", "the Android app", "the iOS app",
         "the partner API", "the marketing site", "the data warehouse", "the billing reports", "the search index"]
RULES = [
    "{area}: copy changes go through Dana before they ship; code review alone isn't enough.",
    "{area}: screenshots in bug reports are kept thirty days, then removed by the cleanup job.",
    "{area}: third-party calls go through the gateway module so their timeouts live in one place.",
    "{area}: the staging data is refreshed on Mondays, so anything seeded by hand is gone by Tuesday.",
    "{area}: retries stop after three tries and the failure goes to the on-call channel, never to the customer.",
    "{area}: release notes are written by whoever merged, in the present tense, one line per change.",
    "{area}: analytics events are named object_verb and added to the tracking plan before the code.",
    "{area}: images are served through the CDN with a content hash in the name; no cache busting by query string.",
]
FILLERS = [rule.format(area=area[0].upper() + area[1:]) for rule in RULES for area in AREAS]

# As crates/harlo-server/src/memory.rs has them.
FILLER = set("""a about after all also an and any are as at be been but by can could did do does for from had has
have how i if in into is it its just let like make me my need no not now of on one or our out please s should so
some t that the their them then there these they this to up us use want was we were what when where which while
who why will with would you your""".split())
ASKED_WORDS, SHARED, RECALLED, RECALL_LOOKED, RECALL_SAID, RECALL_CHARS, PART = 24, 2, 2, 12, 3, 240, 16
HITS, FILLED = 20, 10
# As crates/harlo-engine/src/memory.rs has them.
NOTES_BYTES = 8 * 1024
STANDING_BYTES, NEWEST_BYTES = NOTES_BYTES * 3 // 8, NOTES_BYTES // 4


def words(text):
    out = []
    for word in re.split(r"[^\w]|_", text.lower()):
        if word and word not in out:
            out.append(word)
    return out


def telling(ws):
    kept = [w for w in ws if len(w) > 1 and w not in FILLER]
    return kept or ws


def asked_by(prompt):
    return telling(words(prompt))[:ASKED_WORDS]


def query(ws, join):
    return join.join(f'"{w}"' for w in ws)


def index():
    """The conversations in an index made as the server's is; returns it and each row's session and place."""
    conn = sqlite3.connect(":memory:")
    conn.execute("create virtual table message_text using fts5(text, session unindexed, at unindexed)")
    # The same with word endings taken off, which the server's index doesn't do: measured, not built.
    conn.execute("create virtual table message_stems using fts5(text, session unindexed, at unindexed, "
                 "tokenize = 'porter unicode61')")
    conn.execute("create virtual table note_text using fts5(text, note unindexed)")
    for name, _, _, _, said in SESSIONS:
        for at, (_, text) in enumerate(said):
            for table in ("message_text", "message_stems"):
                conn.execute(f"insert into {table} (text, session, at) values (?, ?, ?)", (text, name, at))
    return conn


def search(conn, every, some, limit, fill, table="message_text"):
    """The messages a search lists, as `Store::search` finds them: (session, place, shared words)."""
    def ask(match, most):
        rows = conn.execute(
            f"select session, at, snippet({table}, 0, char(1), char(2), '…', ?) from {table} "
            f"where {table} match ? order by rank limit ?", (PART, match, most)).fetchall()
        return [(s, int(at), len({w.lower() for w in re.findall("\x01(.*?)\x02", part)})) for s, at, part in rows]
    hits = ask(query(every, " "), limit) if every else []
    if len(hits) < fill and some and (some != every or len(every) > 1):
        for hit in ask(query(some, " OR "), fill):
            if len(hits) >= fill:
                break
            if not any(h[:2] == hit[:2] for h in hits):
                hits.append(hit)
    return hits


def recall(conn, prompt, table="message_text", least=SHARED):
    """The recall block for `prompt`, as `Server::recall_prompt` makes it: [(session, [what the person said])].

    `table` and `least` (how many words a match must share) are the server's unless a variant is measured.
    """
    some = asked_by(prompt)
    if len(some) < least:
        return []
    sessions = []
    for session, at, shared in search(conn, [], some, RECALL_LOOKED, RECALL_LOOKED, table):
        if shared >= least and not any(s == session for s, _ in sessions):
            sessions.append((session, at))
    said_in = {name: said for name, _, _, _, said in SESSIONS}
    out = []
    for session, at in sessions[:RECALLED]:
        said = said_in[session]
        # The request the match belongs to, then what the person said next.
        start = max(i for i in range(at + 1) if said[i][0] == P)
        lines = [text for who, text in said[start:] if who == P][:RECALL_SAID]
        out.append((session, [line[:RECALL_CHARS] + ("…" if len(line) > RECALL_CHARS else "") for line in lines]))
    return out


def note_line(n, text):
    return f'- [not_{n:026d}] (project note, from "A session about something") {text}\n'


def shown_notes(notes, standing, matching, policy):
    """Which of `notes` (oldest first) a prompt shows under `policy`, as `render` and `render_chosen` choose."""
    sizes = [len(note_line(n, text)) for n, text in enumerate(notes)]
    shown, size = set(), 0

    def take(order, room):
        nonlocal size
        used = 0
        for at in order:
            if at in shown:
                continue
            if size > 0 and (used + sizes[at] > room or size + sizes[at] > NOTES_BYTES):
                break
            shown.add(at)
            used += sizes[at]
            size += sizes[at]

    newest = list(range(len(notes) - 1, -1, -1))
    if policy == "newest":
        take(newest, NOTES_BYTES)
    elif policy == "matches":
        take(matching, NOTES_BYTES)
        take(newest, NOTES_BYTES)
    else:
        if policy == "shares, marked":
            take([at for at in newest if at in standing], STANDING_BYTES)
        take(newest, NEWEST_BYTES)
        take(matching, NOTES_BYTES)
        take(newest, NOTES_BYTES)
    return shown


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--note", default="")
    parser.add_argument("--show", action="store_true", help="print what each query and task brings up")
    parser.add_argument("--dry", action="store_true", help="don't record the result")
    args = parser.parse_args()
    conn = index()
    decided = [s for s in SESSIONS if s[2]]
    holds = {name: re.compile(pattern) for name, _, pattern, _, _ in decided}
    messages = sum(len(said) for *_, said in SESSIONS)

    # Search.
    ways = {"every word (as it was)": lambda ws: search(conn, ws, [], HITS, 0),
            "every word, then some (as now)": lambda ws: search(conn, ws, telling(ws), HITS, FILLED)}
    rows = []
    for way, find in ways.items():
        none = listed = first = said = 0
        for name, (asked, _) in ASKS.items():
            hits = find(words(asked))
            sessions = list(dict.fromkeys(s for s, _, _ in hits))
            none += not hits
            listed += name in sessions
            first += sessions[:1] == [name]
            texts = {n: t for n, _, _, _, t in SESSIONS}[name]
            said += any(s == name and holds[name].search(texts[at][1].lower()) for s, at, _ in hits)
            if args.show:
                print(f"search · {way} · {name}: {asked!r} -> {sessions[:4]}")
        rows.append(f"| {way:<30} | {none:>9} | {listed:>14} | {first:>13} | {said:>24} |")

    # Recall: as built, and two variants that are measured only.
    variants = {"two shared words (as built)": ("message_text", SHARED),
                "one shared word": ("message_text", 1),
                "word endings taken off, two shared": ("message_stems", SHARED)}
    recall_rows = []
    for variant, (table, least) in variants.items():
        right = told = 0
        sizes = []
        for name, (_, task) in ASKS.items():
            block = recall(conn, task, table, least)
            text = "\n".join(line for _, lines in block for line in lines)
            right += any(session == name for session, _ in block)
            told += bool(holds[name].search(text.lower()))
            sizes.append(len(text) // 4)
            if args.show:
                print(f"recall · {variant} · {name}: {[s for s, _ in block]}")
        idle = [recall(conn, task, table, least) for task in UNRELATED]
        idle_sessions = sum(len(block) for block in idle)
        idle_size = sum(len(line) for block in idle for _, lines in block for line in lines) // 4
        recall_rows.append(
            f"| {variant:<34} | {right:>2} of {len(ASKS)} | {told:>2} of {len(ASKS)} | {sum(sizes) // len(sizes):>4} "
            f"| {max(sizes):>4} | {idle_sessions / len(UNRELATED):.1f} | {idle_size // len(UNRELATED):>4} |")

    # Notes: the sixteen decisions oldest, the fillers newer.
    notes = [note for _, _, _, note, _ in decided] + FILLERS
    standing = {at for at, s in enumerate(decided) if s[1]}
    for n, text in enumerate(notes):
        conn.execute("insert into note_text (text, note) values (?, ?)", (text, n))
    policies = ("newest", "matches", "shares", "shares, marked")
    needed = {policy: 0 for policy in policies}
    conventions = {policy: 0 for policy in policies}
    counts = {policy: 0 for policy in policies}
    for at, (name, (_, task)) in enumerate(ASKS.items()):
        match = query(asked_by(task), " OR ")
        matching = [int(n) for (n,) in conn.execute(
            "select note from note_text where note_text match ? order by rank", (match,))]
        for policy in policies:
            shown = shown_notes(notes, standing, matching, policy)
            needed[policy] += at in shown
            conventions[policy] += len(standing & shown)
            counts[policy] += len(shown)
    tasks = len(ASKS)
    note_rows = [f"| {policy:<15} | {needed[policy]:>2} of {tasks} | {conventions[policy] / tasks:.1f} of {len(standing)} "
                 f"| {counts[policy] / tasks:.0f} of {len(notes)} |" for policy in policies]

    stamp = datetime.datetime.now().strftime("%Y-%m-%d %H:%M")
    revision = subprocess.run(["git", "rev-parse", "--short", "HEAD"], cwd=REPO, capture_output=True,
                              text=True).stdout.strip()
    text = "\n".join([
        f"## {stamp} · memory-recall · no model", "",
        f"Revision {revision}; SQLite {sqlite3.sqlite_version}; {len(SESSIONS)} hand-written sessions "
        f"({messages} messages), {len(decided)} of them settling something. {args.note}".rstrip(), "",
        f"Search, {tasks} queries of a few words each:", "",
        "| how the index is asked         | no result | session listed | session first | the deciding message listed |",
        "| --- | --- | --- | --- | --- |", *rows, "",
        f"Recall from a new task's own words: {tasks} tasks a decision applies to, and {len(UNRELATED)} that nothing "
        f"applies to. Tokens are characters / 4 of what is shown.", "",
        "| how a match counts                 | right session recalled | decision shown | tokens, mean | most "
        "| sessions recalled for a task nothing applies to | tokens |",
        "| --- | --- | --- | --- | --- | --- | --- |", *recall_rows, "",
        f"Notes: {len(notes)} notes ({sum(len(note_line(n, t)) for n, t in enumerate(notes)):,} bytes, room for "
        f"{NOTES_BYTES:,}), the {len(decided)} decisions the oldest, {len(standing)} of them standing conventions. "
        f"Per task: whether the note it needs is shown, how many of the conventions are, and how many notes in all.", "",
        "| which notes are shown | the note needed | conventions shown | notes shown |",
        "| --- | --- | --- | --- |", *note_rows, "",
    ])
    print(text)
    if not args.dry:
        with HISTORY.open("a") as history:
            history.write("\n" + text)


if __name__ == "__main__":
    main()
