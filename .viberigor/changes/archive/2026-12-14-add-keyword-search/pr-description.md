## 1. 需求文档与关联任务

- 需求文档：[proposal.md](.viberigor/changes/add-keyword-search/proposal.md)；原始需求为 `source/` 下的 v2 需求文档，第 N5b 节
- 关联 Issue：无

## 2. 功能描述

在本地 Trace 库上加检索：结构化查询（按项目、来源、时间、文件找轮次和动作）和关键词检索（SQLite FTS5，trigram 分词，中英文、函数名、路径、报错信息都能搜；少于 3 个字的词改用子串匹配）。只返回跨文件去重后有效的那份，结果带来源、会话、位置、时间和命中片段。库表结构从第 1 版升到第 2 版，现有的库原地迁移。

这次只做 `store` 模块的库函数，没有 Tauri 命令和界面，留给 N7（MCP）和 N8（界面）。

## 3. 修改范围

- `src-tauri/src/store/schema.rs`：版本 2；新增检索单元表、无内容的 FTS5 索引、检索文本视图；第 1 版原地迁移（一个事务，失败回滚）；开发中间版本的第 2 版库在打开时修复；回退用的降级 SQL
- `src-tauri/src/store/search_index.rs`（新）：检索单元与索引的同步，在每次采集重算有效份之后、同一个事务里执行；重新采集时内容没变的单元复用
- `src-tauri/src/store/search.rs`（新）：查询词切分、`list`、`search`、命中片段；真实数据冒烟测试（默认跳过）
- `src-tauri/src/store/ingest.rs`：采集和重建接入同步；索引相关测试
- `src-tauri/src/store/mod.rs`：两个新模块、两个新错误
- `.viberigor/specs/`：新建 `trace-search`，修改 `trace-store`（版本与迁移、重建）
- `.viberigor/artifacts/project/architecture/`：数据模型、术语、架构文档；`.viberigor/rules/`：测试数与冒烟例外（经审阅）

有意未改动的部分：

- 内容表、两个有效份视图、`IngestReport`、现有命令和前端都不变
- 只读、不迁移的打开方式和多进程同时迁移：留给 N7
- 短词对非 ASCII 字母区分大小写：已知限制，写在 `trace-schema.md`

## 4. 实现方案

摘自 [design.md](.viberigor/changes/add-keyword-search/design.md)：

- 每个有效的轮次、有效的动作一个检索单元；索引用 `content=''`、`contentless_delete=1`，不多存一份原文。检索文本只在一个视图里定义，建索引、短词匹配、片段都从它取。
- 单元不挂外键和触发器，增删全部集中在同步里：FTS5 逐行删除慢，过期单元多时清空后整体重建。
- 复用：N2 对变化过的文件整份重写。第一次冒烟测出正在使用的会话每次采集要多几十秒，于是按跨文件身份加检索文本哈希复用没变的单元，只给真正变了的写索引。
- 查询把每个词当字面短语，平局按来源路径、行号、轮次与动作位置定序，不依赖库内 id，重建前后顺序相同。
- 不采用：外键级联加触发器（删除代价不可控）、外部内容表或普通 FTS 表（删除同样慢、多存原文）、索引所有行再过滤（用户选了只索引有效份）。

## 5. 测试与验证

详见 [verification.md](.viberigor/changes/add-keyword-search/verification.md)。

- 测试方式：`cargo test --manifest-path src-tauri/Cargo.toml`；`cargo clippy … --all-targets`；`cargo check …`；`npm run lint`、`npm test`、`npm run build`；release 构建下的真实数据冒烟运行（临时库，只输出数字）；降级 SQL 在独立的 SQLite 3.49.1 上执行
- 测试结果：Rust 243 通过、3 忽略（3 个冒烟测试，默认跳过）；前端 4 个文件 27 通过；lint、build 通过
- 回归验证结果：没有新增失败；clippy 只有历史警告（`main.rs`、`security.rs`）
- 冒烟（本机约 600 个会话文件、3 万个单元）：迁移后库从约 206 MiB 到 432 MiB；一次增量采集 2.4 s；全部文件重采 20 s；长词查询第一页 22–126 ms，短词约 0.6 s
- 审查：独立子 agent 审查，没有 C 级问题；3 个 W/S 级问题已修复并加测试
- CI 报告：<推送后补>

## 6. 影响与风险

- 数据迁移：新版本第一次打开库时原地迁移到第 2 版（本机实测 34–84 s，阻塞第一次采集），库大小约翻倍。迁移失败时库保持第 1 版、内容不变，采集报“库升级失败”。
- 兼容：旧版本应用拒绝打开第 2 版的库。回退前用 sqlite3 命令行（3.43 及以上）执行 `trace-schema.md` 里的降级 SQL，库回到第 1 版、内容不变。
- 依赖：没有新增依赖。

## 7. 效果展示

无（没有界面和命令）。

## 8. 其他说明

- 重点看 `search_index.rs` 的 `refresh_with`（复用与重建的分支）和 `schema.rs` 的迁移与修复分支。
- 后续：N7 加只读打开方式和 MCP 工具，N8 加界面。

## 9. 提交前自检

- [x] PR 只包含本任务的改动，无关的修改已拆出或撤回
- [x] 项目的 Lint、类型检查和测试命令已在最终提交上运行，结果写在第 5 节

🤖 Generated with [Claude Code](https://claude.com/claude-code)
