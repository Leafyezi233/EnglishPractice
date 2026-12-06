import json
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).parents[1]
SRC = ROOT / "src"

def test_default_paths_are_local_without_personal_path_environment():
    env = os.environ.copy()
    names = ("ENGLISHPRACTICE_HOME", "ENGLISHPRACTICE_CONFIG", "ENGLISHPRACTICE_DATABASE", "ENGLISHPRACTICE_SYSTEM_PROMPT", "ENGLISHPRACTICE_USER_PROMPT")
    for name in names:
        env.pop(name, None)
    code = "import sys; from pathlib import Path; sys.path.insert(0, " + repr(str(SRC)) + "); from EnglishPractice import config; assert config.PERSONAL_DIR == config.ROOT / 'local'; assert config.CONFIG_PATH == config.PERSONAL_DIR / 'config.json'; assert config.DATABASE_PATH == config.PERSONAL_DIR / 'practice.db'; print(config.PERSONAL_DIR)"
    result = subprocess.run([sys.executable, "-c", code], text=True, capture_output=True, cwd=ROOT, env=env, check=True)
    assert str(ROOT / "local") in result.stdout

def test_ignored_launcher_is_not_tracked():
    assert "run_local.bat" in (ROOT / ".gitignore").read_text(encoding="utf-8")
    result = subprocess.run(["git", "ls-files", "--error-unmatch", "run_local.bat"], cwd=ROOT, text=True, capture_output=True)
    assert result.returncode != 0
    template = (ROOT / "run_local.bat.example").read_text(encoding="utf-8")
    assert "PYTHONPATH=%~dp0src" in template
    assert "py -m EnglishPractice.main" in template
    assert "API_KEY=" not in template

def test_configuration_templates_live_in_config_directory():
    config_dir = ROOT / "config"
    assert (config_dir / "config.example.yaml").is_file()
    assert (config_dir / ".env.example").is_file()
    assert (config_dir / "system_prompt.txt").is_file()
    assert (config_dir / "user_prompt.txt").is_file()
    assert not (ROOT / "config.example.yaml").exists()
    assert not (ROOT / ".env.example").exists()
