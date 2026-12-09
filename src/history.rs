//! SQLite persistence for recent attempts and signed user tendency weights.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, OptionalExtension, Row};

use crate::symbols::SymbolEntry;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AttemptRecord {
    pub correct: bool,
    pub timestamp: f64,
}

#[derive(Debug, Clone, Default)]
pub struct SchedulerSnapshot {
    pub attempts_by_symbol: HashMap<String, Vec<AttemptRecord>>,
    pub user_bias_by_symbol: HashMap<String, f64>,
    pub recent_excluded_symbols: HashSet<String>,
}

pub fn ensure_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS attempts (
            id INTEGER PRIMARY KEY,
            symbol TEXT NOT NULL,
            answer TEXT NOT NULL,
            correct INTEGER NOT NULL,
            ts REAL NOT NULL
        );
        CREATE TABLE IF NOT EXISTS user_bias (
            symbol TEXT PRIMARY KEY,
            value REAL NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_attempts_symbol_ts_id
            ON attempts(symbol, ts DESC, id DESC);
        CREATE INDEX IF NOT EXISTS idx_attempts_ts_id
            ON attempts(ts DESC, id DESC);",
    )
    .context("初始化 SQLite 数据表失败")
}

pub fn open_persistent_db(database_path: &Path) -> Result<Connection> {
    if let Some(parent) = database_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("无法创建数据库目录：{}", parent.display()))?;
    }
    let conn = Connection::open(database_path)
        .with_context(|| format!("无法连接数据库：{}", database_path.display()))?;
    conn.busy_timeout(Duration::from_secs(5))?;
    ensure_schema(&conn)?;
    Ok(conn)
}

pub fn current_unix_seconds() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn sql_limit(limit: usize) -> i64 {
    i64::try_from(limit).unwrap_or(i64::MAX)
}

fn read_attempt(row: &Row<'_>, offset: usize) -> rusqlite::Result<AttemptRecord> {
    let correct: i64 = row.get(offset)?;
    let timestamp: Option<f64> = row.get(offset + 1)?;
    Ok(AttemptRecord {
        correct: correct != 0,
        timestamp: timestamp.filter(|v| v.is_finite()).unwrap_or(0.0),
    })
}

pub fn get_recent_attempts(
    database_path: &Path,
    symbol: &str,
    limit: usize,
) -> Result<Vec<AttemptRecord>> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let conn = open_persistent_db(database_path)?;
    let mut stmt = conn.prepare_cached(
        "SELECT correct, ts FROM attempts WHERE symbol = ?1 ORDER BY ts DESC, id DESC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![symbol, sql_limit(limit)], |row| {
        read_attempt(row, 0)
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn get_recent_symbols(database_path: &Path, limit: usize) -> Result<Vec<String>> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let conn = open_persistent_db(database_path)?;
    let mut stmt =
        conn.prepare_cached("SELECT symbol FROM attempts ORDER BY ts DESC, id DESC LIMIT ?1")?;
    let rows = stmt.query_map(params![sql_limit(limit)], |row| row.get::<_, String>(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn record_attempt(
    database_path: &Path,
    symbol: &str,
    answer: &str,
    correct: bool,
) -> Result<()> {
    record_attempt_at(
        database_path,
        symbol,
        answer,
        correct,
        current_unix_seconds(),
    )
}

pub fn record_attempt_at(
    database_path: &Path,
    symbol: &str,
    answer: &str,
    correct: bool,
    timestamp: f64,
) -> Result<()> {
    let conn = open_persistent_db(database_path)?;
    record_attempt_with_conn(&conn, symbol, answer, correct, timestamp)
}

pub fn record_attempt_with_conn(
    conn: &Connection,
    symbol: &str,
    answer: &str,
    correct: bool,
    timestamp: f64,
) -> Result<()> {
    if !timestamp.is_finite() {
        bail!("练习记录时间戳必须是有限浮点数：{timestamp}");
    }
    conn.prepare_cached(
        "INSERT INTO attempts(symbol, answer, correct, ts) VALUES (?1, ?2, ?3, ?4)",
    )?
    .execute(params![symbol, answer, i64::from(correct), timestamp])
    .context("写入练习记录失败")?;
    Ok(())
}

pub fn get_user_bias(database_path: &Path, symbol: &str) -> Result<f64> {
    let conn = open_persistent_db(database_path)?;
    get_user_bias_with_conn(&conn, symbol)
}

pub fn get_user_bias_with_conn(conn: &Connection, symbol: &str) -> Result<f64> {
    let value: Option<Option<f64>> = conn
        .prepare_cached("SELECT value FROM user_bias WHERE symbol = ?1")?
        .query_row(params![symbol], |row| row.get(0))
        .optional()?;
    Ok(value.flatten().filter(|v| v.is_finite()).unwrap_or(0.0))
}

pub fn set_user_bias(database_path: &Path, symbol: &str, value: f64) -> Result<()> {
    let conn = open_persistent_db(database_path)?;
    set_user_bias_with_conn(&conn, symbol, value)
}

pub fn set_user_bias_with_conn(conn: &Connection, symbol: &str, value: f64) -> Result<()> {
    if !value.is_finite() {
        bail!("用户倾向权重必须是有限浮点数：{value}");
    }
    conn.prepare_cached(
        "INSERT INTO user_bias(symbol, value) VALUES (?1, ?2)
         ON CONFLICT(symbol) DO UPDATE SET value = excluded.value",
    )?
    .execute(params![symbol, value])
    .context("保存用户倾向权重失败")?;
    Ok(())
}

pub fn load_scheduler_snapshot(
    database_path: &Path,
    catalog: &[SymbolEntry],
    history_limit: usize,
    recent_exclusion: usize,
) -> Result<SchedulerSnapshot> {
    let mut conn = open_persistent_db(database_path)?;
    load_scheduler_snapshot_with_conn(&mut conn, catalog, history_limit, recent_exclusion)
}

pub fn load_scheduler_snapshot_with_conn(
    conn: &mut Connection,
    catalog: &[SymbolEntry],
    history_limit: usize,
    recent_exclusion: usize,
) -> Result<SchedulerSnapshot> {
    let tx = conn.transaction()?;

    let mut attempts_by_symbol: HashMap<String, Vec<AttemptRecord>> =
        HashMap::with_capacity(catalog.len());
    if history_limit > 0 && !catalog.is_empty() {
        let known_symbols: HashSet<_> = catalog.iter().map(|entry| entry.symbol).collect();
        let mut stmt = tx.prepare_cached(
            "SELECT symbol, correct, ts
             FROM (
                SELECT symbol, correct, ts,
                       ROW_NUMBER() OVER (PARTITION BY symbol ORDER BY ts DESC, id DESC) AS rn
                FROM attempts
             )
             WHERE rn <= ?1
             ORDER BY symbol, rn ASC",
        )?;
        let mut rows = stmt.query(params![sql_limit(history_limit)])?;
        while let Some(row) = rows.next()? {
            let symbol: String = row.get(0)?;
            if known_symbols.contains(symbol.as_str()) {
                attempts_by_symbol
                    .entry(symbol)
                    .or_default()
                    .push(read_attempt(row, 1)?);
            }
        }
    }

    let mut user_bias_by_symbol = HashMap::new();
    {
        let mut stmt = tx.prepare_cached("SELECT symbol, value FROM user_bias")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<f64>>(1)?))
        })?;
        for item in rows {
            let (sym, val) = item?;
            if let Some(v) = val.filter(|v| v.is_finite()) {
                user_bias_by_symbol.insert(sym, v);
            }
        }
    }

    let mut recent_excluded_symbols = HashSet::new();
    if recent_exclusion > 0 {
        let mut stmt =
            tx.prepare_cached("SELECT symbol FROM attempts ORDER BY ts DESC, id DESC LIMIT ?1")?;
        let rows = stmt.query_map(params![sql_limit(recent_exclusion)], |row| {
            row.get::<_, String>(0)
        })?;
        for item in rows {
            recent_excluded_symbols.insert(item?);
        }
    }

    tx.commit()?;
    Ok(SchedulerSnapshot {
        attempts_by_symbol,
        user_bias_by_symbol,
        recent_excluded_symbols,
    })
}

/// All-time number of attempts, not just the slots retained in the scheduler snapshot.
pub(crate) fn count_all_attempts(conn: &Connection) -> Result<u64> {
    let count: i64 = conn.query_row("SELECT COUNT(*) FROM attempts", [], |row| row.get(0))?;
    Ok(count as u64)
}
