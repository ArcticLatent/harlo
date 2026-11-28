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
import math
import re
import shutil
import sqlite3
import subprocess
import tempfile
import time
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
    ("logging", True, r"\bibans?\b|nothing personal|personal data", "Logs are structured JSON and never hold personal data: no email addresses, no IBANs, only ids.", [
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
    ("midnight test", False, r"clock`? fixture|freeze|frozen", "test_reminder_schedule fails around midnight UTC unless time is frozen: tests that depend on today use the `clock` fixture.", [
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
    # Written after the sessions above had been measured, and measured as written: what is tuned on those
    # is checked on these.
    ("currencies", False, r"issue date|rate (of|on|at) the day|ecb", "An invoice keeps its own currency and the ECB rate of its issue date; amounts are never converted again when shown.", [
        (P, "A Swiss customer complained that last year's invoice shows a different euro total every time she opens it."),
        (A, "The page converts CHF to EUR with today's rate from the rates table each time it renders."),
        (P, "An invoice is a legal document, its numbers can't move. Keep the currency on the invoice and store the ECB rate of the issue date with it. Whatever we show later is computed from that stored rate, never from today's."),
        (A, "Added `currency` and `rate_at_issue` to invoices, filled from the ECB table on the issue date, and the page and PDF use only those. Backfilled the old invoices from the historical rates."),
    ]),
    ("voiding", False, r"\bvoid", "Invoices are never deleted: they are voided (status `void`, kept for ten years); DELETE /invoices answers 405.", [
        (P, "Support wants a delete button on invoices, customers keep making duplicates."),
        (A, "Added DELETE /invoices/{id}, which removes the invoice and its lines, and a button with a confirmation."),
        (P, "We can't remove invoices at all, tax law has us keep every issued number for ten years, gaps in the numbering get us fined. What we do is void them: status void, greyed out in the list, still there. Take the DELETE out, it should answer 405."),
        (A, "DELETE /invoices/{id} now answers 405. Added POST /invoices/{id}/void, which sets the status and a reason, and the list shows voided invoices struck through with a filter to hide them."),
    ]),
    ("idempotent jobs", False, r"idempoten", "Every background job is idempotent and carries an idempotency key: the worker can run a job twice after a crash.", [
        (P, "Three customers were charged twice last night. Find out what happened."),
        (A, "The worker was restarted in the middle of the charge job. On start it picks up unfinished jobs again, and the job charges the card before it marks itself done."),
        (P, "The worker running a job twice is by design, that's how it survives a crash. The jobs have to cope: every job gets an idempotency key and checks it before doing anything with a side effect. All of them, not only charging."),
        (A, "Jobs now take an idempotency key derived from what they act on; the charge job passes it to the payment provider and records it before charging. Went through the other four jobs and gave them the same check."),
    ]),
    ("translations", True, r"\bt\(|locale", "No user-facing text is written into templates or components: every string goes through t() with its key in locales/en.json.", [
        (P, "Add a banner to the dashboard that says when the trial ends."),
        (A, "Added a banner component with the text 'Your trial ends in {days} days' and a link to the plans."),
        (P, "The text can't live in the component. We ship in four languages; everything a user reads goes through t() with a key, and the English goes in locales/en.json. The translators pick new keys up from there every Friday."),
        (A, "Moved the text to locales/en.json as dashboard.trial_banner and the component calls t('dashboard.trial_banner', {days}). Added the key to the other three locale files as untranslated."),
    ]),
    ("access checks", True, r"require\(|service layer", "Access is checked in the service layer with require(account, '<scope>'), never in route handlers: the CLI and the jobs skip the handlers.", [
        (P, "Only owners should be able to change the bank details of an account."),
        (A, "Added a check to the PUT /account/bank handler that answers 403 unless the user's role is owner."),
        (P, "Not in the handler. The admin CLI and the import job call the service directly, and a check in the handler doesn't exist for them; that's how an intern changed a customer's IBAN from the CLI in the spring. Checks go in the service function, with require(account, 'bank:write')."),
        (A, "Moved it: update_bank_details calls require(account, 'bank:write') first, the handler has no check of its own, and the CLI command gets the same refusal. Added bank:write to the owner role only."),
    ]),
    ("uploads", False, r"presign", "Files go from the browser straight to object storage with a presigned URL; the app server never receives or proxies file bytes.", [
        (P, "Let people upload their logo for the invoice header."),
        (A, "Added POST /account/logo, which takes a multipart upload, resizes the image and saves it to the bucket."),
        (P, "The app servers have 512 MB each and one 40 MB upload took a node down in January. Files never pass through the app: the browser asks for a presigned URL and puts the file in the bucket itself, then tells us the key."),
        (A, "POST /account/logo/upload-url returns a presigned PUT URL limited to 2 MB and image types; the browser uploads there and then calls POST /account/logo with the key. The resize runs in the worker."),
    ]),
    ("full text search", False, r"tsvector|postgres full", "Search is Postgres full-text search (a tsvector column with a GIN index); no Elasticsearch or other search service.", [
        (P, "Searching invoices by customer name is slow and misses names with accents."),
        (A, "It is a LIKE '%name%' over the join. I can set up Elasticsearch with an index of invoices and customers that we keep in sync."),
        (P, "Ops won't run another service for this, we asked last year. Do it in Postgres: a tsvector column with unaccent, a GIN index, and websearch_to_tsquery for what the user types."),
        (A, "Added a generated tsvector column over customer name, invoice number and notes with the unaccent dictionary, a GIN index, and the endpoint ranks with ts_rank. 'Müller' and 'Muller' both find it now, in 12 ms."),
    ]),
    ("new dependencies", True, r"dependenc", "No new runtime dependency is added without asking first; the standard library is preferred, and every dependency is pinned in requirements.txt.", [
        (P, "The reminder emails should say 'in 3 days' or 'tomorrow' instead of the date."),
        (A, "Installed the `humanize` package and used naturaltime for the due date in the reminder template."),
        (P, "Please don't add packages on your own. Every dependency is something security has to review and we have to keep patched. Ask first, and try the standard library before that; for this, ten lines of our own do it."),
        (A, "Removed humanize from requirements.txt and wrote due_in_words() in app/text.py with tests: 'today', 'tomorrow', 'in N days', 'N days ago'."),
    ]),
    ("extract function", None, None, None, [
        (P, "build_statement is 200 lines. Split the part that groups payments by month into its own function."),
        (A, "Extracted group_by_month(payments) with its own tests; build_statement calls it. No behaviour changed."),
    ]),
    ("cron syntax", None, None, None, [
        (P, "What does '15 3 * * 1-5' mean in the worker's schedule file?"),
        (A, "At 03:15 on Monday to Friday. The five fields are minute, hour, day of month, month and day of week."),
    ]),
]

# How many of the sessions above came first: the ones the first measurements were made on.
FIRST = 24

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
    # Held out, as their sessions are.
    "currencies": ("exchange rate conversion currency", "Show the invoice total in the customer's own currency on the PDF."),
    "voiding": ("delete invoice removing records", "Add a button to remove a draft invoice the user created by mistake."),
    "idempotent jobs": ("job runs twice duplicate", "Add a nightly job that charges the saved card for overdue invoices."),
    "translations": ("translations hardcoded text templates", "Add an empty-state message to the payments list."),
    "access checks": ("where to check access rights", "Add an endpoint that lets accountants export all customers."),
    "uploads": ("file upload size memory", "Let customers attach a receipt image to a payment."),
    "full text search": ("search engine elasticsearch", "Make the customer list searchable by name and VAT number."),
    "new dependencies": ("adding a library dependency", "Parse the dates in the bank's new statement format."),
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
    # Held out.
    "Bump the copyright year in the footer.",
    "Explain what the fixtures in conftest.py do.",
    "The CI badge in the README is broken, fix the link.",
    "Run the linter and fix what it reports in app/utils.",
    "What is the difference between the staging and production compose files?",
    "Rename the `tmp` variables in the report builder to something readable.",
    "Add a .editorconfig.",
    "Why does `make dev` print a deprecation warning?",
]

# Notes that are no convention and no decision about the code: what was observed, and how things were.
OBSERVED = [
    "The supplier API answers 502 most Sunday nights between 02:00 and 04:00 UTC; retries after 04:00 go through.",
    "The staging database is restored from production every Monday, with emails and IBANs scrambled.",
    "The largest account has 310,000 invoices; anything that lists invoices is tried against it before release.",
    "The finance team closes the books on the third working day of the month and wants no deploys that day.",
    "Safari on iOS 15 doesn't support the date input the way the others do; the reminders form has a fallback.",
    "The payment provider's sandbox rejects amounts that end in 13 cents, on purpose, to test declines.",
    "Until March 2024 the app ran on Heroku; it runs on three Hetzner machines behind nginx since then.",
    "The first version of the reports was a set of Jupyter notebooks; app/reports replaced them in 2023.",
    "Dana wrote the original PDF templates and is the one to ask about the layout of the invoice header.",
    "In 2022 invoices were numbered per customer; since 2023 they are numbered per account and year.",
    "The mobile app was a React Native prototype for a year before the native apps replaced it.",
    "The old cron host was switched off in June; every schedule now lives in the worker's schedule file.",
]

# What some of the decisions said before they changed: replaced notes, which no session must be shown.
OUTDATED = {
    "money": "Money is a Decimal with two places in the API, sent as a string.",
    "pagination": "List endpoints take limit and offset, 50 rows by default.",
    "pdf export": "PDFs are made with wkhtmltopdf, installed in the image.",
    "feature flags": "Feature flags are rows in the flags table, switched per account in the admin.",
    "test database": "Integration tests run on SQLite in memory to keep the suite fast.",
    "full text search": "Search goes through the Elasticsearch cluster ops set up for the logs.",
}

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
# The session that what was said in other projects is filed under here.
ELSEWHERE = "\x00elsewhere"
RECALL_NEAR, RECALL_WEIGHT = 2, 1.75
# Floors tried for a word to count at all, in hundredths of a rare word.
FLOORS = (40, 50, 60)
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


class Index:
    """The conversations in an index made as the server's is, and in one with word endings taken off."""

    TABLES = {"plain": "message_text", "stems": "message_stems"}

    def __init__(self, elsewhere=()):
        """`elsewhere`: texts said in other projects. The server's index is one for all of them, so they
        count in how common a word is; a search here never lists them."""
        self.conn = conn = sqlite3.connect(":memory:")
        conn.execute("create virtual table message_text using fts5(text, session unindexed, at unindexed)")
        # (The server's index doesn't take word endings off: this one is measured, not built.)
        conn.execute("create virtual table message_stems using fts5(text, session unindexed, at unindexed, "
                     "tokenize = 'porter unicode61')")
        conn.execute("create virtual table stemmer using fts5(t, tokenize = 'porter unicode61')")
        for table in ("message_text", "message_stems", "stemmer"):
            conn.execute(f"create virtual table {table}_words using fts5vocab({table}, 'row')")
        conn.execute("create virtual table note_text using fts5(text, note unindexed)")
        self.said = {name: said for name, _, _, _, said in SESSIONS}
        self.count = 0
        for name, said in self.said.items():
            for at, (_, text) in enumerate(said):
                self.count += 1
                for table in ("message_text", "message_stems"):
                    conn.execute(f"insert into {table} (text, session, at) values (?, ?, ?)", (text, name, at))
        for at, text in enumerate(elsewhere):
            self.count += 1
            for table in ("message_text", "message_stems"):
                conn.execute(f"insert into {table} (text, session, at) values (?, ?, ?)", (text, ELSEWHERE, at))
        self.stems = {}

    def key(self, word, index):
        """What `word` is in `index`: itself, or its stem."""
        if index == "plain":
            return word
        if word not in self.stems:
            self.conn.execute("insert into stemmer (rowid, t) values (1, ?)", (word,))
            self.stems[word] = self.conn.execute("select term from stemmer_words").fetchone()[0]
            self.conn.execute("delete from stemmer")
        return self.stems[word]

    def keys(self, text, index):
        return {self.key(word, index) for word in words(text)}

    def weight(self, key, index):
        """How much a shared word says: bm25's inverse document frequency of it among the messages."""
        row = self.conn.execute(f"select doc from {self.TABLES[index]}_words where term = ?", (key,)).fetchone()
        df = row[0] if row else 0
        return math.log((self.count - df + 0.5) / (df + 0.5) + 1)

    def search(self, every, some, limit, fill, index="plain"):
        """The messages a search lists, as `Store::search` finds them, each with how many words its part shares."""
        table = self.TABLES[index]

        def ask(match, most):
            rows = self.conn.execute(
                f"select session, at, snippet({table}, 0, char(1), char(2), '…', ?), rank from {table} "
                f"where {table} match ? and session != ? order by rank limit ?",
                (PART, match, ELSEWHERE, most)).fetchall()
            return [{"session": s, "at": int(at), "rank": -rank,
                     "part": len({self.key(w.lower(), index) for w in re.findall("\x01(.*?)\x02", part)})}
                    for s, at, part, rank in rows]
        hits = ask(query(every, " "), limit) if every else []
        if len(hits) < fill and some and (some != every or len(every) > 1):
            for hit in ask(query(some, " OR "), fill):
                if len(hits) >= fill:
                    break
                if not any((h["session"], h["at"]) == (hit["session"], hit["at"]) for h in hits):
                    hits.append(hit)
        return hits

    def candidates(self, prompt, index):
        """The sessions recall could bring for `prompt`, best match first, each with what a rule can judge it by.

        `part`: the words of the prompt in the matched part of the message (what the server counted first).
        `words`: those in the whole message. `weight`: the same, each word counted by how rare it is.
        `share`: that weight as a share of the weight of all the prompt's words. `rank`: bm25.
        `said`: what the prompt's words are worth in what the person said around the match (the request the
        match belongs to, two things they said before it and two after), counted in rare words: a word
        that only one message has is 1, a word many have next to nothing.
        """
        some = asked_by(prompt)
        keys = list(dict.fromkeys(self.key(word, index) for word in some))
        whole = sum(self.weight(key, index) for key in keys) or 1.0
        found = {}
        for hit in self.search([], some, RECALL_LOOKED, RECALL_LOOKED, index):
            if hit["session"] in found:
                continue
            said = self.keys(self.said[hit["session"]][hit["at"]][1], index)
            shared = [key for key in keys if key in said]
            weight = sum(self.weight(key, index) for key in shared)
            around = self.around(hit["session"], hit["at"])
            near = set().union(*(self.keys(text, index) for text in around))
            rare = [self.rarity(key, index) for key in keys if key in near]
            found[hit["session"]] = {**hit, "words": len(shared), "weight": weight, "share": weight / whole,
                                     "said": sum(rare),
                                     **{f"said{floor}": sum(r for r in rare if r >= floor / 100) for floor in FLOORS}}
        return list(found.values())

    def rarity(self, key, index):
        """How much a word says, as the server counts it for recall: 1 for a word that one message has."""
        return self.weight(key, index) / math.log((self.count - 1 + 0.5) / 1.5 + 1)

    def around(self, session, at):
        """What the person said around the message at `at`: its request, two before and two after."""
        said = self.said[session]
        own = max(i for i in range(at + 1) if said[i][0] == P)
        persons = [i for i, (who, _) in enumerate(said) if who == P]
        place = persons.index(own)
        return [said[i][1] for i in persons[max(place - RECALL_NEAR, 0):place + RECALL_NEAR + 1]]

    def said_from(self, session, at):
        """What recall shows of a session matched at `at`: the request it belongs to, then what the person said."""
        said = self.said[session]
        start = max(i for i in range(at + 1) if said[i][0] == P)
        lines = [text for who, text in said[start:] if who == P][:RECALL_SAID]
        return [line[:RECALL_CHARS] + ("…" if len(line) > RECALL_CHARS else "") for line in lines]


def recalled(candidates, by, least, beside=0.0):
    """The sessions a rule recalls: those with `by` at `least`, two at most, the second only when its
    `by` is `beside` of the first's."""
    kept = [c for c in candidates if c[by] >= least][:RECALLED]
    if len(kept) > 1 and kept[1][by] < beside * kept[0][by]:
        kept = kept[:1]
    return kept


def judge(index, kind, rule, asks, unrelated, holds):
    """How a rule does on tasks a decision applies to (`asks`) and tasks nothing applies to (`unrelated`)."""
    right = told = others = 0
    sizes = []
    for name, (_, task) in asks.items():
        kept = recalled(index.candidates(task, kind), *rule)
        text = "\n".join(line for c in kept for line in index.said_from(c["session"], c["at"]))
        right += any(c["session"] == name for c in kept)
        told += bool(holds[name].search(text.lower()))
        others += sum(c["session"] != name for c in kept)
        sizes.append(len(text) // 4)
    idle = [recalled(index.candidates(task, kind), *rule) for task in unrelated]
    idle_size = sum(len(line) for kept in idle for c in kept for line in index.said_from(c["session"], c["at"])) // 4
    return {"right": right, "told": told, "others": others, "tokens": sum(sizes) // max(len(sizes), 1),
            "idle tasks": sum(bool(kept) for kept in idle), "idle sessions": sum(len(kept) for kept in idle),
            "idle tokens": idle_size // max(len(unrelated), 1)}


def note_line(n, text, standing):
    kind = "convention" if standing else "note"
    return f'- [not_{n:026d}] (project {kind}, from "A session about something") {text}\n'


def shown_notes(notes, standing, matching, marks=True, shares=(STANDING_BYTES, NEWEST_BYTES)):
    """Which of `notes` (oldest first, the holding ones) a prompt shows, as `render_chosen` chooses.

    `standing`: the places of the notes marked as conventions. `matching`: the places of those the task's
    words match, best first; none for a prompt chosen without a task. Without `marks`, the marks aren't read.
    """
    sizes = [len(note_line(n, text, n in standing)) for n, text in enumerate(notes)]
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
    if marks:
        take([at for at in newest if at in standing], shares[0])
        take(newest, shares[1])
    take(matching, NOTES_BYTES)
    take(newest, NOTES_BYTES)
    return shown


def notes_part(index, decided, tasks):
    """How the ways of choosing notes do on a large collection of mixed notes; the report's lines."""
    conn = index.conn
    # Oldest first: the decisions with what was observed among them, then eighty newer notes about other
    # things. What some decisions said before they changed is kept too, replaced: never to be shown.
    notes, kinds = [], []
    observed = list(OBSERVED)
    for at, (name, standing, _, text, _) in enumerate(decided):
        notes.append(text)
        kinds.append(("convention" if standing else "decision", name))
        if at % 2 == 1 and observed:
            notes.append(observed.pop(0))
            kinds.append(("observed", None))
    for text in FILLERS:
        notes.append(text)
        kinds.append(("other", None))
    conn.execute("delete from note_text")
    for n, text in enumerate(notes):
        conn.execute("insert into note_text (text, note) values (?, ?)", (text, n))
    # (Replaced notes are in the index, as in the server's, and are passed over when notes are chosen.)
    for n, text in enumerate(OUTDATED.values(), len(notes)):
        conn.execute("insert into note_text (text, note) values (?, ?)", (text, n))
    conventions = {n for n, (kind, _) in enumerate(kinds) if kind == "convention"}
    others = [n for n, (kind, _) in enumerate(kinds) if kind == "other"]
    place = {name: n for n, (_, name) in enumerate(kinds) if name}

    def matching(task):
        found = [int(n) for (n,) in conn.execute(
            "select note from note_text where note_text match ? order by rank", (query(asked_by(task), " OR "),))]
        return [n for n in found if n < len(notes)]

    def row(label, standing, by_task, marks=True, shares=(STANDING_BYTES, NEWEST_BYTES)):
        needed = needed_convention = kept = total = 0
        for name, (_, task) in tasks.items():
            shown = shown_notes(notes, standing, matching(task) if by_task else [], marks, shares)
            needed += place[name] in shown
            needed_convention += place[name] in shown and place[name] in conventions
            kept += len(conventions & shown)
            total += len(shown)
        n = len(tasks)
        of_conventions = sum(place[name] in conventions for name in tasks)
        return (f"| {label:<82} | {needed:>2} of {n} | {needed_convention} of {of_conventions} "
                f"| {needed - needed_convention:>2} of {n - of_conventions} | {kept / n:.1f} of {len(conventions)} "
                f"| {total / n:.0f} |")

    size = sum(len(note_line(n, text, n in conventions)) for n, text in enumerate(notes))
    lines = [
        f"Notes: {len(notes)} that hold ({size:,} bytes; a prompt has room for {NOTES_BYTES:,}) and "
        f"{len(OUTDATED)} replaced ones. Oldest are the {len(decided)} decisions ({len(conventions)} of them "
        f"standing conventions) with {len(OBSERVED)} notes of what was observed or how things were among them; "
        f"newest are {len(FILLERS)} notes about other things. For each of the {len(tasks)} tasks: whether the note "
        f"it needs is shown (a convention, or a decision about one part), how many of the conventions are shown, "
        f"and how many notes in all. A replaced note is never shown, in any row.", "",
        "| which notes are shown | the note needed | when it is a convention | when it is a decision "
        "| conventions shown | notes shown |",
        "| --- | --- | --- | --- | --- | --- |",
        row("the newest (as it was)", set(), False, marks=False),
        row("conventions marked, then the newest (now, switch off)", conventions, False),
        row("the task's matches and the newest, no marks", set(), True, marks=False),
        row("conventions marked, the newest, the task's matches (switch on)", conventions, True),
    ]
    # Marks where they don't belong: asked for on every note about other things, as an agent that marks
    # too freely asks. A mark is made only while the marked notes fit their share of the room.
    def marked(order):
        standing, used = set(), 0
        for at in order:
            size = len(note_line(at, notes[at], True))
            if used + size <= STANDING_BYTES:
                standing.add(at)
                used += size
        return standing

    after = marked(sorted(conventions) + others)
    before = marked(others + sorted(conventions))
    lines += [
        row(f"the same, a mark asked for on every other note after them ({len(after - conventions)} fit)",
            after, True),
        row(f"the same, asked for before them ({len(before & conventions)} of the conventions still fit)",
            before, True),
        row("without that limit: every note marked", set(range(len(notes))), True),
    ]
    return lines


def costs(texts, target, asks):
    """What a second index with word endings taken off costs in a store of `target` messages; the report's lines."""
    folder = Path(tempfile.mkdtemp(prefix="harlo-recall-bench-"))
    rows = [(texts[n % len(texts)], f"ses_{n // 40:08d}", f"msg_{n:010d}") for n in range(target)]
    plain = "create virtual table message_text using fts5(text, session unindexed, message unindexed)"
    ways = {
        "the index as it is": [plain],
        "with a second index of stems, the text kept twice": [
            plain, "create virtual table stems using fts5(text, session unindexed, message unindexed, "
                   "tokenize = 'porter unicode61')"],
        "with a second index of stems, the text kept once": [
            plain, "create virtual table stems using fts5(text, content = '', contentless_delete = 1, "
                   "tokenize = 'porter unicode61')"],
        "one index, of stems, in place of the one there is": [
            "create virtual table stems using fts5(text, session unindexed, message unindexed, "
            "tokenize = 'porter unicode61')"],
    }
    every = [query(words(asked), " ") for asked, _ in asks.values()]
    any4 = [query(telling(words(asked))[:4], " OR ") for asked, _ in asks.values()]
    any12 = [query(asked_by(task)[:12], " OR ") for _, task in asks.values()]
    lines, base = [], None
    try:
        for label, tables in ways.items():
            path = folder / "store.db"
            for old in folder.glob("store.db*"):
                old.unlink()
            conn = sqlite3.connect(path)
            conn.execute("pragma journal_mode = wal")
            for table in tables:
                conn.execute(table)
            names = [re.search(r"table (\w+)", table).group(1) for table in tables]
            began = time.perf_counter()
            for start in range(0, len(rows), 200):
                with conn:
                    for n, (text, session, message) in enumerate(rows[start:start + 200], start + 1):
                        for name, table in zip(names, tables):
                            if "content = ''" in table:
                                conn.execute(f"insert into {name} (rowid, text) values (?, ?)", (n, text))
                            else:
                                conn.execute(f"insert into {name} (rowid, text, session, message) values (?, ?, ?, ?)",
                                             (n, text, session, message))
            took = time.perf_counter() - began
            conn.execute("pragma wal_checkpoint(truncate)")
            size = path.stat().st_size
            base = base or (size, took)

            def timed(sql, matches):
                times = []
                for match in matches:
                    for _ in range(3):
                        start = time.perf_counter()
                        conn.execute(sql, (match,)).fetchall()
                        times.append((time.perf_counter() - start) * 1000)
                times.sort()
                return times[len(times) // 2]
            searched = names[-1]
            if "content = ''" in tables[-1]:
                # (An index that keeps no text names only the row: the message is read from the other.)
                sql = ("select m.session, m.message from stems s join message_text m on m.rowid = s.rowid "
                       "where stems match ? order by s.rank limit 12")
            else:
                sql = (f"select session, message, snippet({searched}, 0, '', '', '…', 16) from {searched} "
                       f"where {searched} match ? order by rank limit 12")
            lines.append(
                f"| {label:<50} | {size / 1e6:>6.1f} | {(size - base[0]) / 1e6:>+6.1f} | {took / target * 1e6:>5.0f} "
                f"| {(took - base[1]) / target * 1e6:>+5.0f} | {timed(sql, every):>5.1f} | {timed(sql, any4):>5.1f} "
                f"| {timed(sql, any12):>6.1f} |")
            conn.close()
    finally:
        shutil.rmtree(folder, ignore_errors=True)
    return lines


def real_texts(store):
    """What was said in the sessions of a Harlo store, read without changing it."""
    conn = sqlite3.connect(f"file:{store}?mode=ro", uri=True)
    try:
        return [text for (text,) in conn.execute("select text from message_text") if text and text.strip()]
    finally:
        conn.close()


# The rules for recall that are reported: a name, what a match is judged by, how much of it is needed,
# and how much of the first session's the second needs.
RULES_SHOWN = [
    ("two of the task's words (as built first)", ("part", 2, 0.0)),
    ("three of the task's words", ("words", 3, 0.0)),
    ("its words in what the person said, worth 1.75 rare", ("said", RECALL_WEIGHT, 0.0)),
]


def sweep(index, kind, asks, unrelated, holds):
    """Every rule tried, for choosing one: its numbers on the tasks given."""
    rules = [("part", n, 0.0) for n in (1, 2, 3)] + [("words", n, 0.0) for n in (2, 3, 4)]
    rules += [("weight", w / 2, b) for w in range(4, 21) for b in (0.0, 0.8)]
    rules += [("share", s / 20, b) for s in range(4, 15) for b in (0.0, 0.8)]
    rules += [("rank", r / 2, b) for r in range(4, 25, 2) for b in (0.0, 0.8)]
    rules += [("said", w / 4, b) for w in range(4, 13) for b in (0.0, 0.8)]
    rules += [(f"said{floor}", w / 4, 0.0) for floor in FLOORS for w in range(3, 10)]
    return [(rule, judge(index, kind, rule, asks, unrelated, holds)) for rule in rules]


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--note", default="")
    parser.add_argument("--show", action="store_true", help="print what each query and task brings up")
    parser.add_argument("--sweep", action="store_true", help="print every recall rule tried, and stop")
    parser.add_argument("--dry", action="store_true", help="don't record the result")
    parser.add_argument("--store", metavar="DB", help="a Harlo store whose sessions' texts are the messages of the "
                        "store the costs are measured in (read only); without it, the sessions written here")
    parser.add_argument("--messages", type=int, default=100_000, help="how many messages that store has")
    parser.add_argument("--among", metavar="DB", help="with --sweep: count how common a word is with this "
                        "store's texts in the index too, as other projects' (read only)")
    args = parser.parse_args()
    index = Index(real_texts(args.among) if args.among else ())
    decided = [s for s in SESSIONS if s[2]]
    holds = {name: re.compile(pattern) for name, _, pattern, _, _ in decided}
    first = {s[0] for s in SESSIONS[:FIRST]}
    tuned = {name: ask for name, ask in ASKS.items() if name in first}
    held = {name: ask for name, ask in ASKS.items() if name not in first}
    idle_tuned, idle_held = UNRELATED[:8], UNRELATED[8:]

    if args.sweep:
        for kind in ("plain", "stems"):
            print(f"\n{kind}: rule, then on the first tasks and on the held-out ones: right session, decision "
                  f"shown, other sessions, unrelated tasks with a recall")
            for rule, on_tuned in sweep(index, kind, tuned, idle_tuned, holds):
                on_held = judge(index, kind, rule, held, idle_held, holds)
                show = lambda r: f"{r['right']:>2} {r['told']:>2} {r['others']:>2} {r['idle tasks']:>2}"
                print(f"  {rule[0]:<6} {rule[1]:>5} second {rule[2]:.1f} | {show(on_tuned)} | {show(on_held)}")
        return

    # Search.
    ways = {"every word (as it was)": lambda ws: index.search(ws, [], HITS, 0),
            "every word, then some (as now)": lambda ws: index.search(ws, telling(ws), HITS, FILLED),
            "the same, in an index of stems": lambda ws: index.search(ws, telling(ws), HITS, FILLED, "stems")}
    search_rows = []
    for way, find in ways.items():
        counts = {"none": [0, 0], "listed": [0, 0], "first": [0, 0], "said": [0, 0]}
        for name, (asked, _) in ASKS.items():
            hits = find(words(asked))
            sessions = list(dict.fromkeys(h["session"] for h in hits))
            got = {"none": not hits, "listed": name in sessions, "first": sessions[:1] == [name],
                   "said": any(h["session"] == name and holds[name].search(index.said[name][h["at"]][1].lower())
                               for h in hits)}
            for key, value in got.items():
                counts[key][0] += value
                counts[key][1] += value and name in held
            if args.show:
                print(f"search · {way} · {name}: {asked!r} -> {sessions[:4]}")
        cell = lambda key: f"{counts[key][0]:>2} ({counts[key][1]})"
        search_rows.append(f"| {way:<30} | {cell('none')} | {cell('listed')} | {cell('first')} | {cell('said')} |")

    # Recall.
    recall_rows = []
    for kind in ("plain", "stems"):
        for label, rule in RULES_SHOWN:
            on_tuned = judge(index, kind, rule, tuned, idle_tuned, holds)
            on_held = judge(index, kind, rule, held, idle_held, holds)
            both = judge(index, kind, rule, ASKS, UNRELATED, holds)
            recall_rows.append(
                f"| {'as it is' if kind == 'plain' else 'stems':<8} | {label:<50} "
                f"| {both['right']:>2} ({on_held['right']}) | {both['told']:>2} ({on_held['told']}) "
                f"| {both['others']:>2} ({on_held['others']}) | {both['tokens']:>3} "
                f"| {both['idle tasks']:>2} ({on_held['idle tasks']}) | {both['idle tokens']:>3} |")
            if args.show:
                for name, (_, task) in ASKS.items():
                    kept = recalled(index.candidates(task, kind), *rule)
                    print(f"recall · {kind} · {label} · {name}: {[c['session'] for c in kept]}")

    # Costs.
    texts = real_texts(args.store) if args.store else [text for said in index.said.values() for _, text in said]
    mean = sum(len(text) for text in texts) // len(texts)
    cost_rows = costs(texts, args.messages, ASKS)

    stamp = datetime.datetime.now().strftime("%Y-%m-%d %H:%M")
    revision = subprocess.run(["git", "rev-parse", "--short", "HEAD"], cwd=REPO, capture_output=True,
                              text=True).stdout.strip()
    related, idle = len(ASKS), len(UNRELATED)
    text = "\n".join([
        f"## {stamp} · memory-recall · no model", "",
        f"Revision {revision}; SQLite {sqlite3.sqlite_version}; {len(SESSIONS)} hand-written sessions "
        f"({index.count} messages), {len(decided)} of them settling something. In brackets: of the "
        f"{len(held)} sessions and {len(idle_held)} unrelated tasks written after the first measurements, which "
        f"nothing was tuned on. {args.note}".rstrip(), "",
        f"Search, {related} queries of a few words each:", "",
        "| how the index is asked         | no result | session listed | session first | the deciding message listed |",
        "| --- | --- | --- | --- | --- |", *search_rows, "",
        f"Recall from a new task's own words: {related} tasks a decision applies to, {idle} that nothing applies "
        f"to. Tokens are characters / 4 of what is shown, a task.", "",
        "| index    | a session is recalled when its best match has | right session | decision shown "
        "| other sessions recalled | tokens | unrelated tasks with a recall | tokens |",
        "| --- | --- | --- | --- | --- | --- | --- | --- |", *recall_rows, "",
        *notes_part(index, decided, ASKS), "",
        f"What an index of stems costs, in a store of {args.messages:,} messages "
        f"({'what was said in the sessions of a Harlo store, real agents at work' if args.store else 'the sessions here'}"
        f", {len(texts):,} texts of {mean} characters on average, repeated). Milliseconds are the median of one "
        f"search for the best 12 matches.", "",
        "| the store's index of messages                      | MB | more | µs to add a message | more "
        "| every word of a query | any of 4 words | any of a task's 12 |",
        "| --- | --- | --- | --- | --- | --- | --- | --- |", *cost_rows, "",
    ])
    print(text)
    if not args.dry:
        with HISTORY.open("a") as history:
            history.write("\n" + text)


if __name__ == "__main__":
    main()
