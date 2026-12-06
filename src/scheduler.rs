//! Slot-based forgetting-curve scheduler with signed user tendency and normalized random pool.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{bail, Result};
use rand::distributions::WeightedIndex;
use rand::prelude::*;

use crate::config::{
    AppConfig, DEFAULT_FORGETTING_HALF_LIFE_DAYS, DEFAULT_UNSEEN_PRIOR, DEFAULT_USER_BIAS_SCALE,
};
use crate::history::{
    current_unix_seconds, load_scheduler_snapshot, AttemptRecord, SchedulerSnapshot,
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
    if catalog.is_empty() {
        bail!("符号题库为空，无法抽题。");
    }

    let mut weights: BTreeMap<&'a str, f64> = BTreeMap::new();
    let mut excluded_count = 0usize;

    for entry in catalog {
        if snapshot.recent_excluded_symbols.contains(entry.symbol) {
            excluded_count += 1;
            weights.insert(entry.symbol, 0.0);
        } else {
            let attempts = snapshot
                .attempts_by_symbol
                .get(entry.symbol)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let bias = snapshot
                .user_bias_by_symbol
                .get(entry.symbol)
                .copied()
                .unwrap_or(0.0);
            let raw = compute_symbol_raw_weight(attempts, bias, config, now);
            weights.insert(entry.symbol, raw);
        }
    }

    let total: f64 = weights.values().copied().sum();
    if !total.is_finite() || total <= 0.0 {
        bail!(
            "最近出题排除窗口覆盖了全部符号（已排除 {excluded_count}/{} 个符号），请调小 recent_exclusion 配置。",
            catalog.len()
        );
    }

    for w in weights.values_mut() {
        if *w > 0.0 {
            *w /= total;
        } else {
            *w = 0.0;
        }
    }

    Ok(weights)
}

/// Samples one symbol from the normalized random pool using the supplied RNG.
pub fn choose_symbol_with_rng<R: Rng + ?Sized>(
    catalog: &[SymbolEntry],
    snapshot: &SchedulerSnapshot,
    config: &AppConfig,
    now: f64,
    rng: &mut R,
) -> Result<&'static str> {
    let probs = calculate_normalized_weights(catalog, snapshot, config, now)?;

    let mut eligible_symbols: Vec<&'static str> = Vec::with_capacity(catalog.len());
    let mut eligible_probs: Vec<f64> = Vec::with_capacity(catalog.len());

    for entry in catalog {
        let p = probs.get(entry.symbol).copied().unwrap_or(0.0);
        if p > 0.0 {
            eligible_symbols.push(entry.symbol);
            eligible_probs.push(p);
        }
    }

    let dist = WeightedIndex::new(&eligible_probs)
        .map_err(|_| anyhow::anyhow!("无法构建加权随机池：没有可抽取的正权重符号。"))?;

    Ok(eligible_symbols[dist.sample(rng)])
}

/// Loads current history from SQLite and draws the next symbol, returning both the chosen symbol
/// and its normalized probability in the current pool.
pub fn choose_symbol_from_db(
    database_path: &Path,
    config: &AppConfig,
) -> Result<(&'static str, f64)> {
    let now = current_unix_seconds();
    let snapshot = load_scheduler_snapshot(
        database_path,
        SYMBOLS,
        config.history_limit.clamp(1, 10_000),
        config.recent_exclusion,
    )?;
    let probs = calculate_normalized_weights(SYMBOLS, &snapshot, config, now)?;

    let mut eligible_symbols: Vec<&'static str> = Vec::with_capacity(SYMBOLS.len());
    let mut eligible_probs: Vec<f64> = Vec::with_capacity(SYMBOLS.len());
    for entry in SYMBOLS {
        let p = probs.get(entry.symbol).copied().unwrap_or(0.0);
        if p > 0.0 {
            eligible_symbols.push(entry.symbol);
            eligible_probs.push(p);
        }
    }

    let dist = WeightedIndex::new(&eligible_probs)
        .map_err(|_| anyhow::anyhow!("无法构建加权随机池：没有可抽取的正权重符号。"))?;
    let mut rng = rand::thread_rng();
    let idx = dist.sample(&mut rng);
    Ok((eligible_symbols[idx], eligible_probs[idx]))
}

/// Recomputes a single symbol's normalized probability in the current pool (e.g. after slider adjustment).
pub fn compute_symbol_probability_from_db(
    database_path: &Path,
    config: &AppConfig,
    symbol: &str,
) -> Result<f64> {
    let now = current_unix_seconds();
    let snapshot = load_scheduler_snapshot(
        database_path,
        SYMBOLS,
        config.history_limit.clamp(1, 10_000),
        config.recent_exclusion,
    )?;
    let probs = calculate_normalized_weights(SYMBOLS, &snapshot, config, now)?;
    Ok(probs.get(symbol).copied().unwrap_or(0.0))
}
