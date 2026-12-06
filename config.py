"""Configuration defaults, paths, and first-run initialization."""
import json
import sqlite3
from pathlib import Path

ROOT = Path(__file__).resolve().parent
CONFIG_PATH = ROOT / "config.json"
DATABASE_PATH = ROOT / "practice.db"
SYSTEM_PROMPT_PATH = ROOT / "system_prompt.txt"
USER_PROMPT_PATH = ROOT / "user_prompt.txt"

DEFAULT_CONFIG = {
    "base_url": "https://api.openai.com/v1",
    "api_key": "YOUR_API_KEY",
    "model": "gpt-4o-mini",
    "temperature": 0,
    "timeout_seconds": 30,
    "history_limit": 10,
    "recent_exclusion": 10,
    "forgetting_half_life_days": 14,
    "unseen_prior": 3,
    "mastery_range": [0, 10],
}
DEFAULT_SYSTEM_PROMPT = (
    "你是英语标点符号名称判定器。严格依据符号判断英文名称，忽略大小写和首尾空格，"
    "接受明确等价名称。只输出 JSON：{\"correct\":true/false,\"feedback\":\"简短说明\"}。"
)
DEFAULT_USER_PROMPT = (
    "判定用户输入名称是否匹配。符号：{symbol}\n标准名称：{canonical_name}"
    "\n用户回答：{answer}\n只返回 system prompt 指定 JSON。"
)

def load_config():
    return json.loads(CONFIG_PATH.read_text(encoding="utf-8"))

def initialize_files():
    if not CONFIG_PATH.exists():
        CONFIG_PATH.write_text(json.dumps(DEFAULT_CONFIG, ensure_ascii=False, indent=2), encoding="utf-8")
    if not SYSTEM_PROMPT_PATH.exists():
        SYSTEM_PROMPT_PATH.write_text(DEFAULT_SYSTEM_PROMPT, encoding="utf-8")
    if not USER_PROMPT_PATH.exists():
        USER_PROMPT_PATH.write_text(DEFAULT_USER_PROMPT, encoding="utf-8")
    with sqlite3.connect(DATABASE_PATH) as db:
        db.execute(
            "CREATE TABLE IF NOT EXISTS attempts "
            "(id INTEGER PRIMARY KEY, symbol TEXT NOT NULL, answer TEXT NOT NULL, "
            "correct INTEGER NOT NULL, ts REAL NOT NULL)"
        )
        db.execute(
            "CREATE TABLE IF NOT EXISTS mastery "
            "(symbol TEXT PRIMARY KEY, value REAL NOT NULL DEFAULT 0)"
        )
