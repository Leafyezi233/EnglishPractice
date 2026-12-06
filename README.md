# EnglishPractice：符号名称专项练习

## 运行

需要 Python 3.10+。在项目目录运行：

```powershell
py -m pip install -r requirements.txt
py main.py
```

首次运行会自动生成 `config.json`、`system_prompt.txt`、`user_prompt.txt` 和 SQLite 数据库 `practice.db`。请先编辑 `config.json`，填写兼容 OpenAI Chat Completions 的 `base_url`、`api_key` 和 `model`。提示词文件可分别修改；保留用户提示词中的 `{symbol}`、`{canonical_name}`、`{answer}` 占位符，并要求返回含布尔 `correct` 字段的 JSON。

## 模块

- `symbols.py`：符号和英文名称。
- `config.py`：默认配置、提示词及首次启动初始化。
- `history.py`：练习记录与掌握度的 SQLite 读写。
- `scheduler.py`：练习权重及抽题。
- `ai_judge.py`：提示词渲染、API 请求和响应校验。
- `cli.py`：交互练习流程；`main.py` 为启动入口。

## 调度逻辑

- 每个符号只统计最近 10 次练习。
- 每次练习的错误记录按半衰期公式 `2 ** (-间隔天数 / forgetting_half_life_days)` 衰减；缺少的练习槽使用 `unseen_prior` 先验。
- 最近 10 个出题的符号不会重复；如果排除窗口覆盖全部符号，会等待窗口滑动后继续出题。
- 错误比例越高，抽取权重越高。练习后可将掌握度设为 0–10；越高则出题权重越低。
- `config.json` 与练习数据库由 `.gitignore` 排除，避免提交密钥和练习记录。
