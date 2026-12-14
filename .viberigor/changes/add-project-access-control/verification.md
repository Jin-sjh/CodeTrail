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
