# EnglishPractice：符号名称专项练习

## 首次设置

需要 Python 3.10+。在项目目录运行：

```powershell
py -m venv .venv
.\.venv\Scripts\Activate.ps1
py -m pip install -r requirements.txt
Copy-Item .env.example .env.local
Copy-Item config.example.yaml local\config.yaml
```

首次运行 `py main.py` 会在 `local/` 下创建 JSON 个人配置、SQLite 练习数据库和提示词文件。请勿把真实密钥写入模板；建议将密钥设置在当前 PowerShell 会话中：

```powershell
$env:ENGLISHPRACTICE_API_KEY = "你的个人密钥"
$env:ENGLISHPRACTICE_HOME = "你的本地数据目录"
$env:ENGLISHPRACTICE_CONFIG = "你的本地数据目录\config.json"
$env:ENGLISHPRACTICE_DATABASE = "你的本地数据目录\practice.db"
py main.py
```

未设置路径变量时默认使用项目目录下 `local/`；设置后程序采用指定的个人目录、配置、数据库及提示词路径。初始化只在文件不存在时创建文件，不覆盖已有个人文件。`.env.example` 和 `config.example.yaml` 仅为公共占位模板；程序不自动加载 `.env`，需由用户安全地设置环境变量。

## 回归测试

```powershell
py -m pip install -r requirements.txt
py -m pytest -q
```

测试全部使用 pytest `tmp_path` 创建临时配置、提示词和数据库，不加载或改动个人配置及练习数据。重复运行不会改变本地个人数据。

## 模块

- `symbols.py`：符号和英文名称。
- `config.py`：配置路径、默认值及非覆盖式初始化。
- `history.py`：练习记录和掌握度读写。
- `scheduler.py`：遗忘曲线和出题调度。
- `ai_judge.py`：OpenAI-compatible API 调用和响应校验。
- `cli.py`：练习流程；`main.py` 是程序入口。

## 调度逻辑

- 每个符号只统计最近 10 次练习，旧记录不参与错误率计算。
- 每次结果按半衰期公式 `2 ** (-间隔天数 / forgetting_half_life_days)` 衰减，未填满的练习槽按 `unseen_prior` 先验加权。
- 最近 10 个出题符号不会重复。
- 错误比例越高，出题权重越高；掌握度越高，出题权重越低。

## 隐私与 Git

`.gitignore` 排除了本地数据目录、配置、环境变量、数据库、日志、缓存和密钥文件。提交前可用 `git status --short` 检查暂存文件；`git ls-files` 可检查已跟踪文件。若敏感文件已经被 Git 跟踪，`.gitignore` 不会自动取消跟踪，需先单独检查并处理。
