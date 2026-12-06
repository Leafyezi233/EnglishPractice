# 配置文件

本目录保存公共配置模板：

- `config.example.yaml`：YAML 参考模板；应用仍读取个人目录中的 JSON 配置。
- `.env.example`：路径与密钥环境变量的占位模板。程序不会自动加载 `.env`。
- `system_prompt.txt`、`user_prompt.txt`：当前版本保留的公共提示词参考文件；应用个人提示词副本从代码内置默认文本生成并写入 `local/`。

请勿将密钥或个人运行配置保存于此目录。
