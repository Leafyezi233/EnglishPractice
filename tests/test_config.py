import json
from pathlib import Path

import yaml

from EnglishPractice.config import (
    DEFAULT_CONFIG,
    DEFAULT_SYSTEM_PROMPT,
    DEFAULT_USER_PROMPT,
    initialize_files,
    load_config,
)

def test_initialize_creates_parseable_config_and_prompts(tmp_path):
    config_path = tmp_path / "private" / "config.json"
    database_path = tmp_path / "data" / "practice.db"
    system_path = tmp_path / "prompts" / "system_prompt.txt"
    user_path = tmp_path / "prompts" / "user_prompt.txt"

    initialize_files(config_path, database_path, system_path, user_path)

    assert load_config(config_path) == DEFAULT_CONFIG
    assert json.loads(config_path.read_text(encoding="utf-8")) == DEFAULT_CONFIG
    assert system_path.read_text(encoding="utf-8") == DEFAULT_SYSTEM_PROMPT
    assert user_path.read_text(encoding="utf-8") == DEFAULT_USER_PROMPT

def test_example_yaml_is_public_valid_template():
    example_path = Path(__file__).parents[1] / "config" / "config.example.yaml"
    config = yaml.safe_load(example_path.read_text(encoding="utf-8"))
    assert config["api_key"] == "YOUR_API_KEY"
    assert config["history_limit"] == 10
    assert config["data_dir"] == "./local"

def test_environment_template_documents_runtime_paths():
    env_example = (Path(__file__).parents[1] / "config" / ".env.example").read_text(encoding="utf-8")
    assert "ENGLISHPRACTICE_HOME=./local" in env_example
    assert "ENGLISHPRACTICE_API_KEY=YOUR_API_KEY" in env_example

def test_initialization_preserves_existing_personal_files(tmp_path):
    config_path = tmp_path / "config.json"
    config_path.write_text("{\"api_key\": \"private-test-value\"}", encoding="utf-8")
    system_path = tmp_path / "system_prompt.txt"
    system_path.write_text("personal system prompt", encoding="utf-8")
    user_path = tmp_path / "user_prompt.txt"
    user_path.write_text("personal user prompt", encoding="utf-8")

    initialize_files(config_path, tmp_path / "practice.db", system_path, user_path)

    assert config_path.read_text(encoding="utf-8") == "{\"api_key\": \"private-test-value\"}"
    assert system_path.read_text(encoding="utf-8") == "personal system prompt"
    assert user_path.read_text(encoding="utf-8") == "personal user prompt"
