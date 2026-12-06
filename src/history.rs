//! SQLite persistence for recent attempts and signed user tendency weights.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, OptionalExtension};

use crate::config::ensure_schema;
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

fn open_db(database_path: &Path) -> Result<Connection> {
    if let Some(parent) = database_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).with_context(|| {
                format!("无法创建数据库目录：{}", parent.display())
            })?;
        }
    }
    let conn = Connection::open(database_path).with_context(|| {
        format!("无法连接数据库：{}", database_path.display())
    })?;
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

pub fn get_recent_attempts(
    database_path: &Path,
    symbol: &str,
    limit: usize,
) -> Result<Vec<AttemptRecord>> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let conn = open_db(database_path)?;
    let mut stmt = conn.prepare(
        "SELECT correct, ts FROM attempts WHERE symbol = ?1 ORDER BY ts DESC, id DESC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![symbol, limit as i64], |row| {
        let correct_int: i64 = row.get(0)?;
        let ts: Option<f64> = row.get(1)?;
        Ok(AttemptRecord {
            correct: correct_int != 0,
            timestamp: ts.filter(|v| v.is_finite()).unwrap_or(0.0),
        })
    })?;

    let mut out = Vec::new();
    for item in rows {
        out.push(item?);
    }
    Ok(out)
}

pub fn get_recent_symbols(database_path: &Path, limit: usize) -> Result<Vec<String>> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let conn = open_db(database_path)?;
    let mut stmt =
        conn.prepare("SELECT symbol FROM attempts ORDER BY ts DESC, id DESC LIMIT ?1")?;
    let rows = stmt.query_map(params![limit as i64], |row| row.get::<_, String>(0))?;

    let mut out = Vec::new();
    for item in rows {
        out.push(item?);
    }
    Ok(out)
}

pub fn record_attempt(
    database_path: &Path,
    symbol: &str,
    answer: &str,
    correct: bool,
) -> Result<()> {
    record_attempt_at(database_path, symbol, answer, correct, current_unix_seconds())
}

pub fn record_attempt_at(
    database_path: &Path,
    symbol: &str,
    answer: &str,
    correct: bool,
    timestamp: f64,
) -> Result<()> {
    if !timestamp.is_finite() {
        bail!("练习记录时间戳必须是有限浮点数：{timestamp}");
    }
    let conn = open_db(database_path)?;
    conn.execute(
        "INSERT INTO attempts(symbol, answer, correct, ts) VALUES (?1, ?2, ?3, ?4)",
        params![symbol, answer, i64::from(correct), timestamp],
    )
    .context("写入练习记录失败")?;
    Ok(())
}

pub fn get_user_bias(database_path: &Path, symbol: &str) -> Result<f64> {
    let conn = open_db(database_path)?;
    let value: Option<Option<f64>> = conn
        .query_row(
            "SELECT value FROM user_bias WHERE symbol = ?1",
            params![symbol],
            |row| row.get(0),
        )
        .optional()?;
    Ok(value.flatten().filter(|v| v.is_finite()).unwrap_or(0.0))
}

pub fn set_user_bias(database_path: &Path, symbol: &str, value: f64) -> Result<()> {
    if !value.is_finite() {
        bail!("用户倾向权重必须是有限浮点数：{value}");
    }
    let conn = open_db(database_path)?;
    conn.execute(
        "INSERT INTO user_bias(symbol, value) VALUES (?1, ?2)
         ON CONFLICT(symbol) DO UPDATE SET value = excluded.value",
        params![symbol, value],
    )
    .context("保存用户倾向权重失败")?;
    Ok(())
}

pub fn load_scheduler_snapshot(
    database_path: &Path,
    catalog: &[SymbolEntry],
    history_limit: usize,
    recent_exclusion: usize,
) -> Result<SchedulerSnapshot> {
    let mut conn = open_db(database_path)?;
    let tx = conn.transaction()?;

    let mut attempts_by_symbol = HashMap::with_capacity(catalog.len());
    if history_limit > 0 {
        let mut stmt = tx.prepare_cached(
            "SELECT correct, ts FROM attempts
             WHERE symbol = ?1
             ORDER BY ts DESC, id DESC
             LIMIT ?2",
        )?;
        for entry in catalog {
            let rows = stmt.query_map(params![entry.symbol, history_limit as i64], |row| {
                let correct_int: i64 = row.get(0)?;
                let ts: Option<f64> = row.get(1)?;
                Ok(AttemptRecord {
                    correct: correct_int != 0,
                    timestamp: ts.filter(|v| v.is_finite()).unwrap_or(0.0),
                })
            })?;
            let mut records = Vec::new();
            for item in rows {
                records.push(item?);
            }
            if !records.is_empty() {
                attempts_by_symbol.insert(entry.symbol.to_string(), records);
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
        let mut stmt = tx.prepare_cached(
            "SELECT symbol FROM attempts ORDER BY ts DESC, id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![recent_exclusion as i64], |row| {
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
