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
    code = "import sys; sys.path.insert(0, " + repr(str(SRC)) + "); from EnglishPractice import config; assert config.PERSONAL_DIR == config.ROOT / 'local'; assert config.CONFIG_PATH == config.PERSONAL_DIR / 'config.json'; assert config.DATABASE_PATH == config.PERSONAL_DIR / 'practice.db'; print(config.PERSONAL_DIR)"
    result = subprocess.run([sys.executable, "-c", code], text=True, capture_output=True, cwd=ROOT, env=env, check=True)
    assert str(ROOT / "local") in result.stdout

def test_private_launcher_scripts_are_ignored_and_not_tracked():
    ignore = (ROOT / ".gitignore").read_text(encoding="utf-8")
    assert "run_local.bat" in ignore
    assert "run_local.bat.example" in ignore
    for name in ("run_local.bat", "run_local.bat.example"):
        result = subprocess.run(["git", "ls-files", "--error-unmatch", name], cwd=ROOT, text=True, capture_output=True)
        assert result.returncode != 0
