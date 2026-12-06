# EnglishPractice：符号名称专项练习

## 本地运行

需要 Python 3.10+。在项目目录运行：

```powershell
py -m venv .venv
.\.venv\Scripts\Activate.ps1
py -m pip install -r requirements.txt
```

### 双击个人启动脚本

将公共模板 `run_local.bat.example` 复制为 `run_local.bat`，再双击。默认在项目 `local/` 使用或生成 `config.json`、`practice.db`、`system_prompt.txt`、`user_prompt.txt`。脚本通过 `ENGLISHPRACTICE_HOME`、`ENGLISHPRACTICE_CONFIG`、`ENGLISHPRACTICE_DATABASE`、`ENGLISHPRACTICE_SYSTEM_PROMPT`、`ENGLISHPRACTICE_USER_PROMPT` 指定这些路径。需要时可编辑 BAT 中的目录。真实 `run_local.bat` 已被忽略；Git 只跟踪无隐私占位值的模板。不要在 BAT 中写密钥、Token 或密码。

### 普通启动

直接运行 `py -m EnglishPractice.main` 且未指定个人路径变量时，也默认使用项目 `local/`。先运行 `py -m pip install -e .`，或将 `src/` 加入 `PYTHONPATH`。可在启动前设置 `ENGLISHPRACTICE_HOME`、`ENGLISHPRACTICE_CONFIG`、`ENGLISHPRACTICE_DATABASE`、`ENGLISHPRACTICE_SYSTEM_PROMPT` 和 `ENGLISHPRACTICE_USER_PROMPT` 指向个人目录和文件。API 密钥可在当前 PowerShell 会话设置 `ENGLISHPRACTICE_API_KEY`；程序不自动加载 `.env`。初始化只补齐缺少的文件，不覆盖现有个人文件。

`config.example.yaml` 与 `.env.example` 是公共参考模板；当前程序实际读取 JSON 配置，不会自动加载 YAML 或 `.env`。

## pytest 回归测试

```powershell
py -m pytest -q
```

Python 应用模块位于 `src/EnglishPractice/`；BAT 模板将 `src/` 加入 `PYTHONPATH` 后按包启动。pytest 通过 `pyproject.toml` 从 `src/` 加载模块。

测试用 pytest `tmp_path` 创建独立配置、提示词与数据库。默认启动测试在临时目录启动独立 Python 进程，并清除全部 `ENGLISHPRACTICE_*` 变量，不读取或修改项目 `local/` 里的个人文件。可以重复运行。

## Git 隐私

`.gitignore` 排除个人 `run_local.bat`、`local/`、配置、环境变量文件、数据库、日志、密钥和缓存。Git 跟踪 `run_local.bat.example`、配置模板、源代码、测试和文档。新增忽略规则不会自动取消已跟踪文件。

## 代码模块与调度

- `src/EnglishPractice/symbols.py`：符号和名称；`src/EnglishPractice/config.py`：默认路径、配置和初始化。
- `src/EnglishPractice/history.py`：练习记录与掌握度；`src/EnglishPractice/scheduler.py`：遗忘曲线和出题。
- `src/EnglishPractice/ai_judge.py`：OpenAI-compatible API；`src/EnglishPractice/cli.py`：交互流程；`src/EnglishPractice/main.py`：包入口。
- 仅统计每个符号最近 10 次练习；旧结果按半衰期衰减，缺少槽位按 `unseen_prior` 加权。最近 10 个题目不会重复，错误率与掌握度影响出题权重。
