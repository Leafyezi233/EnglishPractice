//! Configuration defaults, runtime path resolution, sanitization, and local file initialization.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const DEFAULT_BASE_URL: &str = "https://api.openai.com/v1";
pub const DEFAULT_API_KEY_PLACEHOLDER: &str = "YOUR_API_KEY";
pub const DEFAULT_MODEL: &str = "gpt-4o-mini";
pub const DEFAULT_TEMPERATURE: f64 = 0.0;
pub const DEFAULT_TIMEOUT_SECONDS: f64 = 30.0;
pub const DEFAULT_HISTORY_LIMIT: usize = 10;
pub const DEFAULT_RECENT_EXCLUSION: usize = 10;
pub const DEFAULT_FORGETTING_HALF_LIFE_DAYS: f64 = 14.0;
pub const DEFAULT_UNSEEN_PRIOR: f64 = 3.0;
pub const DEFAULT_USER_BIAS_RANGE: [f64; 2] = [-10.0, 10.0];
pub const DEFAULT_USER_BIAS_SCALE: f64 = 3.0;

pub const DEFAULT_SYSTEM_PROMPT: &str = "你是英语标点符号名称判定器。严格依据符号判断英文名称，忽略大小写和首尾空格，接受明确等价名称。只输出 JSON：{\"correct\":true/false,\"feedback\":\"简短说明\"}。";

pub const DEFAULT_USER_PROMPT: &str = "判定用户输入名称是否匹配。符号：{symbol}\n标准名称：{canonical_name}\n用户回答：{answer}\n只返回 system prompt 指定 JSON。";

fn default_base_url() -> String { DEFAULT_BASE_URL.to_string() }
fn default_api_key() -> String { DEFAULT_API_KEY_PLACEHOLDER.to_string() }
fn default_model() -> String { DEFAULT_MODEL.to_string() }
fn default_temperature() -> f64 { DEFAULT_TEMPERATURE }
fn default_timeout_seconds() -> f64 { DEFAULT_TIMEOUT_SECONDS }
fn default_history_limit() -> usize { DEFAULT_HISTORY_LIMIT }
fn default_recent_exclusion() -> usize { DEFAULT_RECENT_EXCLUSION }
fn default_forgetting_half_life_days() -> f64 { DEFAULT_FORGETTING_HALF_LIFE_DAYS }
fn default_unseen_prior() -> f64 { DEFAULT_UNSEEN_PRIOR }
fn default_user_bias_range() -> [f64; 2] { DEFAULT_USER_BIAS_RANGE }
fn default_user_bias_scale() -> f64 { DEFAULT_USER_BIAS_SCALE }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AppConfig {
    #[serde(default = "default_base_url", alias = "api_base_url")]
    pub base_url: String,
    #[serde(default = "default_api_key")]
    pub api_key: String,
    #[serde(default = "default_model")]
    pub model: String,
    #[serde(default = "default_temperature")]
    pub temperature: f64,
    #[serde(default = "default_timeout_seconds")]
    pub timeout_seconds: f64,
    #[serde(default = "default_history_limit")]
    pub history_limit: usize,
    #[serde(default = "default_recent_exclusion")]
    pub recent_exclusion: usize,
    #[serde(default = "default_forgetting_half_life_days")]
    pub forgetting_half_life_days: f64,
    #[serde(default = "default_unseen_prior")]
    pub unseen_prior: f64,
    #[serde(default = "default_user_bias_range")]
    pub user_bias_range: [f64; 2],
    #[serde(default = "default_user_bias_scale")]
    pub user_bias_scale: f64,
    /// Preserves unknown or legacy fields (such as mastery_range) from older config files.
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for AppConfig {
    fn default() -> Self {
        let api_key = env::var("ENGLISHPRACTICE_API_KEY")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(default_api_key);
        Self {
            base_url: default_base_url(),
            api_key,
            model: default_model(),
            temperature: default_temperature(),
            timeout_seconds: default_timeout_seconds(),
            history_limit: default_history_limit(),
            recent_exclusion: default_recent_exclusion(),
            forgetting_half_life_days: default_forgetting_half_life_days(),
            unseen_prior: default_unseen_prior(),
            user_bias_range: default_user_bias_range(),
            user_bias_scale: default_user_bias_scale(),
            extra: BTreeMap::new(),
        }
    }
}

impl AppConfig {
    pub fn from_json_str(json_str: &str, origin_path: &Path) -> Result<Self> {
        let cleaned = json_str.strip_prefix('\u{feff}').unwrap_or(json_str);
        let cfg: Self = serde_json::from_str(cleaned).with_context(|| {
            format!("解析 JSON 配置文件失败：{}", origin_path.display())
        })?;
        Ok(cfg.sanitized())
    }

    pub fn sanitized(mut self) -> Self {
        self.base_url = self.base_url.trim().to_string();
        if self.base_url.is_empty() {
            self.base_url = DEFAULT_BASE_URL.to_string();
        }

        self.model = self.model.trim().to_string();
        if self.model.is_empty() {
            self.model = DEFAULT_MODEL.to_string();
        }

        if !self.temperature.is_finite() || self.temperature < 0.0 {
            self.temperature = DEFAULT_TEMPERATURE;
        } else {
            self.temperature = self.temperature.clamp(0.0, 2.0);
        }

        if !self.timeout_seconds.is_finite() || self.timeout_seconds <= 0.0 {
            self.timeout_seconds = DEFAULT_TIMEOUT_SECONDS;
        } else {
            self.timeout_seconds = self.timeout_seconds.clamp(1.0, 300.0);
        }

        self.history_limit = self.history_limit.clamp(1, 10_000);

        if !self.forgetting_half_life_days.is_finite() || self.forgetting_half_life_days <= 0.0 {
            self.forgetting_half_life_days = DEFAULT_FORGETTING_HALF_LIFE_DAYS;
        } else {
            self.forgetting_half_life_days = self.forgetting_half_life_days.max(0.01);
        }

        // Unseen slot weight must strictly exceed wrong-attempt weight (1.0) so unseen > wrong > right.
        if !self.unseen_prior.is_finite() || self.unseen_prior <= 1.0 {
            self.unseen_prior = DEFAULT_UNSEEN_PRIOR;
        }

        let [low, high] = self.user_bias_range;
        if !low.is_finite() || !high.is_finite() {
            self.user_bias_range = DEFAULT_USER_BIAS_RANGE;
        } else if low <= high {
            self.user_bias_range = [low, high];
        } else {
            self.user_bias_range = [high, low];
        }

        if !self.user_bias_scale.is_finite() || self.user_bias_scale <= 0.0 {
            self.user_bias_scale = DEFAULT_USER_BIAS_SCALE;
        } else {
            self.user_bias_scale = self.user_bias_scale.max(0.1);
        }

        self
    }

    pub fn effective_api_key(&self) -> String {
        env::var("ENGLISHPRACTICE_API_KEY")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.api_key.trim().to_string())
    }

    pub fn timeout_duration(&self) -> Duration {
        let secs = if self.timeout_seconds.is_finite() && self.timeout_seconds > 0.0 {
            self.timeout_seconds.clamp(1.0, 300.0)
        } else {
            DEFAULT_TIMEOUT_SECONDS
        };
        Duration::from_secs_f64(secs)
    }

    pub fn normalized_bias_bounds(&self) -> (f64, f64) {
        let [a, b] = self.user_bias_range;
        if !a.is_finite() || !b.is_finite() {
            return (DEFAULT_USER_BIAS_RANGE[0], DEFAULT_USER_BIAS_RANGE[1]);
        }
        if a <= b { (a, b) } else { (b, a) }
    }

    pub fn clamp_user_bias(&self, bias: f64) -> f64 {
        if !bias.is_finite() {
            return 0.0;
        }
        let (low, high) = self.normalized_bias_bounds();
        bias.clamp(low, high)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimePaths {
    pub personal_dir: PathBuf,
    pub config_path: PathBuf,
    pub database_path: PathBuf,
    pub system_prompt_path: PathBuf,
    pub user_prompt_path: PathBuf,
}

pub fn project_root() -> PathBuf {
    let exe_opt = env::current_exe().ok();
    if let Some(exe) = &exe_opt {
        if let Some(root) = exe
            .parent()
            .and_then(|p| p.parent())
            .and_then(|p| p.parent())
        {
            if root.join("Cargo.toml").exists() || root.join("config").exists() {
                return root.to_path_buf();
            }
        }
    }
    if let Ok(cwd) = env::current_dir() {
        if cwd.join("Cargo.toml").exists() || cwd.join("config").exists() {
            return cwd;
        }
    }
    if let Ok(manifest_dir) = env::var("CARGO_MANIFEST_DIR") {
        return PathBuf::from(manifest_dir);
    }
    if let Some(exe_dir) = exe_opt.as_deref().and_then(Path::parent) {
        return exe_dir.to_path_buf();
    }
    env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn non_empty_env_path(key: &str) -> Option<PathBuf> {
    env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

impl RuntimePaths {
    pub fn from_env() -> Self {
        Self::resolve_with(non_empty_env_path, &project_root())
    }

    pub fn resolve_with<F>(mut get_var: F, root: &Path) -> Self
    where
        F: FnMut(&str) -> Option<PathBuf>,
    {
        let personal_dir = get_var("ENGLISHPRACTICE_HOME").unwrap_or_else(|| root.join("local"));
        let config_path =
            get_var("ENGLISHPRACTICE_CONFIG").unwrap_or_else(|| personal_dir.join("config.json"));
        let database_path = get_var("ENGLISHPRACTICE_DATABASE")
            .unwrap_or_else(|| personal_dir.join("practice.db"));
        let system_prompt_path = get_var("ENGLISHPRACTICE_SYSTEM_PROMPT")
            .unwrap_or_else(|| personal_dir.join("system_prompt.txt"));
        let user_prompt_path = get_var("ENGLISHPRACTICE_USER_PROMPT")
            .unwrap_or_else(|| personal_dir.join("user_prompt.txt"));

        Self {
            personal_dir,
            config_path,
            database_path,
            system_prompt_path,
            user_prompt_path,
        }
    }
}

pub fn initialize_files(paths: &RuntimePaths) -> Result<()> {
    for file_path in [
        &paths.config_path,
        &paths.database_path,
        &paths.system_prompt_path,
        &paths.user_prompt_path,
    ] {
        if let Some(parent) = file_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).with_context(|| {
                    format!("无法创建本地目录：{}", parent.display())
                })?;
            }
        }
    }

    if !paths.config_path.exists() {
        let serialized = serde_json::to_string_pretty(&AppConfig::default())
            .context("序列化默认配置失败")?;
        fs::write(&paths.config_path, serialized).with_context(|| {
            format!("写入默认配置失败：{}", paths.config_path.display())
        })?;
    }

    if !paths.system_prompt_path.exists() {
        fs::write(&paths.system_prompt_path, DEFAULT_SYSTEM_PROMPT).with_context(|| {
            format!("写入系统提示词失败：{}", paths.system_prompt_path.display())
        })?;
    }

    if !paths.user_prompt_path.exists() {
        fs::write(&paths.user_prompt_path, DEFAULT_USER_PROMPT).with_context(|| {
            format!("写入用户提示词失败：{}", paths.user_prompt_path.display())
        })?;
    }

    initialize_database(&paths.database_path)?;
    Ok(())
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

pub fn initialize_database(database_path: &Path) -> Result<()> {
    if let Some(parent) = database_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).with_context(|| {
                format!("无法创建数据库目录：{}", parent.display())
            })?;
        }
    }
    let conn = Connection::open(database_path).with_context(|| {
        format!("打开 SQLite 数据库失败：{}", database_path.display())
    })?;
    conn.busy_timeout(Duration::from_secs(5))?;
    ensure_schema(&conn)
}

pub fn load_config(config_path: &Path) -> Result<AppConfig> {
    let raw = fs::read_to_string(config_path).with_context(|| {
        format!("读取配置文件失败：{}", config_path.display())
    })?;
    AppConfig::from_json_str(&raw, config_path)
}
