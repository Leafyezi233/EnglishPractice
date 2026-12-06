"""SQLite persistence for recent attempts and self-rated mastery."""
import sqlite3
import time
from config import DATABASE_PATH

def get_recent_attempts(symbol, limit=10):
    with sqlite3.connect(DATABASE_PATH) as db:
        return db.execute(
            "SELECT correct, ts FROM attempts WHERE symbol=? ORDER BY ts DESC LIMIT ?",
            (symbol, limit),
        ).fetchall()

def get_recent_symbols(limit=10):
    with sqlite3.connect(DATABASE_PATH) as db:
        return [row[0] for row in db.execute(
            "SELECT symbol FROM attempts ORDER BY ts DESC LIMIT ?", (limit,)
        )]

def record_attempt(symbol, answer, correct):
    with sqlite3.connect(DATABASE_PATH) as db:
        db.execute(
            "INSERT INTO attempts(symbol, answer, correct, ts) VALUES(?,?,?,?)",
            (symbol, answer, int(correct), time.time()),
        )

def get_mastery(symbol):
    with sqlite3.connect(DATABASE_PATH) as db:
        row = db.execute("SELECT value FROM mastery WHERE symbol=?", (symbol,)).fetchone()
    return row[0] if row else 0.0

def set_mastery(symbol, value):
    with sqlite3.connect(DATABASE_PATH) as db:
        db.execute(
            "INSERT INTO mastery(symbol,value) VALUES(?,?) "
            "ON CONFLICT(symbol) DO UPDATE SET value=excluded.value",
            (symbol, value),
        )
