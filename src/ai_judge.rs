//! OpenAI-compatible Chat Completions judge and safe single-pass prompt rendering.

use std::fs;
use std::path::Path;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::{load_config, RuntimePaths, DEFAULT_API_KEY_PLACEHOLDER};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JudgeOutcome {
    pub correct: bool,
    pub feedback: String,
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

    Ok(JudgeOutcome { correct, feedback })
}

pub fn build_completions_url(base_url: &str) -> String {
    format!("{}/chat/completions", base_url.trim().trim_end_matches('/'))
}

fn read_prompt_file(path: &Path) -> Result<String> {
    let raw = fs::read_to_string(path).with_context(|| {
        format!("读取提示词文件失败：{}", path.display())
    })?;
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

    let agent = ureq::AgentBuilder::new()
        .timeout(config.timeout_duration())
        .build();

    let response = match agent
        .post(&url)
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

    let parsed: ChatCompletionResponse = response
        .into_json()
        .context("解析 AI 接口响应 JSON 失败")?;

    let content = parsed
        .choices
        .into_iter()
        .next()
        .and_then(|c| c.message.content)
        .context("AI 接口响应缺少 choices[0].message.content")?;

    parse_judge_content(&content)
}
