//! Offline alias matching and OpenAI-compatible Chat Completions fallback.

use std::fs;
use std::path::Path;
use std::sync::OnceLock;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::{load_config, AppConfig, JudgeMode, RuntimePaths, DEFAULT_API_KEY_PLACEHOLDER};
use crate::symbols::symbol_entry_for;

static HTTP_AGENT: OnceLock<ureq::Agent> = OnceLock::new();

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum JudgeSource {
    LocalExact,
    #[default]
    Llm,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JudgeOutcome {
    pub correct: bool,
    pub feedback: String,
    pub source: JudgeSource,
}

impl JudgeOutcome {
    pub fn new(correct: bool, feedback: impl Into<String>) -> Self {
        Self {
            correct,
            feedback: feedback.into(),
            source: JudgeSource::default(),
        }
    }
}

pub fn normalize_answer(input: &str) -> String {
    let mut words = input
        .split(|c: char| c.is_whitespace() || c == '-' || c == '_')
        .filter(|word| !word.is_empty())
        .peekable();
    let Some(first) = words.next() else {
        return String::new();
    };
    let mut normalized = String::with_capacity(input.len());
    if words.peek().is_none()
        || !["a", "an", "the"]
            .iter()
            .any(|article| first.eq_ignore_ascii_case(article))
    {
        normalized.push_str(first);
    }
    for word in words {
        if !normalized.is_empty() {
            normalized.push(' ');
        }
        normalized.push_str(word);
    }
    normalized.make_ascii_lowercase();
    normalized
}

pub fn match_local_alias(symbol: &str, answer: &str) -> Option<&'static str> {
    let entry = symbol_entry_for(symbol)?;
    let normalized = normalize_answer(answer);
    std::iter::once(entry.canonical_name)
        .chain(entry.aliases.iter().copied())
        .any(|name| normalize_answer(name) == normalized)
        .then_some(entry.canonical_name)
}

pub(crate) fn judge_locally(mode: JudgeMode, symbol: &str, answer: &str) -> Option<JudgeOutcome> {
    if mode == JudgeMode::Llm {
        return None;
    }
    let correct = match_local_alias(symbol, answer).is_some();
    if !correct && mode == JudgeMode::Hybrid {
        return None;
    }
    Some(JudgeOutcome {
        correct,
        feedback: if correct {
            "本地别名匹配"
        } else {
            "未命中本地别名表"
        }
        .into(),
        source: JudgeSource::LocalExact,
    })
}

/// Performs single-pass left-to-right token substitution.
pub fn render_prompt_single_pass(template: &str, vars: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len() + 64);
    let mut rest = template;

    while let Some(brace_idx) = rest.find('{') {
        out.push_str(&rest[..brace_idx]);
        let candidate = &rest[brace_idx..];

        if let Some(&(token, replacement)) =
            vars.iter().find(|&&(tok, _)| candidate.starts_with(tok))
        {
            out.push_str(replacement);
            rest = &candidate[token.len()..];
        } else {
            out.push('{');
            rest = &candidate[1..];
        }
    }
    out.push_str(rest);
    out
}

pub fn render_user_prompt(
    user_prompt_template: &str,
    symbol: &str,
    canonical_name: &str,
    answer: &str,
) -> String {
    render_prompt_single_pass(
        user_prompt_template,
        &[
            ("{symbol}", symbol),
            ("{canonical_name}", canonical_name),
            ("{answer}", answer),
        ],
    )
}

pub fn strip_markdown_json_fence(raw: &str) -> &str {
    let trimmed = raw.trim();
    let fence = "```";
    let Some(after_open) = trimmed.strip_prefix(fence) else {
        return trimmed;
    };

    let body = if let Some(nl_pos) = after_open.find('\n') {
        let lang_tag = after_open[..nl_pos].trim();
        if lang_tag
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            &after_open[nl_pos + 1..]
        } else {
            after_open
        }
    } else {
        after_open
    };

    body.trim()
        .strip_suffix(fence)
        .map(str::trim)
        .unwrap_or_else(|| body.trim())
}

pub fn parse_judge_content(raw_content: &str) -> Result<JudgeOutcome> {
    let cleaned = strip_markdown_json_fence(raw_content);
    let val: Value = serde_json::from_str(cleaned).with_context(|| {
        let preview: String = raw_content.chars().take(200).collect();
        format!("模型输出不是合法的 JSON：{preview}")
    })?;

    let Some(obj) = val.as_object() else {
        bail!("模型 JSON 根节点必须是对象");
    };

    let correct = match obj.get("correct") {
        Some(Value::Bool(b)) => *b,
        Some(other) => bail!("模型 JSON 的 correct 字段必须是布尔值，实际为：{other}"),
        None => bail!("模型 JSON 缺少布尔字段 correct"),
    };

    let feedback = match obj.get("feedback") {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    };

    Ok(JudgeOutcome::new(correct, feedback))
}

pub fn build_completions_url(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.to_ascii_lowercase().ends_with("/chat/completions") {
        trimmed.to_owned()
    } else {
        format!("{trimmed}/chat/completions")
    }
}

fn read_prompt_file(path: &Path) -> Result<String> {
    let raw = fs::read_to_string(path)
        .with_context(|| format!("读取提示词文件失败：{}", path.display()))?;
    Ok(raw.strip_prefix('\u{feff}').unwrap_or(&raw).to_string())
}

#[derive(Debug, Serialize)]
struct ChatCompletionRequest<'a> {
    model: &'a str,
    temperature: f64,
    messages: [ChatMessage<'a>; 2],
}

#[derive(Debug, Serialize)]
struct ChatMessage<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Debug, Deserialize)]
struct ChatCompletionResponse {
    #[serde(default)]
    choices: Vec<ChatChoice>,
}

#[derive(Debug, Deserialize)]
struct ChatChoice {
    message: ChatChoiceMessage,
}

#[derive(Debug, Deserialize)]
struct ChatChoiceMessage {
    content: Option<String>,
}

pub fn judge_answer(
    paths: &RuntimePaths,
    symbol: &str,
    answer: &str,
    canonical_name: &str,
) -> Result<JudgeOutcome> {
    let config = load_config(&paths.config_path)?;
    if let Some(outcome) = judge_locally(config.judge_mode, symbol, answer) {
        return Ok(outcome);
    }
    judge_via_llm(paths, &config, symbol, answer, canonical_name)
}

pub(crate) fn judge_via_llm(
    paths: &RuntimePaths,
    config: &AppConfig,
    symbol: &str,
    answer: &str,
    canonical_name: &str,
) -> Result<JudgeOutcome> {
    let api_key = config.effective_api_key();
    if api_key.is_empty() || api_key == DEFAULT_API_KEY_PLACEHOLDER {
        bail!(
            "尚未配置有效的 API Key，请在 {} 中填写 api_key 或设置环境变量 ENGLISHPRACTICE_API_KEY。",
            paths.config_path.display()
        );
    }

    let system_prompt = read_prompt_file(&paths.system_prompt_path)?;
    let user_template = read_prompt_file(&paths.user_prompt_path)?;
    let user_prompt = render_user_prompt(&user_template, symbol, canonical_name, answer);

    let url = build_completions_url(&config.base_url);
    let payload = ChatCompletionRequest {
        model: &config.model,
        temperature: config.temperature,
        messages: [
            ChatMessage {
                role: "system",
                content: &system_prompt,
            },
            ChatMessage {
                role: "user",
                content: &user_prompt,
            },
        ],
    };

    let agent = HTTP_AGENT.get_or_init(ureq::Agent::new);
    let response = match agent
        .post(&url)
        .timeout(config.timeout_duration())
        .set("Authorization", &format!("Bearer {api_key}"))
        .set("Content-Type", "application/json")
        .send_json(&payload)
    {
        Ok(resp) => resp,
        Err(ureq::Error::Status(code, resp)) => {
            let body = resp.into_string().unwrap_or_default();
            let preview: String = body.chars().take(300).collect();
            bail!("AI 接口返回 HTTP {code}：{preview}");
        }
        Err(ureq::Error::Transport(transport)) => {
            bail!("网络请求失败：{transport}");
        }
    };

    let parsed: ChatCompletionResponse =
        response.into_json().context("解析 AI 接口响应 JSON 失败")?;

    let content = parsed
        .choices
        .into_iter()
        .next()
        .and_then(|c| c.message.content)
        .context("AI 接口响应缺少 choices[0].message.content")?;

    parse_judge_content(&content)
}
