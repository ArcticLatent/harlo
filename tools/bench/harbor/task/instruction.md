This folder holds sqlite-utils, a Python library and command-line tool for SQLite databases. Add a feature to it: deleting duplicate rows from a table.

**The Python method**, on `Table` in `sqlite_utils/db.py`:

`table.delete_duplicates(columns=None, keep="first", dry_run=False)`

- Two rows are duplicates when they have the same values in every one of `columns`. NULL counts as equal to NULL.
- With no `columns`, every column that isn't part of the primary key is compared. If that leaves no column, nothing is a duplicate.
- One row of each set of duplicates stays: with `keep="first"` the one that comes first by rowid, with `keep="last"` the one that comes last. A `WITHOUT ROWID` table has no rowid: there the primary key gives the order, compound keys included.
- It returns how many rows it deleted, as an `int`. With `dry_run=True` it returns how many it would delete, and changes nothing.
- Any other `keep` raises `ValueError`. A column the table doesn't have raises `InvalidColumns`, and a table that doesn't exist raises `NoTable`; nothing is deleted then.
- Table and column names with spaces, quotes or SQL keywords in them work.
- Like the library's other methods that write, it works inside a transaction the caller has open, and doesn't commit that transaction.

**The command**: `sqlite-utils delete-duplicates PATH TABLE [COLUMNS]...`

- Its options are `--keep first|last` (first by default), `--dry-run`, and `--load-extension` as the other commands have it.
- It prints `Deleted 3 duplicate rows from creatures`, or with `--dry-run`, `Would delete 3 duplicate rows from creatures`. For one row it says `1 duplicate row`.
- A table or column that doesn't exist ends it with an ordinary command-line error (exit code 1 and a message), not a traceback.

Follow the project's conventions. Add tests for the method and the command to the project's test suite. Document both: a section in `docs/python-api.rst` and one in `docs/cli.rst`, next to related ones, and bring the generated command reference up to date the way the project does it (it uses `cog`). Leave the changelog and the version alone. The whole test suite, `cog --check README.md docs/*.rst` and `black . --check` must pass when you're done. Don't commit.
