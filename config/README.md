# 配置文件

本目录保存公共配置模板：

- [config.example.json](config.example.json)：与程序默认设置一致的 JSON 模板；需要时复制到个人目录，更改副本。
- `.env.example`：路径与密钥环境变量的占位模板。程序不会自动加载 `.env`。
- `system_prompt.txt`、`user_prompt.txt`：当前版本保留的公共提示词参考文件；应用个人提示词副本从代码内置默认文本生成并写入 `local/`。

应用默认读取 `local/config.json`；也可以使用 `ENGLISHPRACTICE_CONFIG` 指定位置。首次启动只创建缺失文件，不覆盖现有配置、提示词或练习记录。

### 判题方式

| `judge_mode` | 行为 |
| --- | --- |
| `"hybrid"`（默认） | 英文标准名或本地别名命中时直接判对；其余答案请模型判断。旧 JSON 没有此字段时也采用混合模式。 |
| `"local"` | 只查本地标准名和别名。未命中会判错，不检查 API Key，也不会联网。 |
| `"llm"` | 所有答案都交给配置的模型。 |

本地匹配忽略 ASCII 字母大小写、连续空白、连字符/下划线分隔和开头的冠词。`hyphen`、`en dash` 和 `em dash` 有各自的别名，单写 `dash` 不会在本地判对。

需要用模型时，`ENGLISHPRACTICE_API_KEY` 优先于个人配置中的 `api_key`。环境变量中的密钥只在请求时使用，不会写入新配置。`base_url` 可填接口根路径（例如 `https://api.openai.com/v1`），也可直接填完整的 `/chat/completions` 地址。

请勿将密钥或个人运行配置保存于本目录。
