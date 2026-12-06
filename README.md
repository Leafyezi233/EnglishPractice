# EnglishPractice：符号名称专项练习

## 本地运行

需要 Python 3.10+。在项目目录运行：

```powershell
py -m venv .venv
.\.venv\Scripts\Activate.ps1
py -m pip install -r requirements.txt
Copy-Item config\.env.example config\.env.local
```

### 双击个人启动脚本

将公共模板 `run_local.bat.example` 复制为 `run_local.bat`，再双击。默认在项目 `local/` 使用或生成 `config.json`、`practice.db`、`system_prompt.txt`、`user_prompt.txt`。脚本设置现有 `ENGLISHPRACTICE_HOME`、`ENGLISHPRACTICE_CONFIG`、`ENGLISHPRACTICE_DATABASE`、`ENGLISHPRACTICE_SYSTEM_PROMPT`、`ENGLISHPRACTICE_USER_PROMPT` 变量，并通过 `PYTHONPATH` 从 `src/` 启动。修改路径可编辑个人 BAT；不要把密钥写入脚本。

### 普通启动

安装后运行 `py -m EnglishPractice.main`，或设置 `PYTHONPATH=src` 再运行；未指定路径变量时个人文件默认在 `local/`。`config/` 目录仅保存公共模板和文档，不保存个人运行文件。API 密钥通过当前 shell 环境变量 `ENGLISHPRACTICE_API_KEY` 提供。程序不自动加载 `.env`，首次初始化也不会覆盖已有个人文件。

## pytest 回归测试

```powershell
py -m pytest -q
```

测试代码全部位于 `tests/`，使用 `tmp_path` 创建隔离配置和数据库；默认路径检查只核对模块路径，不读写个人 `local/` 数据。pytest 通过 `pyproject.toml` 从 `src/` 加载应用包。

## 项目布局

- `src/EnglishPractice/`：应用 Python 包。
- `tests/`：回归测试。
- `config/`：公共 YAML、环境变量模板、提示词参考和配置说明；应用读取的个人 JSON 配置仍在 `local/`。
- `local/`：Git 忽略的本地配置、提示词和练习数据库。

`.gitignore` 排除 `run_local.bat`、`local/`、密钥、环境变量、数据库、日志和缓存。Git 跟踪公共模板、源代码、`tests/` 和文档。
