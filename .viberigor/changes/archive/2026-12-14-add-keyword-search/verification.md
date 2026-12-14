# 验证记录：add-keyword-search

任务起点提交：3b1af80

## 任务验证

每个任务完成时追加一行。只有这里有通过记录的任务才能在 `tasks.md` 里打勾。

| 任务 | 运行的命令或检查 | 结果 | 备注 |
|---|---|---|---|
| 1.1 基线 | `cargo clippy …`（含 `--all-targets`）；`cargo test …`；`npm test` | clippy 主目标 7 个警告、测试目标 23 个（7 个重复）；195 通过、2 忽略（两个冒烟）；前端 4 个文件 27 通过 | 改动前在 3b1af80 上运行，与 N2 收尾时记录的一致 |
| 1.2 | `cargo test … store::`；`cargo test …` 全量；`cargo clippy …`（含 `--all-targets`） | 全量 197 通过、2 忽略（基线 195 + 新增 2）。新增 `new_db_has_search_objects`（首次采集建库：版本 2，三个检索对象都在）、`downgrade_restores_the_v1_schema`（降级后 `sqlite_master` 的 type、name、sql 与只执行 `SCHEMA_V1` 的库相同，版本 1，`sqlite_sequence` 里没有 `search_units`）；改用 `DB_VERSION` 与 `DB_VERSION + 1` 的 5 个现有测试通过；`every_foreign_key_child_column_is_indexed` 未改仍通过（外键数 5）；clippy 主目标 7、测试目标 23，与基线相同 | 新库的测试先以断言失败（版本仍是 1）；降级的测试先失败在插入检索单元这一步（表还不存在），实现后通过。改坏复核：从降级 SQL 里去掉 `DROP TABLE search_units`，降级测试失败，恢复后通过。5 个改过的现有测试与版本号无关，改动前后都通过。新增 `StoreError::MigrationFailed`（文案“库升级失败，原来的库没有改动: …”）；第 1 版的库暂时返回这个错误，1.4 实现迁移。`DOWNGRADE_V2_TO_V1` 只有测试用，加了带原因的 `dead_code` 豁免 |
| 1.3 | `cargo test … search_index`；`cargo test …` 全量；`cargo clippy …`（含 `--all-targets`） | 全量 203 通过、2 忽略（新增 6 个）：`turn_body_is_user_and_assistant_text`；`action_body_uses_unescaped_string_values_in_order`（参数里的 `D:\\proj\\…` 在检索文本里是单个反斜杠，按它能搜到；字符串值按参数顺序；键名、数字、布尔不进；不是合法 JSON 时用原文）；`only_canonical_rows_get_units`；`few_stale_units_are_removed_one_by_one`（删掉一个会话、把一轮改成非有效份，共 7 个过期单元逐个删除）；`many_stale_units_trigger_a_full_rebuild`（一半会话重新写入，清空后整体重建，重新写入的内容只出现一次）；`refresh_without_changes_writes_nothing`（第二次删除数和新建数都是 0，`wal_checkpoint(PASSIVE)` 报告 0 帧）。每个测试之后都核对：单元数 = 有效轮次 + 有效动作，目标都是有效份，`search_fts_docsize` 行数 = 单元数、没有孤儿索引行，`integrity-check` 通过。clippy 7 / 23，与基线相同 | 6 个测试先对桩实现失败：4 个失败在断言，2 个失败在查检索文本的 `query_row`（桩没有建单元）。一个测试本身写错：删会话不删 `source_files`，重新写入同一路径违反 UNIQUE，改成删 `source_files`。改坏复核：从不整体重建 → `many_stale…` 失败；总是整体重建 → `few_stale…` 失败；过期判断去掉 `is_canonical = 1` → `few_stale…` 失败；恢复后都通过。与 tasks.md 的差异：测试用 SQL 直接插入轮次和动作，没有用 `write_session`，这样能直接控制 `is_canonical` 和参数原文。`search_index` 模块暂时 `allow(dead_code)`，1.4 接入迁移后移除 |
| 1.4 | `cargo test … store::schema`；`cargo test …` 全量；`cargo clippy …`（含 `--all-targets`） | 全量 206 通过、2 忽略（新增 3 个）：`v1_database_is_migrated_in_place`（第 1 版的库：用 N2 的采集写入 store 下的三个虚构会话（含不是有效份的复制轮次）再降成第 1 版；迁移后版本 2，五张内容表逐行逐列不变，`sqlite_master` 与新建的第 2 版库相同，单元数与索引行数都等于有效份数、没有指向非有效份的单元，`integrity-check` 通过，迁移前的内容按引号短语能搜到）；`failed_migration_leaves_the_v1_database_untouched`（迁移失败：预先建同名表占用 `search_unit_bodies`，打开返回“库升级失败”，之后版本 1、`sqlite_master` 和内容表与迁移前完全相同、没有 `search_units` 和 `search_fts*`）；`migrated_database_is_not_migrated_again`（再次打开单元数和最大 id 不变）；clippy 7 / 23，与基线相同 | 迁移成功的两个测试先对 1.2 的桩（第 1 版直接返回错误）失败；迁移失败的测试在桩上就通过（桩不改库），实现后做改坏复核：把 `SCHEMA_V2` 移到事务外执行，它失败；去掉迁移里的 `refresh`，另两个失败；恢复后都通过。测试取短语的方式改了一次：fixture 里没有 6 个字以上的有效用户文本，改为从检索文本视图取。`search_index` 的 `dead_code` 豁免已移除 |
| 2.1 | `cargo test … store::ingest`；`cargo test …` 全量；`cargo clippy …`（含 `--all-targets`） | 全量 211 通过、2 忽略（新增 5 个，扩展 3 个）。新增：`index_follows_new_and_rewritten_files`（新采集的内容可以搜到、文件被改写：追加一轮后能搜到，去掉后搜不到）；`index_survives_reingesting_everything`（大量内容重新采集：改掉全部 `mask_version`，4 个文件重采后单元集合按自然键不变）；`unchanged_ingest_leaves_the_index_alone`（没有变化时索引不变：单元数、最大 id、索引行数不变，整次采集 `wal_checkpoint(PASSIVE)` 报告 0 帧）；`units_of_a_deleted_source_stay`（来源已不存在的会话）；`rebuild_carries_the_same_index`（重建后单元集合按自然键相同）。扩展：`original_arriving_later_takes_over`（有效份换了：u-o1 的单元先在续接会话下，原会话采集后换到原会话下，始终只有一个）、`resumed_session_copies_are_valid_under_the_original_in_either_order`（两种顺序的单元集合相同）、`database_error_midway_still_leaves_one_valid_copy`（中途出错后已提交的文件有单元）。每一步之后用共享的 `assert_index_consistent` 核对单元与有效份一一对应、索引行数等于单元数、`integrity-check` 通过。clippy 7 / 23 | 8 个测试先对未接入的采集失败（单元数 0）。两处测试本身的问题：两个临时目录的完整路径不同，自然键改为只取文件名。改坏复核：让同步每次都清空重建，`unchanged_ingest…` 失败，恢复后通过。与 tasks.md 的差异：没有改 `recompute_without_changes_writes_no_rows`，“同步也不写”改由新测试在整次采集上断言 0 帧，覆盖重算和同步两步；fixture 的过期单元远少于 1000，全量重采走的是逐个删除，整体重建的路径由 1.3 的测试和冒烟运行覆盖。`assert_index_consistent` 从 `search_index` 的测试模块移到模块级（`#[cfg(test)]`），供两处共用 |
| 2.2 | `cargo test … secrets_never_reach`；`cargo test …` 全量；`cargo clippy …`（含 `--all-targets`） | 全量 211 通过、2 忽略；`secrets_never_reach_the_database_in_plain_text` 扩展后通过：这个会话有检索单元，6 个虚构密钥在 `search_unit_bodies` 里 `instr` 都为 0，按引号短语 `MATCH` 都是 0 条；clippy 7 / 23 | 约束类检查，实现（2.1）后加入，加入时就通过，没有看到它先失败。改坏复核：在 `mask_session` 里跳过动作输出的遮蔽，新检查先失败（“检索文本里有明文”），恢复后通过；新检查放在逐列检查之前，所以失败来自它本身。与 tasks.md 的差异：改坏的位置是 `mask.rs` 的遮蔽，而不是 `write_session`，效果相同（未遮蔽的输出进入内容表和检索文本） |
| 2.3 | `cargo test … store::`；`cargo test …` 全量；`cargo clippy …`（含 `--all-targets`） | 全量 240 通过、3 忽略（冒烟 3 个）。新增 `unchanged_rows_keep_their_units_when_rewritten`（没变的轮次和动作保留单元、变了的换新、旧内容搜不到、追加的能搜到）、`rows_without_identity_are_not_reused`、`reused_units_survive_a_full_rebuild`；扩展 `index_follows_new_and_rewritten_files`（追加一轮后原来有身份的单元都保留，去掉后恢复原样）、`index_survives_reingesting_everything`（遮蔽结果没变时有身份的单元全部复用）、`original_arriving_later_takes_over`（有效份换到原会话时单元复用）；`assert_index_consistent` 加哈希等于当前检索文本哈希的检查；clippy 警告位置与基线相同 | 3.4 冒烟后回到设计加入（用户 2026-12-14 选择复用）。先加列和桩，15 个测试失败；实现后一处期望写严了：虚构数据里没有记录标识的轮次按设计换新单元，测试改为只比较有身份的单元。`many_stale…` 的期望从 (24, 24) 改为只数过期的 (12, 12)，因为重建不再清掉全部单元。改坏复核：不比较哈希 → 3 个失败；不比较身份 → `many_stale…` 失败（不同会话里文本相同的单元被错误复用）；重建时只给新单元写索引 → 2 个失败；重建阈值的分母只数旧单元还是全部单元，测试区分不出来，改成更简单的全部单元（与设计文字一致）|
| 3.1 | `cargo test … store::search::`；`cargo test …` 全量；`cargo clippy …`（含 `--all-targets`） | 全量 218 通过、2 忽略（新增 7 个）：`terms_are_split_by_character_count`（两个汉字是短词、三个汉字是长词）、`any_unicode_whitespace_splits_and_duplicates_are_dropped`（全角空格、制表符、换行，重复词去掉）、`blank_query_is_rejected`（查询为空）、`overlong_query_is_rejected`（9 个词、201 个字拒绝，8 个词、200 个字可以）、`fts_expression_quotes_every_long_term`、`syntax_characters_never_break_the_match`（`a"bc`、`(x) AND y`、`NOT abc`、`abc*`、`col:abc`、`^abc`、`NEAR(abc def)` 等生成的表达式在第 2 版空库上 MATCH 不报错）、`page_limit_is_clamped`；clippy 的警告都在 `main.rs`、`security.rs`，与基线相同（重复计数随构建顺序变成 23 (2 duplicates) / 7 (5 duplicates)，总数不变） | 5 个先对桩失败在断言；分页的那个与实现一起写、语法符号的那个在桩下空过（桩不生成表达式），实现后改坏复核：去掉内部引号的转义，两个测试失败（含语法符号那个）；去掉分页的夹取，分页测试失败；恢复后通过。新增 `StoreError::InvalidQuery`（文案原样给用户）。`search` 模块暂时 `allow(dead_code)`，3.3 改回只在非测试构建豁免 |
| 3.2 | `cargo test … store::search::`；`cargo test …` 全量；`cargo clippy …`（含 `--all-targets`） | 全量 226 通过、2 忽略（新增 8 个）：`list_file_history`（某个文件的修改历史：只列动作按时间排序；轮次按“轮次里有触达它的动作”过滤）、`list_recent_activity_of_a_project`（某个项目的近期活动：半开区间两端各测一次，最新的在前；没有时间的动作取轮次时间）、`units_without_time`（有时间过滤时排除，排序时在最后，两种方向）、`list_filters_by_source_and_kind`（来源、单元类型；不是有效份的复制不出现）、`paging_covers_everything_once`（每页 2 条翻 4 页，合起来等于一次取全部，最后一页没有下一页）、`ties_are_broken_by_natural_key`（时间相同按来源路径，路径相同按行号，插入顺序与期望相反）、`stale_units_are_not_listed`（目标已删除的、目标在同步前变成非有效份的都不出现）、`list_hits_carry_their_location_and_a_head_snippet`（字段齐全；片段换行换空格；超过 120 个字截断加“…”）；clippy 警告位置与基线相同（`main.rs` 16、`security.rs` 8） | 8 个先对桩以断言失败。改坏复核：去掉有效份条件 → `stale_units…` 失败（为此给它补了“同步前降级”的一轮，原写法只删内容、连接本身就会排除）；平局只按 id → `ties…` 失败；去掉 `NULLS LAST` → 2 个失败；区间上界改成闭区间 → `list_recent…` 失败；恢复后都通过。与 tasks.md 的差异：测试数据用 SQL 直接写入会话、轮次、动作和文件触达后同步索引，没有经过 JSONL 解析，这样时间、行号、触达和有效份都能精确控制；采集路径已由 2.1 覆盖。实现上先取一页的 id 和位置，再只为这一页读检索文本 |
| 3.3 | `cargo test … store::search::`；`cargo test …` 全量；`cargo clippy …`（含 `--all-targets`） | 全量 236 通过、2 忽略（新增 10 个）：`every_kind_of_content_is_found`（中文、英文短语、`HELLO` 不分大小写、函数名、单个反斜杠的 Windows 路径、报错码）、`two_character_terms_are_found`（两个汉字、`fn`、`FN`）、`all_terms_must_match`（长词加短词，只含其一的不在）、`syntax_characters_are_literal`（`a"b`、`(x) AND y`、`abc*`、`NOT error`、`error OR rust` 不报错，`NOT` 按字面）、`blank_search_is_an_error`、`relevance_needs_a_long_term`（全是短词时按从新到旧；有长词时结果确定）、`hits_carry_location_and_matching_snippet`、`copies_missing_sources_and_filters`（同一轮只出现一次、来源已不存在的会话仍能搜到、过滤与分页同样适用于检索）、`snippet_is_centred_on_the_first_hit`（命中词在开头、中间、结尾的截断标记；以最早出现的词定位）、`snippet_handles_unicode_case_and_misses`（`ПРИВЕТ` 搜 `привет` 有结果、片段含 `ПРИВЕТ`；都找不到时取开头）；clippy 警告位置与基线相同 | 9 个先对桩失败；“查询为空”复用 3.1 的校验，在桩下就通过。一处是测试的期望写错：命中词在开头时前面没有字，后面仍是 40 个字（设计是“前后各 40 个字”），改了两处期望。改坏复核：去掉短词条件 → 3 个失败；去掉 Unicode 小写的第二级查找 → Unicode 片段测试失败；没有相关度时的默认顺序改成从旧到新 → 4 个失败；短词去掉 `lower()` → `two_character…`（`FN`）失败；恢复后都通过。`search`、`list` 里各自的“相关度退回从新到旧”与 `run` 的排序分支重复、改坏也不影响结果，已删除，只留 `run` 一处。`search` 模块的豁免改回只在非测试构建生效 |
| 3.4 | 不设环境变量运行冒烟测试；`CODETRAIL_SMOKE=1 cargo test --release … smoke_search_real_sessions -- --ignored --nocapture` | 不设环境变量时立即返回、不读目录；设了以后只输出 `smoke-search:` 开头的数字行，数字见下方“冒烟运行的数字”，完整性检查通过 | 第一次 release 运行测出变化过的文件重采每个单元约 16 ms（单元最多的文件 57 s，一次普通增量采集 41 s）。拆开计时（虚构数据）后确认代价在重新分词写索引和建单元，逐行删除每行只要约 0.04 ms，不是原先以为的瓶颈。回到设计加入 2.3（复用），之后重跑。冒烟测试加了两项直接测量：没有变化时的一次同步、在完整大小的索引上逐行删除（回滚，不改库）；第 5、6 步改为打印新建的单元数。`optimize` 没有收益，不加入（design.md Open Questions） |
| 3.5 | 对照代码核对文档里的对象名、列名和结果字段；`node .claude/skills/vr-onboard/scripts/manifest.mjs record …`、`verify` | `trace-schema.md` 加“检索（N5b）”一节：三个对象、检索文本、同步与复用、单元 id、回退到旧版本的 SQL（3.43 及以上的 sqlite3），查询接口的参数、结果字段和约定（路径按原样匹配、短词的大小写只对 ASCII、排序和平局、片段、翻页期间不保证不重不漏、需要只读的打开方式），版本改成 2；`domain-model.md` 加检索单元、检索文本、短词；`architecture.md` 的 `store/` 一行加两个文件和入口。规则经用户审阅后修改：`tauri-backend.md` 的冒烟例外加上 `store::search::tests::smoke_search_real_sessions`，测试数改成 240 个；`project.md` 两处测试数改成 240 个、3 个默认跳过，本机通过日期改成 2026-12-14；manifest 记录后 `verify` 全部一致 | 文档里的对象名和字段名脚本核对全部存在；复用写进同步和单元 id 两条 |
| 4.1 | `cargo test … end_to_end`；`cargo test …` 全量；`cargo clippy …`（含 `--all-targets`） | 全量 240 通过、3 忽略；clippy 警告位置与基线相同。`end_to_end_ingest_migrate_search_rewrite_rebuild`：虚构 fixture 加一个运行时生成的会话，采集 → 降成第 1 版 → 再次采集（迁移）→ 检索 → 改写文件后采集 → 检索 → 重建 → 检索；每一步核对版本为 2、索引一致；迁移前的内容能搜到，`o1.txt` 只在有效份里出现一次，改写后旧词搜不到、新词搜得到；六组查询（含按相关度、从新到旧、从旧到新、Windows 路径、跨文件同一时刻的平局）在重建前后按自然键的结果和顺序相同 | 第一次就通过，做了改坏复核：平局改按库内 id → 起初没有失败，因为原来的查询里没有跨文件的平局；把运行时会话第一轮的时间改成与 sess-orig 第一轮相同、加上 `问题` 按从旧到新的查询后失败。复用不比较哈希 → 失败（改写后旧词仍能搜到）。迁移不做同步 → 这里不失败，因为迁移之后的采集也会同步；这种改坏由 1.4 的 `v1_database_is_migrated_in_place` 发现 |

### 冒烟运行的数字（任务 3.4，2026-12-14，release 构建）

本机约 600 个会话文件、3 万个检索单元。两次运行之间本机负载不同（复用前后首次采集分别是 126 s、97 s，迁移 84 s、34 s），只有重采相关的几项可以直接对比。

| 项目 | 复用之前 | 复用之后 |
|---|---|---|
| 库大小：第 1 版 → 第 2 版 | 203 → 423 MiB | 206 → 432 MiB（+226 MiB，设计估 +186） |
| 迁移 | 84 s，WAL 峰值 221 MiB | 34 s，WAL 峰值 227 MiB |
| 长词查询第一页（`error`、`function`、`.rs`、`src/`、`cargo test`） | 49–309 ms | 22–126 ms |
| 短词查询第一页（`报错`、`密钥`、`fn`、`错误`+`信息`） | 1.4–2.6 s | 0.58–0.66 s |
| 没有变化时的一次同步 | 1.06 s | 0.29 s |
| 一次增量采集 | 41 s（1 个文件变化） | 2.4 s（4 个文件变化） |
| 重采单元最多的文件（约 3500 个单元） | 57 s | 3.5 s，新建 4 个单元 |
| 全部文件重采（遮蔽规则版本变化） | 137 s，整体重建，库涨到 530 MiB | 20 s，新建 3 个单元，库 433 MiB |
| `optimize` | 16 s，库没变小，查询没变快 | 5 s，同样没有收益 |

## 规格一致性

2026-12-14 用 `vr-spec-verify` 检查：只读了 proposal、design、tasks、两份规格变更和 `src-tauri/src/store/` 的代码，按测试函数名核对场景覆盖。没有运行测试或构建，所以这份结论不能代替回归验证。

| 维度 | 状态 |
|---|---|
| 完整性 | 13/13 个任务已打勾；规格变更里有 8 条需求（trace-search 新增 6 条，trace-store 修改 2 条），没有删除或改名的需求，8 条在代码里都找得到 |
| 正确性 | 8/8 条需求有对应实现：`schema.rs:134-222`（第 2 版、迁移、降级）、`search_index.rs:30-140`（同步与复用）、`ingest.rs:195-202`（采集和重建接入同步）、`search.rs:122-366`（切词、`search`、`list`、片段）。29 个场景（trace-search 21 个，trace-store 8 个）都有对应的测试；1 个场景的规格文字比实现绝对（见 WARNING） |
| 一致性 | design 的 D1–D8 都照做了，没有发现违背设计决定的地方；有 2 处小的代码问题（见 SUGGESTION） |

### CRITICAL

无。

### WARNING

1. **实现可能偏离规格：「会话追加内容后再采集」没有排除没有身份的轮次。** 规格 `specs/trace-search/spec.md:24` 说“原来那些轮次和动作的检索单元标识不变”。但按 design D1/D3，`record_id` 为空的轮次 `ident` 也为空（`search_index.rs:59`），不会被复用（`search_index.rs:99`），每次文件重写都会换新 id、重新写索引。解析器里的隐式轮次就没有 `record_id`（`trace/claude_code.rs:787` 的测试断言了这一点）。测试 `rows_without_identity_are_not_reused` 和 `index_follows_new_and_rewritten_files` 验证的也正是这个排除，只比较有身份的单元。实现与设计一致，是规格写得太绝对。**建议**：同步进主规格之前，把 `specs/trace-search/spec.md:24` 改为“原来那些有跨文件身份的轮次（有记录标识）和动作，检索单元标识不变、不重新写索引；没有记录标识的轮次换新的单元”。改规格文字需要用户确认。

### SUGGESTION

1. `search_index.rs:19` 字段注释写“整体重建时是重建前的全部单元数”，但 2.3 之后整体重建也只删剩下的过期单元（`search_index.rs:121-123`），`removed` 统计的是过期单元数（2.3 记录里 `many_stale…` 的期望已改为 (12, 12)）。建议把注释改为“删除的过期单元数（不含被复用的）”。
2. `schema.rs:220` 迁移时写的版本号是字面量 `2`，新建库那条分支用的是 `DB_VERSION`（`schema.rs:204`）。现在两者相等。建议改成具名的目标版本（例如 `const V2: i64 = 2`），或加注释说明这里故意写死成迁移的目标版本：以后 `DB_VERSION` 升到 3 时，这一步仍应写 2，再由下一步迁移接着升。

### 处理

- WARNING 1：已修复。规格场景改为“有记录标识的轮次和全部动作标识不变，没有记录标识的轮次换新单元”，与 design D1/D3 和用户选择复用时说明的限制一致。
- SUGGESTION 1、2：已修复。注释改为“删除的过期单元数（复用之后剩下的那些）”；迁移的目标版本改成具名常量 `V2`，注释写明以后升版本时这一步仍写 2。

### 结论

没有 CRITICAL 问题；1 个 WARNING（规格文字，需用户确认后改规格，不需要改代码），2 个 SUGGESTION。这份检查没有运行测试，验收仍要以“回归验证”一节的实际运行结果为准。

## 回归验证

失败项逐个对照测试基线，标明是新增还是历史遗留。

| 类别 | 命令 | 结果 | 新增失败 | 历史遗留 |
|---|---|---|---|---|
| 静态检查 | `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets`；`cargo check …`；`npm run lint` | clippy 警告位置与基线相同（`main.rs` 16 处、`security.rs` 8 处，全部是历史警告）；check 通过；lint 通过 | 无 | clippy 的历史警告 |
| 单元 | `cargo test --manifest-path src-tauri/Cargo.toml`；`npm test` | Rust 243 通过、3 忽略（3 个冒烟测试，默认跳过）；前端 4 个文件 27 通过 | 无 | 无 |
| 集成 | 同上（`store::ingest`、`store::schema` 的测试走真实的采集、迁移与重建路径，库在临时目录） | 通过 | 无 | 无 |
| 兼容性回归 | 迁移相关测试；用 Python 自带的 SQLite 3.49.1 独立执行 `trace-schema.md` 里的降级 SQL | 第 1 版原地迁移、迁移失败回滚、已迁移不再迁移、更新版本拒绝打开、中间版本的第 2 版库修复，测试都通过；文档里的降级 SQL 与代码常量逐行相同，在独立的 SQLite 上执行后版本为 1、结构与新建的第 1 版相同、`integrity_check` 为 ok | 无 | 无 |
| 端到端 | `end_to_end_ingest_migrate_search_rewrite_rebuild`；`npm run build` | 通过；build 通过（只有历史的代码块体积提示） | 无 | 无 |
| 性能与安全 | release 冒烟运行（3.4，数字见上）；`secrets_never_reach_the_database_in_plain_text`；独立审查 | 一次增量采集 2.4 s，没有变化时的同步 0.29 s，长词查询第一页 22–126 ms，短词 0.6 s 左右；虚构密钥搜不到、检索文本里也没有；审查没有发现安全问题 | 无 | 无 |

前端没有改动，`npm run lint`、`npm test`、`npm run build` 在审查修复之前的 HEAD（a6b3853）上运行；审查修复只动了 `src-tauri/src/store/`，Rust 的检查在修复之后重新运行。CI 在推送后运行（本地是 Windows，其他两个平台待 CI）。

## 审查

| 意见 | 来源 | 处理 |
|---|---|---|
| 规格场景「会话追加内容后再采集」写得比实现绝对 | 规格一致性 WARNING 1 | 已修复规格文字（见上） |
| `RefreshCounts.removed` 注释过时；迁移写版本号用字面量 | 规格一致性 SUGGESTION 1、2 | 已修复 |
| W1 查询里有 NUL 时全文查询报错 `unterminated string` | 独立审查（复现） | 核实属实，规格要求输入只当字面词、不报错。控制字符改为和空白一样做分隔，只有控制字符时是空查询。新测试 `control_characters_separate_terms` 先失败后通过；改坏复核：去掉控制字符分隔 → 失败 |
| W2 任务 2.3 之前的提交写出的第 2 版库没有 `ident` 列，之后每次采集都失败 | 独立审查（复现） | 核实属实。这些提交只在本地，但开发期间可能用它们打开过真实的库。`schema::open` 遇到第 2 版且检索单元表没有 `ident` 时，在一个事务里删掉三个检索对象、按现在的结构重建（内容表不动）。新测试 `intermediate_v2_database_is_repaired`（结构与新建相同、内容不变、索引一致、第二次打开不再重建）先失败后通过；改坏复核：去掉修复分支 → 失败；条件写反 → 2 个失败 |
| W3 短词只对 ASCII 不分大小写，长词按 Unicode | 独立审查（复现） | 核实属实，规格只要求英文不分大小写，`trace-schema.md` 已写明这一限制。改成 Unicode 需要注册自定义函数（rusqlite 的 `functions` 特性）或在 Rust 里逐行比较，不在本次范围，留作已知限制 |
| S1 短词和结构化查询全表扫描，随数据线性增长 | 独立审查（实测） | 设计的 Risks 已列；冒烟实测短词 0.6 s 左右，接受，数据增长时再看 |
| S2 两个进程同时打开第 1 版的库，后一个可能报“库升级失败” | 独立审查 | 库不会损坏，应用内采集串行；N7 加只读打开时再处理，写进 design Compatibility |
| S3 同一文件里两轮都没有行号时，平局落到库内 id | 独立审查 | 已修复：自然键在行号之后加轮次位置。新测试 `turns_without_lines_are_ordered_by_position` 先失败后通过；改坏复核：去掉轮次位置 → 失败 |
| S4 Rust 与 FTS5 的 Unicode 小写不一致时片段退回开头；片段对大正文各建两次字符数组 | 独立审查 | 极少见，接受 |

独立审查：子 agent 只拿到代码范围（3b1af80..HEAD）和需求（需求文档 N5b 节、proposal、规格变更），没有本人的结论；在仓库外的副本里用虚构数据复现，没有读取用户数据，没有运行冒烟测试。它核对过、没有发现问题的部分：同步与复用的正确性、迁移的原子性、参数绑定、查询语法转义、时间区间、分页、密钥。

## QA

这次只做 `store` 模块的库函数，没有 Tauri 命令和界面（用户在阶段 1 确定，留给 N7、N8），所以没有可以在应用里实测的路径，未做真实浏览器验证。代替的是：端到端测试走完采集、迁移、检索、改写、重建的全路径；release 冒烟运行在本机真实会话量上走了迁移、检索、增量采集、重采和全量重采（临时库，只输出数字）。没有用这一版打开真实的 `trace.db`。

## 验收条件

对应 `proposal.md` 的验收条件，逐条给出证据。

| 验收条件 | 证据（测试名、命令输出或可观察结果） | 结论 |
|---|---|---|
| 1 新库版本 2，带检索单元表和 trigram 索引 | `new_db_uses_wal_current_version_and_foreign_keys`、`new_db_has_search_objects` | 通过 |
| 2 第 1 版库迁移：内容不变、有效份都有单元、迁移前的内容能搜到；失败时仍是第 1 版 | `v1_database_is_migrated_in_place`、`failed_migration_leaves_the_v1_database_untouched`、`migrated_database_is_not_migrated_again`；端到端测试迁移后搜到迁移前的内容 | 通过 |
| 3 更新的版本拒绝打开、库不变 | `newer_db_version_is_refused_without_changes`（使用 `DB_VERSION + 1`） | 通过 |
| 4 改写后旧内容搜不到、新内容搜得到、不重复；重建后结果一致；来源已不存在仍能搜到 | `index_follows_new_and_rewritten_files`、`rebuild_carries_the_same_index`、`units_of_a_deleted_source_stay`、`copies_missing_sources_and_filters`、端到端测试 | 通过 |
| 5 中文、英文、函数名、路径、报错各能搜到；两个字的词也能 | `every_kind_of_content_is_found`、`two_character_terms_are_found` | 通过 |
| 6 只返回有效的那份 | `copies_missing_sources_and_filters`、`stale_units_are_not_listed`、端到端测试（`o1.txt` 只出现一次） | 通过 |
| 7 过滤、按时间排序、分页不重不漏 | 3.2 的 8 个测试（项目、来源、时间半开区间、文件路径、排序、分页）、`copies_missing_sources_and_filters` | 通过 |
| 8 结果带来源、会话、位置、时间和片段 | `hits_carry_location_and_matching_snippet` | 通过 |
| 9 密钥原文搜不到、检索文本里也没有 | `secrets_never_reach_the_database_in_plain_text`（每个虚构密钥 `instr` 为 0、`MATCH` 为 0） | 通过 |
| 10 真实数据冒烟：耗时、大小、固定查询词，只输出数字，临时库删除 | `smoke_search_real_sessions`，release 运行的数字见“冒烟运行的数字” | 通过 |
| 11 测试全过、clippy 不新增、前端三项通过、不新增依赖 | 见“回归验证”；`Cargo.toml` 在本任务没有改动 | 通过 |

## 未覆盖的范围

- 没有在应用里实际打开真实的 `trace.db`：本次没有命令和界面，迁移真实库会让旧版本应用无法打开它；冒烟运行在临时库里用同样的数据量代替。
- macOS、Linux 本地没有运行，靠推送后的 CI。
- 两个进程同时迁移（审查 S2）、只读不迁移的打开方式：留给 N7。
- 短词对非 ASCII 字母区分大小写（审查 W3）：已知限制，写在 `trace-schema.md`。
- 数据量远大于本机（3 万个单元）时的查询耗时没有测，短词和结构化查询随数据线性增长。

## 交付

变更说明（项目没有 CHANGELOG，写在这里）：

- 改了什么：本地 Trace 库加了检索。库函数可以按项目、来源、时间、文件列出轮次和动作，也可以按关键词搜内容（中英文、函数名、路径、报错信息），只返回有效的那份，结果带位置、时间和命中片段。这一版还没有命令和界面，用户暂时看不到变化；MCP（N7）和界面（N8）会用到它。
- 对使用的影响：
  - 第一次用新版本启动时，库会原地升级到第 2 版。本机实测 34–84 秒，这一次采集要等升级完成；库的大小约翻倍（本机约 206 MiB → 432 MiB）。
  - 之后的采集照常增量进行，同步检索索引的额外开销通常不到 1 秒。
- 升级时要注意：升级后旧版本应用打不开这个库。要回退到旧版本，先用 sqlite3 命令行（3.43 及以上）执行 `trace-schema.md` 里的降级 SQL。升级失败时库保持原样，下次启动重试。

| 步骤 | 状态 | 链接或说明 |
|---|---|---|
| 正式规格已同步 | 已完成 | 新建 `.viberigor/specs/trace-search/spec.md`（6 条需求、21 个场景）；`.viberigor/specs/trace-store/spec.md` 修改 2 条需求（版本与迁移、重建），新增 2 个场景，现为 10 条需求、33 个场景；与规格变更一致 |
| 推送 | 已完成（2026-12-14，用户同意） | 分支 `feat/keyword-search`，推到提交 `e741019`；推送前在这个提交上运行 lint、前端测试、build、cargo check、cargo test 全部通过 |
| PR | 已开（用户开） | https://github.com/Jin-sjh/CodeTrail/pull/7 ，描述用 `pr-description.md` |
| CI | 通过 | PR #7（提交 `e741019`，https://github.com/Jin-sjh/CodeTrail/actions/runs/49190732688 ）与合并后 main 上的运行（提交 `93a1af9`，https://github.com/Jin-sjh/CodeTrail/actions/runs/49190784143 ）的 Windows、macOS、Ubuntu 全部 success。PR 在 CI 跑完之前就合并了，结果事后补查；公开接口只能看到各任务成败 |
| 合并 | 已完成（用户合并） | 2026-12-14 01:18 UTC 合并进 `main`，合并提交 `93a1af9` |
| 发布 | 不适用 | 本项目没有发布流程 |
| 发布后验证 | 不适用 | 同上 |

本任务记下的范围外问题：无。N2 留下的 I-006、I-007 仍是“待提交”，用户 2026-12-14 决定继续暂缓。审查里接受的几项（短词只对 ASCII 不分大小写、多进程同时迁移、只读打开方式）写在“审查”表和 design Compatibility，属于本需求的已知限制和 N7 的工作，没有记进问题清单。
