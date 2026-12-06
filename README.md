# EnglishPractice 符号名称专项练习

## 运行
Python 3.10+，在本目录执行：

a. `py -m pip install -r requirements.txt`
b. py main.py

首次启动会自动生成 config.json、system_prompt.txt、user_prompt.txt 和 practice.db。先在 config.json 填写兼容 OpenAI Chat Completions 的 base_url、api_key、model。两个提示词可以独立修改；保留 user_prompt.txt 的 {symbol}、{canonical_name}、{answer} 占位符，并要求返回含 correct 布尔字段的 JSON。

## 调度逻辑
- 每个符号只使用最近 10 次结果；旧结果不参与错误率。
- 最近练习以半衰期公式 2 ** (-间隔天数 / forgetting_half_life_days) 衰减；缺少的练习槽按 unseen_prior 先验伪记录参与归一化。
- 最近出现的 10 个符号不会再次出题。
- 错误比例越高，抽取权重越高。答题后可将掌握度设为 0–10；数值越高，出题权重越低。
- 每次练习及时间戳保存在本地 SQLite 数据库。
