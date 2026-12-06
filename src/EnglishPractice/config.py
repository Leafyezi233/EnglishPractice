"""Configuration defaults, paths, and first-run initialization."""
import json
import os
import sqlite3
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PERSONAL_DIR = Path(os.environ.get("ENGLISHPRACTICE_HOME", ROOT / "local" )).expanduser()
CONFIG_PATH = Path(os.environ.get("ENGLISHPRACTICE_CONFIG", PERSONAL_DIR / "config.json")).expanduser()
DATABASE_PATH = Path(os.environ.get("ENGLISHPRACTICE_DATABASE", PERSONAL_DIR / "practice.db")).expanduser()
SYSTEM_PROMPT_PATH = Path(os.environ.get("ENGLISHPRACTICE_SYSTEM_PROMPT", PERSONAL_DIR / "system_prompt.txt")).expanduser()
USER_PROMPT_PATH = Path(os.environ.get("ENGLISHPRACTICE_USER_PROMPT", PERSONAL_DIR / "user_prompt.txt")).expanduser()

DEFAULT_CONFIG = {
    "base_url": "https://api.openai.com/v1",
    "api_key": os.environ.get("ENGLISHPRACTICE_API_KEY", "YOUR_API_KEY"),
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

def load_config(path=None):
    config_path = Path(path) if path is not None else CONFIG_PATH
    return json.loads(config_path.read_text(encoding="utf-8"))

def initialize_files(config_path=None, database_path=None, system_prompt_path=None, user_prompt_path=None):
    config_path = Path(config_path) if config_path is not None else CONFIG_PATH
    database_path = Path(database_path) if database_path is not None else DATABASE_PATH
    system_prompt_path = Path(system_prompt_path) if system_prompt_path is not None else SYSTEM_PROMPT_PATH
    user_prompt_path = Path(user_prompt_path) if user_prompt_path is not None else USER_PROMPT_PATH
    for file_path in (config_path, database_path, system_prompt_path, user_prompt_path):
        file_path.parent.mkdir(parents=True, exist_ok=True)
    if not config_path.exists():
        config_path.write_text(json.dumps(DEFAULT_CONFIG, ensure_ascii=False, indent=2), encoding="utf-8")
    if not system_prompt_path.exists():
        system_prompt_path.write_text(DEFAULT_SYSTEM_PROMPT, encoding="utf-8")
    if not user_prompt_path.exists():
        user_prompt_path.write_text(DEFAULT_USER_PROMPT, encoding="utf-8")
    with sqlite3.connect(database_path) as db:
        db.execute(
            "CREATE TABLE IF NOT EXISTS attempts "
            "(id INTEGER PRIMARY KEY, symbol TEXT NOT NULL, answer TEXT NOT NULL, "
            "correct INTEGER NOT NULL, ts REAL NOT NULL)"
        )
        db.execute(
            "CREATE TABLE IF NOT EXISTS mastery "
            "(symbol TEXT PRIMARY KEY, value REAL NOT NULL DEFAULT 0)"
        )
