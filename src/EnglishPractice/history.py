"""SQLite persistence for recent attempts and self-rated mastery."""
import os
import sqlite3
import time
from pathlib import Path
from EnglishPractice.config import DATABASE_PATH

def _database(path=None):
    return Path(path) if path is not None else Path(os.environ.get("ENGLISHPRACTICE_DATABASE", DATABASE_PATH))

def get_recent_attempts(symbol, limit=10, database_path=None):
    with sqlite3.connect(_database(database_path)) as db:
        return db.execute(
            "SELECT correct, ts FROM attempts WHERE symbol=? ORDER BY ts DESC LIMIT ?",
            (symbol, limit),
        ).fetchall()

def get_recent_symbols(limit=10, database_path=None):
    with sqlite3.connect(_database(database_path)) as db:
        return [row[0] for row in db.execute(
            "SELECT symbol FROM attempts ORDER BY ts DESC LIMIT ?", (limit,)
        )]

def record_attempt(symbol, answer, correct, database_path=None):
    with sqlite3.connect(_database(database_path)) as db:
        db.execute(
            "INSERT INTO attempts(symbol, answer, correct, ts) VALUES(?,?,?,?)",
            (symbol, answer, int(correct), time.time()),
        )

def get_mastery(symbol, database_path=None):
    with sqlite3.connect(_database(database_path)) as db:
        row = db.execute("SELECT value FROM mastery WHERE symbol=?", (symbol,)).fetchone()
    return row[0] if row else 0.0

def set_mastery(symbol, value, database_path=None):
    with sqlite3.connect(_database(database_path)) as db:
        db.execute(
            "INSERT INTO mastery(symbol,value) VALUES(?,?) "
            "ON CONFLICT(symbol) DO UPDATE SET value=excluded.value",
            (symbol, value),
        )
