"""Forgetting-curve weighted prompt selection."""
import random
import time
import os
from EnglishPractice.config import load_config
from EnglishPractice.history import get_mastery, get_recent_attempts, get_recent_symbols
from EnglishPractice.symbols import SYMBOLS

def _config():
    return load_config(os.environ.get("ENGLISHPRACTICE_CONFIG") or None)

def _database_path():
    return os.environ.get("ENGLISHPRACTICE_DATABASE") or None

def calculate_weights(now=None):
    config = _config()
    now = time.time() if now is None else now
    half_life = max(float(config.get("forgetting_half_life_days", 14)), 0.01)
    unseen_prior = max(float(config.get("unseen_prior", 3)), 0.0)
    history_limit = max(1, int(config.get("history_limit", 10)))
    weights = {}
    for symbol, _ in SYMBOLS:
        attempts = get_recent_attempts(symbol, history_limit, _database_path())
        evidence = error_evidence = 0.0
        for correct, timestamp in attempts:
            influence = 2 ** (-max(0.0, now - timestamp) / 86400 / half_life)
            evidence += influence
            error_evidence += influence * (1 - correct)
        missing = history_limit - len(attempts)
        denominator = evidence + missing * unseen_prior
        error_rate = (error_evidence + missing * unseen_prior) / denominator if denominator else 0.5
        weights[symbol] = max(0.02, error_rate) * 2 ** (-get_mastery(symbol, _database_path()) / 3)
    recent = get_recent_symbols(int(config.get("recent_exclusion", 10)), _database_path())
    for symbol in recent:
        weights[symbol] = 0.0
    return weights

def choose_symbol():
    weights = calculate_weights()
    symbols = [symbol for symbol, _ in SYMBOLS]
    eligible = [symbol for symbol in symbols if weights[symbol] > 0]
    if not eligible:
        # No unseen prompt exists until the exclusion window advances.
        raise RuntimeError("最近出题记录覆盖了全部符号，请先完成一题以滑动排除窗口。")
    return random.choices(eligible, weights=[weights[symbol] for symbol in eligible], k=1)[0]
