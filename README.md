# EnglishPractice：标点符号名称练习

## 安装和启动

本项目使用 PySide6（Qt Widgets）构建桌面 GUI，Python 3.10+。在 Windows 项目目录运行：

```powershell
py -m venv .venv
.\.venv\Scripts\Activate.ps1
python -m pip install -r requirements.txt
python -m pip install -e .
python -m EnglishPractice.main
```

启动后显示练习窗口。输入符号名称后按 Enter 或点“检查答案”；AI 判定在后台执行。可跳过题目，并设置 0–10 的掌握度。首次运行会在 `local/` 创建个人 JSON 配置、提示词和 SQLite 数据库；密钥放在 `local/config.json` 或通过 `ENGLISHPRACTICE_API_KEY` 提供，不要写入 Git 跟踪文件。

双击启动可创建个人 `run_local.bat`，内容调用项目虚拟环境 `"%~dp0.venv\Scripts\python.exe" -m EnglishPractice.main`，并设置 `PYTHONPATH` 为项目 `src/`。BAT 不提交到 Git。

## 配置与测试

`config/` 保存共享参考模板，个人运行文件保存在 Git 忽略的 `local/`。程序不会自动加载 YAML 或 `.env`。

使用 `python -m pytest -q` 运行 `tests/` 中的回归测试。测试使用 pytest `tmp_path` 隔离配置和数据库，不读取或更改个人数据。

## 项目目录

- `src/EnglishPractice/`：桌面应用和业务模块。
- `tests/`：回归测试。
- `config/`：公共配置与提示词参考。
- `local/`：个人配置、提示词和练习记录。

出题权重综合最近 10 次结果、遗忘半衰期和掌握度；最近出现的 10 个题目不会重复。
