import sqlite3

from EnglishPractice.config import initialize_files
from EnglishPractice.history import get_mastery, get_recent_attempts, get_recent_symbols, record_attempt, set_mastery

def test_history_uses_only_explicit_tmp_path_database(tmp_path):
    db_path = tmp_path / "isolated" / "test.db"
    initialize_files(tmp_path / "config.json", db_path, tmp_path / "system.txt", tmp_path / "user.txt")
    record_attempt("?", "question mark", True, db_path)
    record_attempt(",", "period", False, db_path)
    set_mastery("?", 7, db_path)

    assert get_recent_attempts("?", database_path=db_path)
    assert get_recent_symbols(database_path=db_path) == [",", "?"]
    assert get_mastery("?", db_path) == 7
    with sqlite3.connect(db_path) as db:
        assert db.execute("SELECT COUNT(*) FROM attempts").fetchone()[0] == 2
