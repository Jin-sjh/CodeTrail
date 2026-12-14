# 验证记录：add-project-access-control

任务起点提交：ea5f705

## 任务验证

每个任务完成时追加一行。只有这里有通过记录的任务才能在 `tasks.md` 里打勾。

| 任务 | 运行的命令或检查 | 结果 | 备注 |
|---|---|---|---|
| 1.1 基线 | `cargo clippy …`（含 `--all-targets`）；`cargo test …`；`npm test` | clippy 主目标 7 个警告、测试目标 23 个（7 个重复）；243 通过、3 忽略（三个冒烟）；前端 27 个测试通过 | 与 N5b 收尾时一致（243/3、27、clippy 7/23），无差异 |
| 1.2 | `cargo test … store::`（实现前先红）；`cargo test …` 全量；`cargo clippy …`（含 `--all-targets`） | 先放桩（`SCHEMA_V3` 为空、版本仍为 2）：9 个测试在断言上失败（含新增的 3 个）。实现后全量 246 通过、3 忽略（基线 243 + 新增 3）；clippy 7 / 23，与基线相同。新增：`new_db_has_an_empty_project_access_table`（版本 3、表存在且为空）、`project_access_rejects_empty_null_and_duplicate_paths`（空串、NULL、重复被拒，大小写不同是另一个项目）、`downgrade_v3_to_v2_restores_the_v2_schema`（降一级后结构与新建的第 2 版相同）；`downgrade_restores_the_v1_schema` 改为按顺序降两级，与新建的第 1 版相同。测试辅助 `downgrade_to_v1` 替换了 `search.rs`、`schema.rs` 里直接用 `DOWNGRADE_V2_TO_V1` 的地方，写死版本 2 的断言改用 `DB_VERSION` | 与 tasks.md 的差异：为保持全量测试通过，这一步就接上了最简单的 `migrate_v2_to_v3`（普通事务，第 1、2 版的库都能打开）；立即事务、事务内复查版本、并发打开和失败回滚的测试留给 1.3。版本为 `DB_VERSION + 1` 的库仍被拒绝（现有测试未改动仍通过） |
| 1.3 | `cargo test … store::schema`（先红）；`cargo test …` 全量；`cargo clippy …`（含 `--all-targets`）；三次改坏复核 | 先写测试：6 个新测试里 2 个在断言上失败（`a_stale_connection_skips_a_migration_that_already_happened`、`concurrent_opens_of_an_old_database_both_succeed`），其余 4 个在 1.2 的最简迁移下已通过，靠改坏复核确认有效。实现后全量 252 通过、3 忽略（1.2 之后新增 6）；clippy 7 / 23 同基线。新增：`v2_database_is_migrated_to_v3_without_touching_content`（内容表、检索单元、索引行数不变，授权表为空，结构与新库相同）、`v1_database_is_migrated_through_to_v3`、`failed_v3_migration_leaves_the_v2_database_untouched`（残留同名表时库停在第 2 版，错误带 `project_access`）、`v1_database_stops_at_v2_when_the_last_step_fails`、`a_stale_connection_skips_a_migration_that_already_happened`（三个迁移/修复函数在已迁移的库上直接成功）、`concurrent_opens_of_an_old_database_both_succeed`（两个线程 5 轮，第 1、2 版交替）。改坏复核：A 迁移时不建授权表 → 7 个测试失败；B 迁移时清空检索单元 → 7 个失败；C 迁移时给所有项目授权 → 2 个失败（`v2_…`、`v1_…through_to_v3`）；均已恢复，文件与改坏前逐字节相同 | 新库建表（第 0 版）也改为立即事务加复查。N5b 的迁移、修复、回滚测试未改动仍通过 |
| 1.4 | `cargo test … store::grants`（先红）；`cargo test …` 全量（连跑 3 次）；`cargo clippy …`（含 `--all-targets`）；改坏复核 | 先放桩（写入、列出、读写授权都不做事）：10 个测试里 8 个在断言上失败，2 个桩下空过（撤销无操作、并发写入）靠改坏复核确认。实现后全量 263 通过、3 忽略（1.3 之后新增 11 个）；clippy 7 / 23 同基线。新增 `store::grants` 11 个测试，覆盖 spec：默认未授权、开启并在重新打开库后保持、重复开启保持第一次的授权时间、撤销（对未授权项目撤销无操作）、不认识的路径与空路径报错且不留行、写法不同的路径（大小写、尾部斜杠、首部空白）不能借来授权、列表内容与排序与未归属会话不出现、会话已清理的已授权项目仍在且可撤销、授权记录读出后写进另一个库、另一个连接不停写入时 1500→300 次授权不失败。改坏复核（每次改完都恢复并逐字节核对）：`INSERT OR REPLACE` → 重复开启测试失败；去掉“是否认识”检查 → 2 个失败；撤销不删除 → 2 个失败；撤销清空全部 → 新增的 `revoking_one_project_keeps_the_others` 失败（原有测试没抓到，补了这个测试）；去掉空路径检查 → 1 个失败；授权改回延迟事务 → 并发测试失败（原先的 200 次不够，加到 600 次写入与 300 次授权后连跑 3 次都稳定失败，全量测试仍只多 2 秒） | `StoreError` 加 `InvalidProject`、`UnknownProject`（中文文案）；测试辅助 `add_session_row` 放在 `test_util`，1.5 复用 |
| 1.5 | `cargo test … store::access`（先红）；`cargo test …` 全量；`cargo clippy …`（含 `--all-targets`）；改坏复核 | 先放桩（`is_project_allowed` 恒 false、列表恒为空）：6 个测试里 5 个在断言上失败，1 个（没有授权返回空）桩下空过，靠改坏复核确认。实现后全量 269 通过、3 忽略（1.4 之后新增 6 个）；clippy 7 / 23 同基线（提交后发现 `NotAuthorized` 未使用多出一个警告，已加 `allow(dead_code)` 并在 2.1 使用后移除）。新增 `store::access` 6 个测试：只列已授权项目且结果 JSON 里没有未授权项目的路径（授权前为空，授权后才出现的对照）、没有授权时返回空、已授权但没有会话的项目仍列出且会话数为 0、撤销后下一次调用立即生效、完全相等匹配（大小写、尾部斜杠、首尾空白、反斜杠、空串、不存在的项目都不是已授权）、授权表被删后返回错误而不是当作全部已授权。改坏复核（均已恢复并逐字节核对）：判断改成“任何授权行存在”→ 1 个失败；改成不区分大小写 → 1 个失败；列出时改成含所有会话里的项目 → 3 个失败；列出时丢掉没有会话的授权项目 → 1 个失败 | `StoreError` 加 `NotAuthorized`（不带路径，“不存在”与“未授权”共用）。表约束已保证授权表里没有空串，所以“列出时排除空串”的条件没有单独的测试（防御性的第二道） |
| 2.1 | `cargo test … store::access`（先红）；`cargo test …` 全量；`cargo clippy …`（含 `--all-targets`）；七次改坏复核 | 先放桩（授权层直接转发不带授权的查询）：10 个新测试在断言上失败。实现后全量 280 通过、3 忽略（1.5 之后新增 11 个：access 10 个、`ingest` 里的密钥 1 个）；clippy 7 / 23 同基线（`NotAuthorized` 已被使用，`allow(dead_code)` 已移除）。实现：`store::search` 的 `run` 加 `Scope { All, Authorized }`，授权时在 WHERE 里加 `s.project_path <> '' AND s.project_path IN (SELECT project_path FROM project_access)`；`search`、`list` 收窄为 `pub(in crate::store)`，新增 `search_in`、`list_in`；`access::search`/`list` 经 `scoped()` 在一个读事务里先检查项目过滤再查询。新增测试覆盖 spec：只返回已授权项目（含片段，授权前为空）与授权后看得到的对照、撤销立即生效、按未授权项目过滤与不存在、空串给同一个错误且不回显路径、已授权无命中为空、没有项目路径的会话（全部授权后仍不出现，不带授权的查询看得到它）、与不带授权的查询在所有排序/类型/分页下一致且差别恰好是未归属会话、按文件过滤、翻页不重不漏且下一页位置只按已授权行前进（3、6）、路径写法变体（6 种）按未授权、复制来的轮次（有效份属于未授权的 Y 时看不到；对照：授权 Y 后只有原件）、授权表被删时报错、检查与查询同一份快照（撤销落在两者之间时本次按检查时的授权，下一次立即生效）、密钥场景（已授权项目里搜六个密钥原文无结果，列出的结果 JSON 里没有原文，对照：未被遮蔽的词能搜到）。改坏复核（均恢复并逐字节核对）：① 去掉 SQL 授权条件 → 8 个失败；② 去掉项目过滤检查 → 3 个；③ `IN` 改 `NOT IN` → 8 个；④ `list` 授权层改传 All → 7 个；⑤ `search` 授权层改传 All → 6 个；⑥ 不开读事务 → 1 个（快照测试）；⑦ 授权后 `search_in` 范围改 All → 6 个 | 与 design 一致。“全部授权且无未归属会话时完全一致”用 `DELETE` 去掉未归属会话后逐页比较；子 agent 会话（无项目路径）与未归属会话走同一条 `NULL` 路径，用同一个测试覆盖。`search`、`list` 的可见性收窄编译通过，`store` 以外没有调用方 |
| 2.2 | `cargo test … store::ingest`（先红）；`cargo test …` 全量；`cargo clippy …`（含 `--all-targets`）；八次改坏复核 | 先接好钩子和换库锁、授权读写放空桩：新增 9 个测试里 5 个在断言上失败，其余空过，靠改坏复核确认。实现后全量 288 通过、3 忽略（2.1 之后新增 8 个）；clippy 7 / 23 同基线。实现：`rebuild_inner` 加换库锁与节点钩子（`GrantsRead`、`Swapped`）；读原库授权（无库、无表视为无授权，读不出报错）→ 写进新库并核对行数 → 换库 → 从 `.bak` 对账（只删不加，备份读不出则清空新库授权）→ 删 `.bak`；`IngestState` 加 `swap_lock`，`run_ingest` 用 `rebuild_with_lock`。测试覆盖：重建保留授权（含没有会话的项目，授权时间不变）、不凭空授权、授权读不出则整次失败且原库不变、写不进新库同样失败、读授权后被撤销的在新库里也撤销且之后新增的不带过去、对账读不出备份时全部关闭且重建成功、原库是第 2 版时成功、重建全程持有换库锁并在锁被占用时等待。改坏复核（均已恢复并逐字节核对）：不带授权 → 4 个失败；不对账 → 2 个；备份读不出时不清空 → 1 个；不取换库锁 → 原来的计时测试漏掉，改成用 `try_lock` 的确定性测试后失败；读授权出错当作没有 → 1 个；写授权出错忽略 → 1 个；对账改为全部保留 → 1 个 | 写入后“行数对不上”的检查无法构造出触发场景，没有单独的测试。`IngestState::swap_lock` 在 3.1 的命令接入前加了 `allow(dead_code)` |
| 3.1 | `cargo test … project_access_tests`；`cargo test …` 全量；`cargo clippy …`（含 `--all-targets`）；`npm run lint`、`npm test`、`npm run build`；五次改坏复核 | 全量 294 通过、3 忽略（2.2 之后新增 6 个）；clippy 7 / 23 同基线；前端 lint 无报错、27 个测试通过、build 通过（`tsconfig.tsbuildinfo` 已恢复）。实现：`list_trace_projects`、`set_project_mcp_access` 两个命令及核心函数 `list_trace_projects_core`、`set_project_mcp_access_core`（先取换库锁，再 `schema::open`，用 `grants`），已在 `generate_handler!` 注册，不占采集标记；库忙时返回“数据库正忙，请稍后再试”；`src/types.ts` 加 `TraceProject`；`grants.rs`、`IngestState::swap_lock` 的 `allow(dead_code)` 已移除。测试覆盖：列出与设置往返、不认识的项目与空路径给中文错误且不改授权、普通采集占着标记时设置成功、换库锁被占着时命令等待、忙错误转中文、字段名与 `types.ts` 逐个核对且两个命令已注册。改坏复核（均恢复并逐字节核对）：不取换库锁 → 1 个失败；忙错误不转中文 → 1 个；漏注册命令 → 1 个；前端字段名不一致 → 1 个；设置授权被忽略 → 4 个 | 这一步的测试与实现一起写（命令只是薄包装），没有先红再绿，靠上面的改坏复核确认测试有效；没有从前端实际触发（界面留给 N8） |
| 3.3 | 脚本比对文档与代码；`node .claude/skills/vr-onboard/scripts/manifest.mjs verify` | `trace-schema.md` 加“项目授权（N6）”一节（授权表、升级、重建带授权与对账、换库锁、降级 SQL、残留表的恢复办法、授权查询层的约定、`access` 是 N7 唯一入口、对 N7 的连接约束、相关度旁路、复制轮次与子 agent 会话归属），并改了版本号和查询接口的可见性说明；`architecture.md` 加 `grants.rs`、`access.rs`、两个命令；`domain-model.md` 加“项目授权”“授权查询层”两条术语。脚本比对：文档里的降级 SQL 与代码常量 `DOWNGRADE_V3_TO_V2` 逐行一致、表约束写法与 `SCHEMA_V3` 一致、文档里提到的函数名在代码里都存在；`manifest verify` 通过（没有改受管文件） | `project.md`、`tauri-backend.md` 里的命令数、测试数留到阶段 6 经用户审阅后更新 |
| 3.2 | 不设环境变量运行；`CODETRAIL_SMOKE=1 cargo test --release … smoke_search_real_sessions -- --ignored --nocapture`（用户 2026-12-14 同意修改这个冒烟） | 不设环境变量时仍被忽略；设了之后通过（临时库，约 34 千个检索单元、44 个项目全部授权）。授权层与不带授权的耗时（毫秒，各取预热后三次的中位数）：`error` 1104 / 769，`function` 249 / 245，`.rs` 150 / 400，`src/` 523 / 650，`cargo test` 195 / 186，`错误 信息` 4154 / 2884，`报错` 4375 / 3087，`密钥` 2406 / 3784，`fn` 3065 / 3209，结构化查询 1059 / 1093（前者不带授权，后者授权层）。每条的第一页命中数两者相同（20） | 授权层没有慢一个数量级；两者差异在 0.7 到 2.7 倍之间且方向不一致，是噪声：这台机器当时负载很高（同一次运行里迁移用了 487 秒，上次是 34–84 秒，整个测试 2518 秒）。短词查询本身慢（几秒）是 N5b 已知的行为，与授权无关。结论：授权条件不是瓶颈，不回设计 |

## 规格一致性（阶段 5，2026-12-14）

对照 `tasks.md`（10/10 已打勾，每项有通过记录）、两份规格变更和代码，逐个场景找对应的测试；这一步只核对测试是否存在，不代替运行。

| 规格 | 场景 → 测试 |
|---|---|
| project-access | 新出现的项目默认关闭 → `grants::new_projects_are_listed_as_unauthorized`；开启授权 → `grant_persists_across_reopen_and_revoke_removes_it`；重复开启 → `granting_twice_is_idempotent_and_keeps_the_first_time`；撤销授权 → 同上加 `revoking_an_unauthorized_project_is_a_no_op`、`revoking_one_project_keeps_the_others`；不认识的项目、空路径 → `unknown_and_empty_paths_are_rejected_without_leaving_a_row`；路径写法不同 → `differently_written_paths_are_different_projects`；列表内容 → `list_has_counts_last_activity_order_and_skips_unattributed_sessions`；会话已清理的已授权项目 → `authorized_project_without_sessions_stays_listed_and_revocable` |
| project-access（查询） | 只返回已授权的项目、授权之后看得到、撤销立即生效 → `access::search_and_list_return_only_authorized_projects_and_follow_grants`；按未授权的项目过滤、不存在的项目、已授权项目里没有命中 → `unauthorized_and_unknown_projects_give_the_same_error_but_an_authorized_miss_is_empty`；没有项目路径的会话 → `sessions_without_a_project_never_appear`；与不带授权的查询一致、差别恰好是未归属会话 → `scoped_queries_match_unscoped_ones_except_for_unattributed_sessions`；按文件过滤 → `file_filter_does_not_reach_unauthorized_projects`；翻页 → `paging_skips_unauthorized_rows_without_gaps_or_leaks`；路径写法变体 → `path_variants_of_an_authorized_project_are_unauthorized`；授权表读不出来 → `scoped_queries_fail_without_the_grant_table`、`a_missing_grant_table_is_an_error_not_an_open_door`；复制来的轮次 → `a_copy_of_an_unauthorized_turn_is_not_visible_through_an_authorized_project` |
| project-access（其余） | 列出已授权的项目（只有已授权的、没有授权）→ `only_authorized_projects_are_listed_and_unauthorized_paths_never_appear`、`no_grants_means_an_empty_list`；搜密钥原文 → `ingest::scoped_queries_never_return_secrets`；列出与设置、不认识的项目、采集进行中设置授权、重建换库期间设置授权 → `project_access_tests::list_and_set_round_trip`、`unknown_project_gives_a_chinese_error_and_changes_nothing`、`granting_works_while_an_ingest_is_running`、`commands_wait_for_the_swap_lock` |
| trace-store | 首次采集建库、第 1 版的库、第 2 版的库、迁移失败、两个连接同时打开旧库、库的版本比应用新 → `schema::new_db_has_an_empty_project_access_table`、`v1_database_is_migrated_through_to_v3`、`v2_database_is_migrated_to_v3_without_touching_content`、`failed_v3_migration_leaves_the_v2_database_untouched`、`v1_database_stops_at_v2_when_the_last_step_fails`、`concurrent_opens_of_an_old_database_both_succeed`、`newer_db_version_is_refused_without_changes`；重建 → `ingest::rebuild_reproduces_the_same_content`、`rebuild_keeps_grants_including_projects_without_sessions`、`grants_revoked_or_added_during_rebuild_are_reconciled_after_the_swap`、`unreadable_backup_clears_all_grants_but_the_rebuild_succeeds`、`rebuild_fails_and_keeps_the_old_database_when_grants_cannot_be_read` 与 `…_written`、`failed_rebuild_keeps_the_old_database`、`interrupted_swap_is_restored_before_rebuild`、`rebuild_drops_sessions_whose_source_is_gone` |

结论：没有 CRITICAL。WARNING（1）：“没有项目路径的子 agent 会话”场景与“没有项目路径的会话”共用 `project_path IS NULL` 这一条代码路径，没有单独造一个带父会话的子 agent 夹具；两者在查询层没有区别，所以没有另写测试。

## 六类验证（阶段 5，2026-12-14，HEAD 3a6e3ab）

| 类别 | 命令 | 结果 |
|---|---|---|
| 静态检查 | `cargo clippy …`（含 `--all-targets`）、`cargo check …`、`npm run lint` | clippy 主目标 7、测试目标 23（7 个重复），与基线相同，位置都在 `main.rs`、`security.rs`（历史遗留）；`cargo check` 通过；lint 无报错 |
| 单元与集成 | `cargo test …`、`npm test` | 后端 294 通过、0 失败、3 忽略（三个冒烟，需 `CODETRAIL_SMOKE=1`）；前端 27 通过 |
| 兼容性回归 | N2、N5b 既有测试（采集、有效份、重建、迁移、检索） | 全部仍通过；N5b 的 `search`、`list` 行为和测试不变，只是可见性收窄 |
| 构建 | `npm run build`（`tsconfig.tsbuildinfo` 已恢复） | 通过 |
| 端到端 | 冒烟（任务 3.2，release，真实会话目录的临时库） | 通过，数字见 3.2 |
| 性能与安全 | 冒烟耗时对比；每个任务的改坏复核；独立安全审查（见下） | 授权层不是瓶颈；审查结果见下 |

新增失败：无。

## 审查结论及处理情况（阶段 5，2026-12-14）

独立审查（只读，范围 0323e25..HEAD，在仓库副本里用虚构数据做实验，没有读真实数据）：没有发现 `access::*` 读到、统计到或暗示未授权数据的路径（SQL、过滤、分页、片段、注入、有效份归属、失败即关闭、迁移、降级、可见性都守住）。发现如下，我逐条核实：

| 意见 | 核实与处理 |
|---|---|
| F1（C，窄窗口）重建在换库之后、对账之前被中断，新库留着已被撤销的授权，之后没有任何补救 | 审查者用测试复现；我核对代码确认成立（`restore_interrupted_swap` 只处理“库不在而备份在”）。已修：新增 `ingest::recover_swap`，库和备份同时存在时先对账再删备份；`ingest_root`（采集）和 `rebuild_inner` 开头都调用。新增 `a_crash_between_the_swap_and_the_reconcile_is_repaired_on_the_next_open`（钩子里 panic 模拟被结束）。改坏复核：采集前不补对账 → 失败；库和备份都在时不对账 → 失败 |
| F2（W）两个命令在重建被中断、库只剩备份时用 `schema::open` 建出空库，授权丢失 | 成立。已修：`with_trace_db` 在换库锁内先调用 `recover_swap`。新增 `commands_restore_an_interrupted_rebuild_before_opening_the_database`、`recovery_restores_the_backup_with_its_grants_instead_of_creating_an_empty_database`。改坏复核：命令不先恢复 → 失败 |
| F7（S）对账本身出错时没有清空新库授权 | 成立。已修：`reconcile_grants` 出错时尽力清空新库的授权并保留备份（下次打开再对账）。出错路径难以在测试里构造，没有单独的测试 |
| F3（W）关键词检索的相关度（bm25）用全库词频，多词查询时未授权内容能翻转已授权结果的顺序 | 审查者复现，成立。用户 2026-12-14 决定：授权层不用相关度。已修：`access::search` 把 `Relevance` 按 `Newest` 处理；新增 `result_order_does_not_depend_on_unauthorized_content`（加 30 条未授权内容前后顺序不变，且等于 `Newest`）；改坏复核：把 `Relevance` 放回去 → 该测试失败。`scoped_queries_match_unscoped_ones…` 的对照改为与不带授权的 `Newest` 比。设计 D4、`trace-schema.md` 已同步 |
| F4（S）`access::*` 不强制只读连接 | 与设计一致（只读打开方式是 N7 的任务，文档已写成约束）；记入 N7 的任务输入：提供 `access::open_readonly`，N7 只能用它 |
| F5（S）前端没有 CSP，新命令可被 webview 脚本调用 | 现状不是这次引入的（所有命令都如此）；`dangerouslySetInnerHTML` 一处有转义、审查没有找到可利用的注入。记入 N8（授权界面）的输入：开启授权加用户确认，并评估 CSP；不在这次范围 |
| F6（S）项目身份来自来源文件自报的 cwd | 已知限制（授权的是路径字符串，不是目录所有权），N5 规范化路径之前无法解决；已在文档的授权查询层一节写明键的语义，补一句提醒见交付小结 |

修复之后：全量 298 通过、3 忽略（F1、F2 新增 3 个，F3 新增 1 个），clippy 7 / 23 同基线。

## 验收条件逐条对应（阶段 5，2026-12-14）

| # | 验收条件 | 证据 |
|---|---|---|
| 1 | 新库版本 3、空授权表、与迁移出的库结构相同 | `schema::new_db_has_an_empty_project_access_table`、`v1_database_is_migrated_through_to_v3`（比较结构） |
| 2 | 第 2 版迁移：数据不变、全部未授权；中途失败仍是第 2 版 | `v2_database_is_migrated_to_v3_without_touching_content`、`failed_v3_migration_leaves_the_v2_database_untouched`、`concurrent_opens_of_an_old_database_both_succeed` |
| 3 | 列出项目、设置与撤销、重复设置、重开保持 | `grants::tests` 全部（见“规格一致性”）；命令侧 `project_access_tests::list_and_set_round_trip` |
| 4 | 重建后授权保持、带不过去时失败且原库不变 | `ingest::tests::rebuild_keeps_grants_including_projects_without_sessions`、`rebuild_fails_and_keeps_the_old_database_when_grants_cannot_be_read` 与 `…_written`；阶段 5 又补了中断恢复的测试 |
| 5 | 授权查询层：只返回已授权、未授权与不存在同一个错误、未归属不出现、撤销立即生效、分页过滤排序与 N5b 一致 | `access::tests` 全部。排序一项按用户 2026-12-14 的决定有一处变更：授权层不提供相关度排序，`Relevance` 按 `Newest`，规格已同步；其余排序、分页、过滤与不带授权的查询逐一比对过 |
| 6 | 密钥不出现在库里和授权查询结果里 | `ingest::tests::scoped_queries_never_return_secrets` |
| 7 | 两个命令已注册、中文错误、字段与前端类型对应 | `main.rs` 的 `generate_handler!` 里已注册（`cargo check` 通过）；`project_access_tests` 6 个测试（中文错误、字段）；`src/types.ts` 的 `TraceProject` 与 `ProjectInfo` 字段逐一对应，`npm run build` 通过 |
| 8 | 独立安全审查，在仓库外复现越权 | 见“审查结论及处理情况”：没有读到未授权数据的路径；复现了 3 个授权丢失或复活的问题与 1 个排序旁路，均已修复并加测试 |
| 9 | 全量测试、clippy、lint、测试、build，不新增依赖 | 见“六类验证”；阶段 5 修复后复跑：298 通过、clippy 7 / 23 同基线；`Cargo.toml`、`package.json` 与两份锁文件相对 `origin/main` 无改动 |

## 交付（阶段 6，2026-12-14）

- 规格同步：已完成。新建主规格 `project-access`，`trace-store` 合入两条修改的需求（提交 86249f3）。
- 规则：测试数更新为 298，经用户审阅（提交 97e62ac）。
- 推送：2026-12-14 经用户同意，把 97e62ac 推到新分支 `feat/project-access-control`，远端核对一致。
- PR、CI、合并：尚未。PR 由用户开，描述见 `pr-description.md`；CI 在 PR 开出后才运行。
- 范围外问题：本任务没有新增。I-002、I-003、I-005、I-006、I-007 经用户 2026-12-14 全部继续暂缓，留到下一个任务的阶段 6 再问。
