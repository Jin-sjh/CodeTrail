# Tasks

检查点（L3）：CP1 = 1.x，CP2 = 2.x，CP3 = 3.x 加 4.x。每个检查点完成后停下，等用户确认再继续，并各留一个提交作为恢复点。

通用约定：
- Rust 测试命令都带 `--manifest-path src-tauri/Cargo.toml`，下面简写为 `cargo test …`。
- 库一律建在 `std::env::temp_dir()` 下的唯一子目录里（沿用 `ingest.rs` 测试里的 `TempDir`），测试结束删除。
- 检索用的会话不放进 `src-tauri/tests/fixtures/`：在测试运行时把虚构的 Claude Code JSONL 写到临时目录，格式参照 `write_secret_session`。生成函数写一次，放在 `store` 的测试辅助代码里，供各任务共用。
- 每个改变行为的任务都先写会失败的测试（先放桩，让它在断言上失败），再实现。实现前就通过的测试，做改坏复核：把对应判断改成恒真或恒假，确认测试失败，再恢复。
- 每个任务结束跑一次全量 `cargo test …`，结果记进 `verification.md`，任务打勾，单独提交。
- 含反斜杠的字面量只用编辑工具写；多处文档改动用带“恰好匹配一次”断言的脚本（项目规则）。

## 1. 第 2 版与迁移（CP1）

- [x] 1.1 记录回归起点
  - Files: `.viberigor/changes/add-keyword-search/verification.md`（按模板新建）
  - Steps: 改动前运行 `cargo clippy …`、`cargo test …`、`npm test`，把警告数和测试数记进 `verification.md`。
  - Verify: `verification.md` 里有三项基线数字，与 N2 收尾时记录的一致（195 通过 / 2 忽略、27 个前端测试、clippy 主代码 7 / 测试 23），不一致时写明差异的原因。
  - No test needed: 只记录基线。
  - Depends on: 无

- [x] 1.2 第 2 版的新库与降级 SQL
  - Files: `src-tauri/src/store/schema.rs`
  - Steps:
    - 先写会失败的测试，再改代码。
    - `DB_VERSION = 2`；新增 `SCHEMA_V2`，内容是 D1 的 `search_units`、`search_fts` 和 D2 的 `search_unit_bodies` 视图（视图放在最后）。
    - `open` 对第 0 版在一个事务里执行 `SCHEMA_V1`、`SCHEMA_V2`，设版本 2；对第 1 版暂时返回“库升级失败”，由 1.4 实现迁移。
    - 新增 `pub(crate) const DOWNGRADE_V2_TO_V1`（D8，带 `BEGIN`/`COMMIT`）。
    - 改现有测试：`newer_db_version_is_refused_without_changes`、`ingest.rs` 的 `rebuild_refuses_a_newer_database` 和 `interrupted_swap_is_restored_before_rebuild` 改用 `DB_VERSION + 1`；`new_db_uses_wal_version_1_and_foreign_keys`（改名去掉 `version_1`）和 `reopening_existing_db_keeps_tables` 断言 `DB_VERSION`。
  - Verify: `cargo test … store::schema` 通过，覆盖：
    - 「首次采集建库」：新库 `user_version` 是 2，`search_units`、`search_fts`、`search_unit_bodies` 都存在；
    - 「库的版本比应用新」：版本为 `DB_VERSION + 1` 的库打开失败、版本和日志模式不变；
    - 降级：新建的第 2 版库执行 `DOWNGRADE_V2_TO_V1` 后，`sqlite_master`（type、name、sql）与只执行 `SCHEMA_V1` 的库完全相同，`user_version` 是 1，`sqlite_sequence` 里没有 `search_units`；
    - `every_foreign_key_child_column_is_indexed` 不改仍通过（外键数仍是 5）；
    - 全量 `cargo test …` 通过。
  - Depends on: 1.1

- [x] 1.3 检索文本与索引同步
  - Files: `src-tauri/src/store/search_index.rs`（新增）、`src-tauri/src/store/mod.rs`
  - Steps:
    - 先写会失败的测试：用 `write_session`（N2 的写入函数）直接往第 2 版库里写虚构的会话，再调用 `refresh`。
    - 实现 `pub(crate) fn refresh(tx: &Transaction) -> Result<RefreshCounts, StoreError>`，按 D3 的四步：找过期单元（`NOT EXISTS` 有效目标）→ 达到四分之一且不少于 1000 个时 `'delete-all'` 并清空单元，否则按 rowid 逐个删 → 为没有单元的有效行建单元 → 把新单元的检索文本写进索引。`RefreshCounts` 记录删除数、新建数和是否整体重建，供测试和冒烟使用。
    - 阈值写成常量 `REBUILD_MIN_STALE = 1000`。`refresh` 调用内部的 `refresh_with(tx, min_stale)`，测试直接调 `refresh_with` 传入小值，用少量数据就能触发两种方式。
    - 模块暂时只被测试和 1.4 调用，加 `#[cfg_attr(not(test), allow(dead_code))]`，注明“2.1 接入后移除”。
  - Verify: `cargo test … store::search_index` 通过，覆盖：
    - 检索文本（D2）：轮次是用户文本加助手文本；动作含工具名、参数里的字符串值、输出；参数里的 `D:\\a\\b` 在检索文本里是 `D:\a\b`；键名不在其中；多个字符串值按参数里的顺序排列；参数不是合法 JSON 时用原文；
    - 只有有效份有单元：一轮在两个会话里各有一份，只有有效的那份有单元；
    - 逐个删除：把一个会话的内容删掉后 `refresh`，`RefreshCounts` 不是整体重建，那些单元和索引行都没了，其余不变；
    - 整体重建：过期单元超过阈值时走整体重建，结束后单元与有效份一一对应；
    - 两种方式之后都满足：单元数 = 有效轮次数 + 有效动作数，`search_fts_docsize` 行数 = 单元数，`integrity-check` 通过；
    - 再执行一次 `refresh`：删除数和新建数都是 0，`PRAGMA wal_checkpoint(PASSIVE)` 报告的新帧数为 0；
    - 全量 `cargo test …` 通过。
  - Depends on: 1.2

- [x] 1.4 第 1 版原地迁移
  - Files: `src-tauri/src/store/schema.rs`
  - Steps:
    - 先写会失败的测试：用 N2 的写入代码采集虚构会话，再用 `DOWNGRADE_V2_TO_V1` 降成第 1 版，作为迁移的输入。
    - `open` 对第 1 版在一个事务里执行 `SCHEMA_V2`、`search_index::refresh`，设版本 2；任何一步失败都回滚，返回“库升级失败，原来的库没有改动: …”。
  - Verify: `cargo test … store::schema` 通过，覆盖：
    - 「第 1 版的库」：迁移后版本是 2；五张内容表逐行逐列与迁移前相同；每个有效份都有单元和索引行，不是有效份的没有；
    - 迁移出的库与新建的第 2 版库 `sqlite_master` 相同；
    - 「迁移失败」：第 1 版库里预先建一张名为 `search_unit_bodies` 的表，打开失败、错误含“库升级失败”；之后 `user_version` 仍是 1，`sqlite_master` 与迁移前完全相同，没有 `search_units` 和 `search_fts*`，内容表不变；
    - 迁移后再打开一次不重复迁移（版本 2 分支不动库）；
    - 全量 `cargo test …` 通过。
  - Depends on: 1.3

## 2. 采集时同步（CP2）

- [x] 2.1 采集与重建接入同步
  - Files: `src-tauri/src/store/ingest.rs`、`src-tauri/src/store/search_index.rs`
  - Steps:
    - 先写会失败的测试（采集虚构会话后核对单元与有效份）。
    - `ingest_files_into` 在 `recompute_canonical` 之后、同一个事务里调用 `search_index::refresh`；中途出错的路径同样执行。重建走同一个函数，新库自然带完整索引。
    - 去掉 `search_index` 的 `dead_code` 豁免。
    - 扩展 `recompute_without_changes_writes_no_rows`：没有变化的再次采集，`wal_checkpoint(PASSIVE)` 报告的新帧数为 0。
  - Verify: `cargo test … store` 通过，覆盖规格「检索单元与索引」的场景，每个场景之后都核对“单元与有效份一一对应、索引行数等于单元数”：
    - 「新采集的内容可以搜到」：采集后每个有效轮次、有效动作都有单元，复制来的没有；
    - 「文件被改写」：去掉一轮后再采集，那一轮的单元没了，没有重复；
    - 「有效份换了」：续接会话先采集、原会话后采集，单元跟着有效份换到原会话下；两种顺序各测一次（项目规则：测一级时让后面各级给出相反的答案）；
    - 「大量内容重新采集」：改掉所有文件记录的 `mask_version` 后再采集，走整体重建，结束后一一对应；
    - 「没有变化时索引不变」：上面扩展的测试；
    - 中途出错：沿用 `database_error_midway_still_leaves_one_valid_copy` 的注入方式，出错后已提交的文件也有单元；
    - 来源已不存在：删掉一个会话文件再采集，它的单元仍在（内容还在库里）；
    - 重建：重建后的单元集合按自然键（来源路径、行号、`kind`、动作位置）与重建前相同；
    - 全量 `cargo test …` 通过，`integrity-check` 通过。
  - Depends on: 1.4

- [x] 2.2 索引里没有密钥原文
  - Files: `src-tauri/src/store/ingest.rs`（测试模块）
  - Steps: 在 `secrets_never_reach_the_database_in_plain_text` 之后加检查：每个虚构密钥在 `search_unit_bodies` 里 `instr` 为 0，用 `search_fts MATCH` 按引号短语搜不到（少于 3 个字的不会出现，密钥都更长）。
  - Verify: `cargo test … secrets_never_reach` 通过；改坏复核：临时让 `write_session` 写入未遮蔽的参数，确认新检查失败，再恢复；全量 `cargo test …` 通过。
  - Depends on: 2.1

- [x] 2.3 复用内容没变的检索单元（3.4 冒烟后加入，在 CP3 里完成）
  - Files: `src-tauri/src/store/schema.rs`（`SCHEMA_V2` 加 `ident`、`body_hash`）、`src-tauri/src/store/search_index.rs`、`src-tauri/src/store/ingest.rs`（测试）
  - Steps: 按 design.md D3 的新步骤改 `refresh_with`：先建新单元并算哈希，按 `kind`、`ident`、`body_hash` 复用过期单元，再按剩下的过期单元数决定整体重建或逐个删除；`RefreshCounts` 加 `reused`；`assert_index_consistent` 加检查：每个单元的 `body_hash` 等于它当前检索文本的哈希。
  - Verify: 新测试先失败后通过：没变的轮次和动作保留单元 id、变了的换新 id 且旧内容搜不到、`ident` 为空的不复用、复用后仍整体重建时全部单元都有索引行、采集中追加一轮后原单元 id 不变、有效份从复制换到原会话时复用；改坏复核：不比较哈希、不比较 `ident`；全量 `cargo test …` 通过。
  - Depends on: 2.1

## 3. 查询与收尾（CP3）

- [x] 3.1 查询词的切分与校验
  - Files: `src-tauri/src/store/search.rs`（新增）、`src-tauri/src/store/mod.rs`
  - Steps:
    - 先写会失败的测试。
    - 定义 D5 的类型（`UnitKinds`、`SearchOrder`、`SearchFilter`、`Page`、`SearchHit`、`SearchPage`），结果类型派生 `Serialize`，字段 snake_case。
    - 纯函数 `parse_query(text) -> Result<Query, StoreError>`：按 Unicode 空白切词、去重，按 `chars().count()` 分成长词和短词；空查询报“查询为空”，超过 8 个词或 200 个字符报“查询太长”；长词生成 FTS 表达式，`"` 写成 `""`。
    - `Page` 的 `limit` 夹在 1..=100。
  - Verify: `cargo test … store::search` 通过，覆盖：两个汉字是短词、三个汉字是长词；全角空格、制表符也能切分；重复词只留一个；`a"b`、`(x)`、`AND`、`y*` 生成的表达式能被 `search_fts MATCH` 接受（在空的第 2 版库上执行不报错）；空查询和超长查询的错误文案；`limit` 为 0 和 1000 时分别按 1 和 100；全量 `cargo test …` 通过。
  - Depends on: 2.1

- [x] 3.2 结构化查询 `list`
  - Files: `src-tauri/src/store/search.rs`
  - Steps:
    - 先写会失败的测试：在测试运行时生成两个项目、两种来源标签（改库里 `sessions.source` 即可）、不同时间、触达不同文件的虚构会话并采集。
    - 实现 `list`：从 `search_units` 出发，连接目标行并要求 `is_canonical = 1`；单元时间按 D5（动作为空时取轮次）；过滤、排序（平局按自然键，最后 `unit_id`）、多取一条判断下一页；片段取检索文本开头 120 个字。
  - Verify: `cargo test … store::search` 通过，覆盖规格：
    - 「某个文件的修改历史」：按文件路径、只列动作，得到全部触达它的有效动作，按时间排序；轮次单元按“轮次里有这样的动作”过滤；
    - 「某个项目的近期活动」：按项目和时间范围（半开区间，边界值各测一次），最新的在前；时间为空的单元在有时间过滤时被排除、排序时在最后；
    - 「过滤」：来源、单元类型各测一次，符合条件的都在、不符合的都不在；
    - 「翻页不重不漏」：逐页翻到最后，合起来等于一次取全部的结果，最后一页 `next_offset` 为空；
    - 平局定序：两个单元时间相同，按来源路径排；路径也相同时按行号（让后面的键给出相反的顺序）；
    - 过期单元不出现：直接删掉一个会话的内容、不调用 `refresh`，`list` 不返回它的单元；
    - 全量 `cargo test …` 通过。
  - Depends on: 3.1

- [x] 3.3 关键词检索 `search` 与命中片段
  - Files: `src-tauri/src/store/search.rs`
  - Steps:
    - 先写会失败的测试，会话内容在测试里生成，含中文、英文短语、函数名、Windows 路径、报错码、西里尔字母。
    - 实现 `search`：有长词时 `search_fts MATCH` 加 D5 的过滤，短词在候选上用 `instr(lower(body), lower(词))`；全是短词时扫描全部单元；排序按 D5、D6（全是短词时 `Relevance` 退回 `Newest`）。
    - 片段按 D6 的两级查找：ASCII 不分大小写 → 逐字符 Unicode 小写并映射回原位置 → 取开头；前后各 40 个字，截断处加“…”，换行换成空格。
  - Verify: `cargo test … store::search` 通过，覆盖规格：
    - 「各类内容都能搜到」：中文、英文短语、函数名、带单个反斜杠的 Windows 路径、报错码，各自命中对应的单元；英文大小写不同也命中；
    - 「两个字的词」：两个汉字的词有结果；
    - 「多个词」：长词 + 短词组合时，只含其中一个的单元不在结果里；
    - 「输入里有查询语法的符号」：带双引号、括号、`AND`、`*` 的查询按字面匹配、不报错；
    - 「查询为空」；
    - 「按相关度排序时没有长词」：结果按从新到旧；
    - 「结果带引用信息」：动作结果里来源、会话标识、来源路径与行号、轮次与动作位置、工具名、时间都正确，片段含命中词；
    - 「同一轮只出现一次」「来源已不存在的会话」；
    - 片段：命中词在开头、中间、结尾时截断标记正确；`ПРИВЕТ` 搜 `привет` 时片段含 `ПРИВЕТ`；
    - 全量 `cargo test …` 通过。
  - Depends on: 3.2

- [x] 3.4 真实数据冒烟运行
  - Files: `src-tauri/src/store/search.rs`（测试模块）、`.viberigor/changes/add-keyword-search/verification.md`
  - Steps:
    - 写 `smoke_search_real_sessions`：`#[ignore]`，只在 `CODETRAIL_SMOKE=1` 时读取本机会话目录，按 D7 的七步执行，只输出 `smoke-search:` 开头的数字行，结束删除临时目录。
    - 运行，把数字记进 `verification.md`，不写路径和内容。根据重采最大文件、全量重采的耗时复核 D3 的阈值；根据迁移后执行 `optimize` 前后的体积和查询耗时回答 Open Questions。需要改阈值或执行 `optimize` 时，先报告用户再改。
  - Verify:
    - 不设环境变量时 `cargo test … smoke_search_real_sessions -- --ignored` 立即通过且不读真实目录；
    - 设 `CODETRAIL_SMOKE=1` 时输出：迁移前后库大小、迁移耗时、各查询词的命中数和耗时、增量采集耗时与索引行数不变、重采最大文件的耗时与删除数、全量重采的耗时且为整体重建、`integrity-check` 通过；
    - 运行后临时目录已删除。
  - Depends on: 3.3

- [x] 3.5 文档与规则
  - Files: `.viberigor/artifacts/project/architecture/trace-schema.md`、`.viberigor/artifacts/project/architecture/domain-model.md`、`.viberigor/artifacts/project/architecture/architecture.md`、`.viberigor/rules/project.md`、`.viberigor/rules/scopes/tauri-backend.md`
  - Steps:
    - `trace-schema.md` 的“本地库”一节：第 2 版的三个对象、检索文本的组成、单元 id 的稳定性（重新采集换新 id、降级后从 1 重新分配）、迁移、降级 SQL 与它对 sqlite3 版本的要求、查询约定（只读有效份、过滤按原始字符串完全匹配、短词的大小写局限、翻页期间库更新不做保证）。
    - `domain-model.md` 加“检索单元”“检索文本”“短词”。
    - `architecture.md` 登记 `search_index`、`search` 两个模块。
    - 规则改动先交用户审核：`tauri-backend.md` 的冒烟例外补上 `smoke_search_real_sessions`，更新两处测试数。审核通过后改，再用 `node .claude/skills/vr-onboard/scripts/manifest.mjs record <文件>` 重新记录哈希。
  - Verify:
    - 脚本核对 D1 的每个对象名、D5 的每个结果字段名都出现在 `trace-schema.md` 里；
    - 规则改动有用户审核的记录（写进执行记录），`node .claude/skills/vr-onboard/scripts/manifest.mjs verify` 没有报告哈希不符。
  - No test needed: 文档与规则。
  - Depends on: 3.4

## 4. 集成检查

- [x] 4.1 端到端：采集、迁移、检索、重建
  - Files: `src-tauri/src/store/ingest.rs` 或 `src-tauri/src/store/search.rs`（测试模块）、`.viberigor/changes/add-keyword-search/verification.md`
  - Steps: 写一个测试，用运行时生成的虚构会话目录依次执行：采集 → 降成第 1 版 → 再次采集（触发迁移）→ 一组固定查询 → 改写一个文件后采集 → 同一组查询 → 重建 → 同一组查询。
  - Verify:
    - 迁移后迁移前的内容能搜到；
    - 改写后旧内容搜不到、新内容搜得到；
    - 「重建后内容一致」：重建前后同一组查询（含相关度平局的情况）得到顺序相同的结果，比较时用自然键，不比较 `unit_id`；
    - 每一步之后单元与有效份一一对应、`integrity-check` 通过；
    - `cargo test …` 全量通过，结果记进 `verification.md`。
  - Depends on: 3.5
