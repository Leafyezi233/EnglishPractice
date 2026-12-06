"""OpenAI-compatible API client and prompt rendering."""
import json
import requests
from EnglishPractice.config import SYSTEM_PROMPT_PATH, USER_PROMPT_PATH, load_config

def judge_answer(symbol, answer, canonical_name):
    import os
    config = load_config(os.environ.get("ENGLISHPRACTICE_CONFIG") or None)
    config["api_key"] = os.environ.get("ENGLISHPRACTICE_API_KEY", config.get("api_key", ""))
    system_prompt = SYSTEM_PROMPT_PATH.read_text(encoding="utf-8")
    user_prompt = USER_PROMPT_PATH.read_text(encoding="utf-8").format(
        symbol=symbol, canonical_name=canonical_name, answer=answer
    )
    payload = {
        "model": config["model"],
        "temperature": config.get("temperature", 0),
        "messages": [
            {"role": "system", "content": system_prompt},
            {"role": "user", "content": user_prompt},
        ],
        "response_format": {"type": "json_object"},
    }
    response = requests.post(
        config["base_url"].rstrip("/") + "/chat/completions",
        headers={"Authorization": "Bearer " + config["api_key"]},
        json=payload, timeout=config.get("timeout_seconds", 30),
    )
    response.raise_for_status()
    result = json.loads(response.json()["choices"][0]["message"]["content"])
    if not isinstance(result.get("correct"), bool):
        raise ValueError("模型 JSON 的 correct 字段必须是布尔值")
    return result
