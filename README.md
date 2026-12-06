# EnglishPractice：符号名称专项练习

## 本地运行

需要 Python 3.10+。在项目目录运行：

```powershell
py -m venv .venv
.\.venv\Scripts\Activate.ps1
py -m pip install -r requirements.txt
py -m pip install -e .
```

安装后可直接在 PowerShell 运行 `py -m EnglishPractice.main`。未设置路径变量时，配置、提示词和练习数据库由程序首次启动时生成在 `local/`。个人密钥通过 shell 环境变量 `ENGLISHPRACTICE_API_KEY` 设置；不要把密钥放进脚本。

## 可选个人启动脚本

如需双击启动，可自行在项目根目录创建 `run_local.bat`：

```bat
@echo off
setlocal
set "ENGLISHPRACTICE_HOME=%~dp0local"
set "ENGLISHPRACTICE_CONFIG=%ENGLISHPRACTICE_HOME%\config.json"
set "ENGLISHPRACTICE_DATABASE=%ENGLISHPRACTICE_HOME%\practice.db"
set "ENGLISHPRACTICE_SYSTEM_PROMPT=%ENGLISHPRACTICE_HOME%\system_prompt.txt"
set "ENGLISHPRACTICE_USER_PROMPT=%ENGLISHPRACTICE_HOME%\user_prompt.txt"
py -m EnglishPractice.main
endlocal
```

该 BAT 是个人文件，Git 忽略 `run_local.bat` 及 `run_local.bat.example`。请勿创建或提交含凭证的公共启动模板。

## 配置参考

`config/` 保存公共配置和提示词参考文件；程序不会自动加载 `.env` 或 YAML。个人 JSON 配置和提示词副本写在 `local/`。

## pytest 回归测试

```powershell
py -m pytest -q
```

测试全部位于 `tests/`，用 `tmp_path` 管理独立配置和数据库。测试不读取或改写个人 `local/` 文件。

## 项目布局

- `src/EnglishPractice/`：应用 Python 包。
- `tests/`：回归测试。
- `config/`：配置参考文件及说明。
- `local/`：Git 忽略的个人配置、提示词和练习数据。

`.gitignore` 还排除 API 凭证、环境变量、数据库、日志与缓存。Git 跟踪源代码、pytest 测试、公共配置参考和项目文档；个人 BAT 不跟踪。
