"""What the instruction asks for, checked from outside. The agent never sees this file."""

import sqlite3

import pytest
from click.testing import CliRunner

from sqlite_utils import Database, cli
from sqlite_utils.db import InvalidColumns, NoTable


@pytest.fixture
def db():
    db = Database(memory=True)
    db["creatures"].insert_all(
        [
            {"id": 1, "name": "Cleo", "species": "dog", "age": 5},
            {"id": 2, "name": "Cleo", "species": "dog", "age": 5},
            {"id": 3, "name": "Pancakes", "species": "dog", "age": 4},
            {"id": 4, "name": "Cleo", "species": "dog", "age": 6},
            {"id": 5, "name": "Azi", "species": None, "age": None},
            {"id": 6, "name": "Azi", "species": None, "age": None},
        ],
        pk="id",
    )
    return db


def ids(db, table="creatures", column="id"):
    return [row[column] for row in db.query(f"select [{column}] from [{table}] order by [{column}]")]


def test_defaults_compare_all_but_the_primary_key(db):
    result = db["creatures"].delete_duplicates()
    assert result == 2 and isinstance(result, int) and not isinstance(result, bool)
    assert ids(db) == [1, 3, 4, 5]


@pytest.mark.parametrize("columns", (["name", "species"], ("name", "species")))
def test_columns(db, columns):
    assert db["creatures"].delete_duplicates(columns) == 3
    assert ids(db) == [1, 3, 5]


def test_keep_last(db):
    assert db["creatures"].delete_duplicates(["name"], keep="last") == 3
    assert ids(db) == [3, 4, 6]


def test_dry_run_changes_nothing(db):
    assert db["creatures"].delete_duplicates(["name"], dry_run=True) == 3
    assert ids(db) == [1, 2, 3, 4, 5, 6]


def test_twice_finds_nothing_more(db):
    db["creatures"].delete_duplicates()
    assert db["creatures"].delete_duplicates() == 0


def test_a_table_with_no_primary_key():
    db = Database(memory=True)
    db["log"].insert_all([{"a": 1, "b": None}, {"a": 1, "b": None}, {"a": 2, "b": None}])
    assert db["log"].delete_duplicates() == 1
    assert [tuple(r) for r in db.execute("select rowid, a from log order by rowid")] == [(1, 1), (3, 2)]


def test_text_primary_key_goes_by_rowid():
    db = Database(memory=True)
    db["t"].insert_all([{"id": "z", "v": 1}, {"id": "a", "v": 1}], pk="id")
    assert db["t"].delete_duplicates() == 1
    assert ids(db, "t") == ["z"]


@pytest.mark.parametrize("keep,left", (("first", [("a", 2), ("b", 1)]), ("last", [("b", 1), ("b", 9)])))
def test_without_rowid_and_a_compound_key(keep, left):
    db = Database(memory=True)
    db.execute("create table t (k text, n integer, v text, primary key (k, n)) without rowid")
    db["t"].insert_all([{"k": "b", "n": 9, "v": "x"}, {"k": "b", "n": 1, "v": "y"}, {"k": "a", "n": 2, "v": "x"}])
    assert db["t"].delete_duplicates(keep=keep) == 1
    assert [tuple(r) for r in db.execute("select k, n from t order by k, n")] == left


def test_only_key_columns_means_no_duplicates():
    db = Database(memory=True)
    db.execute("create table t (a integer, b integer, primary key (a, b))")
    db["t"].insert_all([{"a": 1, "b": 1}, {"a": 1, "b": 2}])
    assert db["t"].delete_duplicates() == 0
    assert db["t"].count == 2


def test_awkward_names():
    db = Database(memory=True)
    db.execute('create table "the ""group"" table" (id integer primary key, "order" text, "a ""b"" c" text)')
    db.execute('insert into "the ""group"" table" values (1, \'x\', \'y\'), (2, \'x\', \'y\'), (3, \'x\', \'z\')')
    table = db['the "group" table']
    assert table.delete_duplicates(["order", 'a "b" c']) == 1
    assert table.delete_duplicates(["order"]) == 1
    assert table.count == 1


def test_mistakes_delete_nothing(db):
    with pytest.raises(ValueError):
        db["creatures"].delete_duplicates(keep="newest")
    with pytest.raises(InvalidColumns):
        db["creatures"].delete_duplicates(["name", "nope"])
    with pytest.raises(NoTable):
        db["missing"].delete_duplicates()
    assert db["creatures"].count == 6


def test_the_callers_transaction_stays_open(db):
    db.execute("begin")
    db["creatures"].delete_duplicates()
    assert db.conn.in_transaction
    db.execute("rollback")
    assert db["creatures"].count == 6


def test_it_is_saved_when_no_transaction_is_open(tmp_path):
    path = str(tmp_path / "t.db")
    db = Database(path)
    db["t"].insert_all([{"a": 1}, {"a": 1}])
    db["t"].delete_duplicates()
    assert sqlite3.connect(path).execute("select count(*) from t").fetchone() == (1,)


@pytest.fixture
def path(tmp_path):
    path = str(tmp_path / "t.db")
    Database(path)["creatures"].insert_all(
        [{"id": i, "name": n, "age": a} for i, (n, a) in enumerate([("Cleo", 5), ("Cleo", 5), ("Azi", 1), ("Cleo", 6)], 1)],
        pk="id",
    )
    return path


def run(*args):
    return CliRunner().invoke(cli.cli, ["delete-duplicates", *args])


@pytest.mark.parametrize(
    "args,said,left",
    (
        ([], "Deleted 1 duplicate row from creatures", [1, 3, 4]),
        (["name"], "Deleted 2 duplicate rows from creatures", [1, 3]),
        (["name", "--keep", "last"], "Deleted 2 duplicate rows from creatures", [3, 4]),
        (["name", "age", "--dry-run"], "Would delete 1 duplicate row from creatures", [1, 2, 3, 4]),
        (["name", "--dry-run"], "Would delete 2 duplicate rows from creatures", [1, 2, 3, 4]),
    ),
)
def test_command(path, args, said, left):
    result = run(path, "creatures", *args)
    assert result.exit_code == 0, result.output
    assert result.output.strip() == said
    assert ids(Database(path)) == left


def test_command_says_zero_rows(path):
    run(path, "creatures")
    assert run(path, "creatures").output.strip() == "Deleted 0 duplicate rows from creatures"


@pytest.mark.parametrize("args", (["missing"], ["creatures", "nope"]))
def test_command_errors(path, args):
    result = run(path, *args)
    assert result.exit_code == 1
    assert result.output.startswith("Error: ")
    assert result.exception is None or isinstance(result.exception, SystemExit)


def test_command_refuses_another_keep(path):
    assert run(path, "creatures", "--keep", "newest").exit_code == 2
