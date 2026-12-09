//! Slot-based forgetting-curve scheduler with signed user tendency and normalized random pool.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{bail, Result};
use rand::distributions::WeightedIndex;
use rand::prelude::*;
use rusqlite::Connection;

use crate::config::{
    AppConfig, DEFAULT_FORGETTING_HALF_LIFE_DAYS, DEFAULT_UNSEEN_PRIOR, DEFAULT_USER_BIAS_SCALE,
};
use crate::history::{
    current_unix_seconds, load_scheduler_snapshot, load_scheduler_snapshot_with_conn,
    open_persistent_db, AttemptRecord, SchedulerSnapshot,
};
use crate::symbols::{SymbolEntry, SYMBOLS};

/// Small positive floor so 10 fresh correct answers retain a tiny non-zero sampling chance
/// instead of permanently turning into a hard exclusion.
pub const MIN_SLOT_WEIGHT: f64 = 0.02;
const SECONDS_PER_DAY: f64 = 86_400.0;

/// Computes the unnormalized raw weight of a single symbol before hard recent-exclusion.
///
/// Exact user-specified model:
/// 1. Each symbol has N = history_limit memory slots (default 10; only the latest N attempts
///    participate, older attempts are forgotten).
/// 2. Empty slots carry base weight u = unseen_prior (u > 1.0, default 3.0).
/// 3. Each real attempt has outcome e = 0.0 (correct) or 1.0 (incorrect), and exponential
///    forgetting factor d = 2^(-elapsed_days / half_life_days) in (0, 1].
///    Its slot weight interpolates from e back toward u as time passes:
///    s_k = d * e + (1 - d) * u.
///    Thus as elapsed_days -> inf, d -> 0 and s_k -> u (approaching an empty slot!).
/// 4. The N slots combine via average base = max(MIN_SLOT_WEIGHT, (sum s_k) / N),
///    multiplied by the signed user tendency multiplier 2^(user_bias / user_bias_scale)
///    (user_bias == 0 => 1.0, > 0 => higher priority, < 0 => lower priority).
pub fn compute_symbol_raw_weight(
    attempts: &[AttemptRecord],
    user_bias: f64,
    config: &AppConfig,
    now: f64,
) -> f64 {
    let n = config.history_limit.clamp(1, 10_000);
    let u = if config.unseen_prior.is_finite() && config.unseen_prior > 1.0 {
        config.unseen_prior
    } else {
        DEFAULT_UNSEEN_PRIOR
    };
    let half_life_days =
        if config.forgetting_half_life_days.is_finite() && config.forgetting_half_life_days > 0.0 {
            config.forgetting_half_life_days.max(0.01)
        } else {
            DEFAULT_FORGETTING_HALF_LIFE_DAYS
        };
    let safe_now = if now.is_finite() { now } else { 0.0 };

    let mut slot_sum = 0.0_f64;
    let mut filled_slots = 0usize;

    for attempt in attempts.iter().take(n) {
        filled_slots += 1;
        let ts = if attempt.timestamp.is_finite() {
            attempt.timestamp
        } else {
            safe_now
        };
        let elapsed_days = (safe_now - ts).max(0.0) / SECONDS_PER_DAY;
        let d = 2.0_f64.powf(-elapsed_days / half_life_days);
        let e = if attempt.correct { 0.0 } else { 1.0 };
        let s_k = d * e + (1.0 - d) * u;
        slot_sum += s_k;
    }

    let empty_slots = n - filled_slots;
    slot_sum += (empty_slots as f64) * u;

    let base = (slot_sum / (n as f64)).max(MIN_SLOT_WEIGHT);

    let clamped_bias = config.clamp_user_bias(user_bias);
    let scale = if config.user_bias_scale.is_finite() && config.user_bias_scale > 0.0 {
        config.user_bias_scale.max(0.1)
    } else {
        DEFAULT_USER_BIAS_SCALE
    };

    base * 2.0_f64.powf(clamped_bias / scale)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SymbolProbabilityInfo {
    /// Probability in the current random pool (zero while this symbol is cooling down).
    pub active_probability: f64,
    /// Probability if only this symbol's current exclusion were lifted.
    pub projected_probability: f64,
    pub in_cooldown: bool,
}

#[derive(Debug, Clone)]
pub struct SymbolMasteryRow {
    pub symbol: &'static str,
    pub canonical_name: &'static str,
    /// Newest first; empty slots follow the actual attempts.
    pub slots: Vec<Option<bool>>,
    pub recent_accuracy: Option<f64>,
    pub user_bias: f64,
    pub probability: SymbolProbabilityInfo,
}

struct PoolWeights {
    raw: BTreeMap<&'static str, f64>,
    active_total: f64,
    excluded_count: usize,
}

fn recent_attempts<'a>(snapshot: &'a SchedulerSnapshot, symbol: &str) -> &'a [AttemptRecord] {
    snapshot
        .attempts_by_symbol
        .get(symbol)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

fn saved_bias(snapshot: &SchedulerSnapshot, symbol: &str) -> f64 {
    snapshot
        .user_bias_by_symbol
        .get(symbol)
        .copied()
        .unwrap_or(0.0)
}

impl PoolWeights {
    fn new(
        catalog: &[SymbolEntry],
        snapshot: &SchedulerSnapshot,
        config: &AppConfig,
        now: f64,
    ) -> Result<Self> {
        if catalog.is_empty() {
            bail!("符号题库为空，无法抽题。");
        }

        let raw: BTreeMap<_, _> = catalog
            .iter()
            .map(|entry| {
                let symbol = entry.symbol;
                let weight = compute_symbol_raw_weight(
                    recent_attempts(snapshot, symbol),
                    saved_bias(snapshot, symbol),
                    config,
                    now,
                );
                (symbol, weight)
            })
            .collect();
        let mut active_total = 0.0;
        let mut excluded_count = 0;
        for (&symbol, &weight) in &raw {
            if snapshot.recent_excluded_symbols.contains(symbol) {
                excluded_count += 1;
            } else {
                active_total += weight;
            }
        }
        if !active_total.is_finite() || (active_total <= 0.0 && excluded_count < raw.len()) {
            bail!("随机池权重无效，请检查训练倾向和出题权重配置。");
        }

        Ok(Self {
            raw,
            active_total,
            excluded_count,
        })
    }

    fn ensure_drawable(&self) -> Result<()> {
        if self.excluded_count == self.raw.len() {
            bail!(
                "最近出题排除窗口覆盖了全部符号（已排除 {}/{} 个符号），请调小 recent_exclusion 配置。",
                self.excluded_count,
                self.raw.len()
            );
        }
        Ok(())
    }

    fn info(&self, snapshot: &SchedulerSnapshot, symbol: &str) -> SymbolProbabilityInfo {
        let raw = self.raw.get(symbol).copied().unwrap_or(0.0);
        let in_cooldown = snapshot.recent_excluded_symbols.contains(symbol);
        let active_probability = if !in_cooldown && self.active_total > 0.0 {
            raw / self.active_total
        } else {
            0.0
        };
        let projected_probability = if !in_cooldown {
            active_probability
        } else if raw > 0.0 && raw.is_finite() {
            // Normalization with exactly this symbol added back, without recalculating the pool.
            1.0 / (1.0 + self.active_total / raw)
        } else {
            0.0
        };
        SymbolProbabilityInfo {
            active_probability,
            projected_probability,
            in_cooldown,
        }
    }
}

/// Computes normalized sampling probabilities across catalog such that eligible weights sum to 1.0.
/// Recently attempted symbols (in snapshot.recent_excluded_symbols) receive probability 0.0.
pub fn calculate_normalized_weights<'a>(
    catalog: &[SymbolEntry],
    snapshot: &SchedulerSnapshot,
    config: &AppConfig,
    now: f64,
) -> Result<BTreeMap<&'a str, f64>>
where
    'static: 'a,
{
    let pool = PoolWeights::new(catalog, snapshot, config, now)?;
    pool.ensure_drawable()?;
    Ok(pool
        .raw
        .keys()
        .map(|&symbol| (symbol, pool.info(snapshot, symbol).active_probability))
        .collect())
}

pub fn compute_symbol_probability_info(
    catalog: &[SymbolEntry],
    snapshot: &SchedulerSnapshot,
    config: &AppConfig,
    now: f64,
    symbol: &str,
) -> Result<SymbolProbabilityInfo> {
    Ok(PoolWeights::new(catalog, snapshot, config, now)?.info(snapshot, symbol))
}

/// Builds all rows from one set of weights, in catalog order. The caller can then sort or filter.
pub fn build_mastery_overview(
    catalog: &[SymbolEntry],
    snapshot: &SchedulerSnapshot,
    config: &AppConfig,
    now: f64,
) -> Result<Vec<SymbolMasteryRow>> {
    let pool = PoolWeights::new(catalog, snapshot, config, now)?;
    let history_limit = config.history_limit.clamp(1, 10_000);
    Ok(catalog
        .iter()
        .map(|entry| {
            let mut slots: Vec<_> = recent_attempts(snapshot, entry.symbol)
                .iter()
                .take(history_limit)
                .map(|attempt| Some(attempt.correct))
                .collect();
            let recent_accuracy = if slots.is_empty() {
                None
            } else {
                let correct = slots.iter().filter(|&&slot| slot == Some(true)).count();
                Some(correct as f64 / slots.len() as f64)
            };
            slots.resize(history_limit, None);
            SymbolMasteryRow {
                symbol: entry.symbol,
                canonical_name: entry.canonical_name,
                slots,
                recent_accuracy,
                user_bias: config.clamp_user_bias(saved_bias(snapshot, entry.symbol)),
                probability: pool.info(snapshot, entry.symbol),
            }
        })
        .collect())
}

/// Samples one symbol from the normalized random pool using the supplied RNG.
pub fn choose_symbol_with_rng<R: Rng + ?Sized>(
    catalog: &[SymbolEntry],
    snapshot: &SchedulerSnapshot,
    config: &AppConfig,
    now: f64,
    rng: &mut R,
) -> Result<&'static str> {
    Ok(sample_with_rng(catalog, snapshot, config, now, None, rng)?.0)
}

fn sample_with_rng<R: Rng + ?Sized>(
    catalog: &[SymbolEntry],
    snapshot: &SchedulerSnapshot,
    config: &AppConfig,
    now: f64,
    exclude_symbol: Option<&str>,
    rng: &mut R,
) -> Result<(&'static str, f64)> {
    let probs = calculate_normalized_weights(catalog, snapshot, config, now)?;
    let mut eligible: Vec<_> = catalog
        .iter()
        .filter_map(|entry| {
            let probability = probs[entry.symbol];
            (probability > 0.0).then_some((entry.symbol, probability))
        })
        .collect();
    if eligible.len() > 1 {
        eligible.retain(|(symbol, _)| Some(*symbol) != exclude_symbol);
    }
    let dist = WeightedIndex::new(eligible.iter().map(|(_, probability)| *probability))
        .map_err(|_| anyhow::anyhow!("无法构建加权随机池：没有可抽取的正权重符号。"))?;
    // WeightedIndex normalizes the skipping pool; return the original unfiltered probability.
    Ok(eligible[dist.sample(rng)])
}

pub(crate) fn choose_symbol_from_snapshot_excluding(
    snapshot: &SchedulerSnapshot,
    config: &AppConfig,
    exclude_symbol: Option<&str>,
) -> Result<(&'static str, f64)> {
    sample_with_rng(
        SYMBOLS,
        snapshot,
        config,
        current_unix_seconds(),
        exclude_symbol,
        &mut rand::thread_rng(),
    )
}

/// Loads current history from SQLite and returns a symbol and its probability in the original pool.
pub fn choose_symbol_from_db(
    database_path: &Path,
    config: &AppConfig,
) -> Result<(&'static str, f64)> {
    choose_symbol_from_db_excluding(database_path, config, None)
}

pub fn choose_symbol_from_db_excluding(
    database_path: &Path,
    config: &AppConfig,
    exclude_symbol: Option<&str>,
) -> Result<(&'static str, f64)> {
    let mut conn = open_persistent_db(database_path)?;
    choose_symbol_from_conn_excluding(&mut conn, config, exclude_symbol)
}

pub fn choose_symbol_from_conn_excluding(
    conn: &mut Connection,
    config: &AppConfig,
    exclude_symbol: Option<&str>,
) -> Result<(&'static str, f64)> {
    let snapshot = load_scheduler_snapshot_with_conn(
        conn,
        SYMBOLS,
        config.history_limit.clamp(1, 10_000),
        config.recent_exclusion,
    )?;
    choose_symbol_from_snapshot_excluding(&snapshot, config, exclude_symbol)
}

/// Recomputes a symbol's probability in the current pool, without assuming its cooldown is lifted.
pub fn compute_symbol_probability_from_db(
    database_path: &Path,
    config: &AppConfig,
    symbol: &str,
) -> Result<f64> {
    let snapshot = load_scheduler_snapshot(
        database_path,
        SYMBOLS,
        config.history_limit.clamp(1, 10_000),
        config.recent_exclusion,
    )?;
    let probs = calculate_normalized_weights(SYMBOLS, &snapshot, config, current_unix_seconds())?;
    Ok(probs.get(symbol).copied().unwrap_or(0.0))
}
