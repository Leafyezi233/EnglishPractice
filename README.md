# EnglishPractice：标点符号名称练习

## 安装与启动

本项目已使用 **Rust** 重构，基于成熟生态组件构建原生桌面 GUI：
- **GUI 框架**：`eframe` / `egui`
- **本地存储**：`rusqlite`（内置捆绑 SQLite）
- **网络与序列化**：`ureq`（`rustls` TLS）+ `serde` / `serde_json`
- **加权随机池**：`rand`（`WeightedIndex`）

在项目根目录（需安装 Rust 1.80+ 工具链）运行：

```powershell
cargo build --release
cargo run --release
```

启动后打开中文桌面练习窗口：
- 输入标点符号对应的英文名称，按 `Enter` 或点击 **检查答案**，后台线程异步请求 OpenAI 兼容接口完成判定。
- 可随时点击 **跳过 / 下一题** 切换符号，或拖动底部 **用户训练倾向权重** 滑块（默认 `0` 无倾向，正数优先训练，负数减少出现）。
- 首次运行会在 `local/` 自动生成个人 `config.json`、提示词文件与 `practice.db` 数据库；API 密钥请存放在 `local/config.json` 或环境变量 `ENGLISHPRACTICE_API_KEY` 中，切勿写入 Git 跟踪文件。

如需双击启动，可在本地创建被 Git 忽略的 `run_local.bat`，直接启动编译后的 `target\release\english_practice.exe`（若尚未编译则回退执行 `cargo run --release`）。

## 出题权重与遗忘曲线机制

1. **固定 10 槽记忆窗口**：每个符号最多保留最近 `history_limit`（默认 `10`）次作答槽位，第 11 次及更早记录不再参与计算。
2. **空槽最高权重与时间衰减**：空槽具有基础权重 `u = unseen_prior`（默认 `3.0 > 1.0`）。每次真实作答具有结果值 `e`（答对 `0.0`，答错 `1.0`）以及按半衰期 `forgetting_half_life_days`（默认 `14` 天）指数衰减的记忆保持系数 $d_k = 2^{-\Delta t / T_{1/2}}$；单槽权重 $s_k = d_k \cdot e_k + (1 - d_k) \cdot u$。随着时间推移（$d_k \to 0$），即使曾连续答对填满 10 槽，旧槽位也会平滑回升并趋近空槽权重 $u$。
3. **有符号用户倾向权重**：10 个槽位的均值（带最小正数保底 `0.02`）乘以 $2^{\text{user\_bias} / \text{user\_bias\_scale}}$（默认范围 `[-10, 10]`，`0` 为中性倍乘 `1.0`）。
4. **近期防重与归一化随机池**：全局最近出现的 `recent_exclusion`（默认 `10`）个题目权重置为 `0`，其余所有符号权重总和严格归一化为 `1.0` 后按概率抽样。

## 配置与测试

`config/` 保存公共配置与提示词参考模板，个人运行文件保存在 Git 忽略的 `local/`。程序不会自动加载 YAML 或 `.env`。

运行完整回归测试与静态检查：

```powershell
cargo test
cargo clippy --all-targets -- -D warnings
```

测试通过 `tempfile::TempDir` 完全隔离配置与 SQLite 数据库，不会读取或修改 `local/` 下的个人数据。

## 项目目录

- `src/`：Rust 源码模块（`symbols.rs`、`config.rs`、`history.rs`、`scheduler.rs`、`ai_judge.rs`、`gui.rs`、`main.rs`）。
- `tests/`：集成与数学模型回归测试。
- `config/`：公共配置与提示词参考模板。
- `local/`：本地私有的配置、提示词与 SQLite 练习记录（Git 忽略）。
