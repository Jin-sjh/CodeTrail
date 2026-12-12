# 验证记录：add-local-trace-store

任务起点提交：9d4d1db

## 任务验证

每个任务完成时追加一行。只有这里有通过记录的任务才能在 `tasks.md` 里打勾。

| 任务 | 运行的命令或检查 | 结果 | 备注 |
|---|---|---|---|
| 基线 | `cargo clippy …`；`cargo test …` | clippy 7 个警告（5 个 `map_or` 可简化、1 个 `sort_by_key`、1 个多余的 `if let`）；141 通过，1 忽略（N1+N3 的冒烟测试） | 改动前在 9d4d1db 上运行 |
| 1.1 | `cargo test … security`；`cargo clippy …` | 45 通过（含新增的 `mask_text_matches_mask_secrets_with_and_without_key_rules`）；clippy 仍为 7 个警告 | 新测试先因缺函数编译失败，补空实现后以断言失败（`security.rs` 的等价断言），移入主体后通过；原有的遮蔽与审查回归测试全部通过 |
| 1.2 | `cargo test … store::`；`cargo clippy …`（含 `--all-targets`） | 8 通过：`store::schema::tests` 6 个（新库为 WAL、版本 1、外键开启；重开不重复建表；第 2 版的库被拒绝且版本、日志模式、表都不变；5 个外键子列都有以它开头的索引；两个视图存在；自动建父目录），`store::tests` 2 个（identifier 与 `tauri.conf.json` 一致；默认目录以 identifier 结尾）；clippy 主目标仍为 7 个警告，测试目标里没有来自 `store` 的警告 | schema 的 6 个测试先以断言失败；identifier 的 2 个只核对常量，实现前就通过，没有看到失败。比 D4 多了 `actions.idx`、`file_touches.idx` 两列，用来保留同一父行下的顺序，读回比较需要 |
| 1.3 | `cargo test … store::ingest`；`cargo clippy …` | 3 通过：`stored_sessions_read_back_equal_to_parser_output`（主会话、3 个子 agent、2 个降级 fixture 写入后读回，与 `parse_session_file` 的输出整体 `==`，并断言 fixture 覆盖父链接、降级、文件触达）、`copied_turns_and_actions_are_marked_as_copies`（只有 `u-016` 与 `call-grep-1` 为复制，子 agent 的轮次都不是）、`is_copy_rule`；clippy 主目标 7 个，`store` 无警告 | 测试与实现一起写，没有先看到失败；改用改坏复核：把动作的 `completed_at_ms` 写成 `started_at_ms`、把 `is_copy` 改成“有原始标识就算复制”，3 个测试都失败，恢复后通过。tasks.md 写的“第 30 行开始的那一轮”改为按记录标识 `u-016` 定位 |
| 1.4 | `cargo test … store::ingest`；`cargo test …` 全量；`cargo clippy …` | 新增 7 个全部通过：`second_ingest_skips_unchanged_files`（重复采集）、`appended_file_is_reprocessed_without_duplicates`（文件追加了内容）、`parser_or_mask_version_change_reprocesses`（解析器版本变化，遮蔽版本同理）、`failed_file_is_retried_and_flag_cleared`（上次失败的文件）、`failed_status_alone_forces_retry`、`read_failure_keeps_previous_content`（读不了时原内容和指纹保留）、`unopenable_db_fails_the_whole_run`；全量 160 通过、1 忽略（基线 141 + 本任务新增 19）；clippy 主目标仍为 7 个，`store` 无警告 | 7 个新测试先对空实现以断言失败。改坏复核：去掉“上次失败不跳过”，`failed_status_alone_forces_retry` 失败；去掉遮蔽版本比较，`parser_or_mask_version_change_reprocesses` 失败；恢复后通过。“上次失败的文件”用同名目录制造读取失败：失败时不记录大小，所以重试不依赖把修改时间调回原值 |
| 2.1 | `cargo test … store::`；`cargo clippy …` | 25 通过，新增 7 个：`resumed_session_copies_are_valid_under_the_original_in_either_order`（续接会话复制了原会话的历史，两种顺序的有效集合相同，重复身份数 4）、`original_arriving_later_takes_over`（原会话后来才出现）、`rewritten_fork_that_starts_later_is_not_valid`（分叉改写了会话标识）、`fork_with_the_same_start_loses_on_creation_time`（分叉与原会话同时开始）、`when_the_valid_copy_disappears_another_takes_over`（有效的那份消失）、`pure_copy_file_has_nothing_valid`（文件只含复制来的内容）、`turns_without_record_id_are_always_valid`（没有记录标识的轮次）；clippy 主目标 7 个，`store` 无警告 | 6 个先对空的重算以断言失败；隐式轮次那个在空实现下就通过（空实现不改任何行）。改坏复核：去掉“不是复制来的优先”，3 个失败（含 tasks 指定的“原会话后来才出现”，为此把该测试改成 B 先创建，否则创建时间规则会掩盖）；去掉创建时间这一条，“分叉与原会话同时开始”失败；隐式轮次改成无效，对应测试失败；恢复后都通过。开始前的只数数量核查发现 D6 的开始时间规则有平局（29/107 轮次、323/632 调用），经用户确认加入文件创建时间（0c40325）。fixture 用脚本生成，全部虚构；分叉 C 改为复制 A 的第二轮（复制第一轮会与 A 同时开始，那是 E 的情形） |
| 2.2 | `cargo test …` 全量；`cargo clippy …` | 全量 171 通过、1 忽略。新增：`trace::claude_code::tests::discover_with_errors_counts_walk_errors`（根目录不存在计 1 次出错，正常目录 0 次且结果与原函数相同）、`deleted_source_is_kept_and_marked_then_cleared_when_it_returns`（来源文件被删除、来源文件重新出现，删掉后内容保留且仍有有效份，已标记的不重复计数）、`unreadable_root_fails_without_marking_anything`（会话根目录读不了）、`walk_errors_suppress_missing_marks`；`trace::claude_code` 原有的发现测试全部通过；clippy 主目标 7 个，`store`、`trace` 无警告 | 3 个 store 测试先对空实现以断言失败。改坏复核：去掉“遍历出错不标记”，`walk_errors_suppress_missing_marks` 失败，恢复后通过。**补记 2.1 的漏检**：2.1 新增的 `store/` fixture 被 `trace` 测试的 `temp_projects_root` 一并复制，`discover_lists_main_sessions_and_subagents` 在 a0af488 上是失败的；2.1 只跑了 `store::` 没跑全量，没有发现。本任务让 `temp_projects_root` 跳过 `store/` 后修复；以后每个任务都跑全量 |
| 2.3 | `cargo test …` 全量；`cargo clippy …` | 全量 173 通过、1 忽略。新增 `one_bad_file_does_not_affect_the_batch`（一个文件读不了、一个文件整体无法识别：4 个文件里正常的两个读回与解析结果相等，读不了的记 `failed` 与原因且没有会话，无法识别的为 `metadata_only` 并带原因）、`locked_file_fails_alone_and_is_retried_after_unlock`（仅 Windows：独占打开的文件能 stat 但读不了，单独失败、不记大小，解锁后重试成功）；`store` 无 clippy 警告 | 1.4 已实现这些行为，两个测试实现前就通过，没有看到失败；改用改坏复核：把 stat 失败分支的 `continue` 改成结束整批，`one_bad_file_does_not_affect_the_batch` 失败；把读取失败分支同样改掉，它没有失败（同名目录在 stat 阶段就失败，到不了读取），为此补了独占打开的测试，它在这个改动下失败；恢复后都通过。读取阶段的失败只在 Windows 上有测试 |
| 2.4 | `cargo test …` 全量；`cargo clippy …` | 全量 177 通过、1 忽略。新增 `store::mask` 2 个（敏感键名整个值替换、空值和布尔不动、结构仍是有效 JSON；字符串值按文本规则遮蔽，按键名规则只在启用时作用）；`secrets_never_reach_the_database_in_plain_text`（各处的密钥都被遮蔽、参数里的敏感键名：测试运行时生成含 6 个虚构密钥的会话，遍历所有表的 TEXT 列，checkpoint 后搜索 `trace.db` 与 `-wal` 的原始字节，都找不到；遮蔽处数大于 0；读 `.ts` 的输出不启用按键名遮蔽、原样入库）；`fixtures_are_unchanged_by_masking`（遮蔽处数 0，读回仍与解析结果相等）；clippy 主目标 7 个，`store` 无警告 | 3 个先对空实现以断言失败；`fixtures_are_unchanged_by_masking` 是约束，实现前就通过。改坏复核：跳过动作输出、跳过动作参数、对所有动作都启用按键名遮蔽，三处都让 `secrets_never_reach_the_database_in_plain_text` 失败；恢复后通过。虚构密钥在源码里分段拼出，仓库里没有完整的令牌形态 |
| 2.5 | `cargo test …` 全量；`cargo clippy …` | 全量 183 通过、1 忽略。新增 6 个：`rebuild_reproduces_the_same_content`（重建后内容一致：四张内容表按来源路径、行号、标识和字段值比较相同，无残留的 `.rebuild`、`.bak`，重建后再采集全部跳过）、`failed_rebuild_keeps_the_old_database`（重建失败）、`rebuild_drops_sessions_whose_source_is_gone`（来源已清理的历史）、`rebuild_refuses_a_newer_database`、`rebuild_while_database_is_open_keeps_it`（仅 Windows：别的连接开着库时换不下来，原库不变、无残留）、`rebuild_without_an_existing_database`；clippy 主目标 7 个，`store` 无警告 | 5 个先对空实现以断言失败，开着库的那个是之后补的。改坏复核：采集失败后不返回、版本检查失效、换不下时不删临时库，三处各让对应测试失败；恢复后通过。没有覆盖：换下原库时主文件已改名、`-wal` 改名失败的回滚分支（需要只锁住 `-wal`，没有构造） |
| 3.1 | `cargo test …` 全量；`cargo clippy …` | 全量 188 通过、1 忽略。新增 `store::tests` 5 个：`second_begin_while_running_is_busy`（采集进行中再次触发）、`panic_while_running_releases_the_flag`（采集中途意外中止之后）、`finish_records_the_last_report`（查询采集状态）、`guard_moves_into_a_background_thread`、`report_serializes_with_snake_case_fields`；`store` 无 clippy 警告 | 3 个先对空实现以断言失败；panic 那个在空实现下通过（空实现从不置位），序列化那个只核对字段名。改坏复核：去掉守卫 `Drop` 里的复位，4 个失败（含 panic 那个），恢复后通过。`IngestReport` 加了 `trigger` 字段（启动、手动、重建） |
| 3.2 | `cargo check …`；`cargo test …` 全量；`cargo clippy …`；`grep` 核对 `generate_handler!` | check 无警告；全量 189 通过、1 忽略（新增 `run_ingest_records_the_report_and_releases_the_flag`：重建失败与找不到用户目录时结果带原因和触发方式，状态记下结果并释放标记）；clippy 主目标仍为 7 个；三个命令都已注册 | 去掉 `trace`、`store` 的 `dead_code` 豁免后有 4 处未使用：原 `discover_session_files`（D7 要求行为不变，留给测试）、`IDENTIFIER` 与 `default_db_dir`（留给 N7）、`ingest_files`（文件列表入口，测试用），各自加了带原因的豁免。命令在整次失败时返回错误文案，最近一次结果仍记在状态里。启动时的后台采集留到 4.1 在窗口里确认 |
| 3.3 | `npm test`；`npm run lint`；`npm run build`；脚本比对 `IngestReport`、`IngestStatus` 的 Rust 与 TS 字段 | 26 通过（原 19 个 + `Settings.test.tsx` 7 个：最近一次结果、还没有结果、整次失败的原因、立即采集、命令返回错误、取消删除与确认后调用（确认层含后果说明）、采集进行中打开设置页（假定时器：先显示正在采集且按钮禁用，1999 毫秒不查、2000 毫秒再查，结束后显示结果、不再轮询））；lint 无问题；build 通过（`tsconfig.tsbuildinfo` 已还原）；两个类型的字段名与顺序完全一致 | 7 个先对空页面以断言失败；“删除并重建”那条第一次因为文字同时匹配按钮而失败，改为在结果区里查找。改坏复核：去掉轮询、按钮绕过确认层直接重建，各让对应测试失败，恢复后通过。`App.test.tsx` 原来断言“设置 - 开发中”，改为把设置页替换成占位并断言占位 |
| 3.4 | 不设环境变量：`cargo test … smoke_ingest_real_sessions -- --ignored`；设 `CODETRAIL_SMOKE=1` 后同一命令加 `--nocapture`（用户在 N2 阶段 1 同意） | 不设变量时 0.00 秒通过，不读真实目录。真实运行通过（67.7 秒，debug 构建）：第一次 59.3 秒，文件 477 个全部处理，失败 0，遍历出错 0，写入轮次 3088、动作 34263，遮蔽 2891 处；第二次 8.0 秒，处理 2、跳过 475、失败 0；两次之间没有变化的文件 475 个，重新处理 0，新增行 0；会话 477（仅元信息 0），轮次 3088（复制 778、有效 2203、复制且有效 0），动作 34267（复制 9372、有效 24263），文件触达 7046；跨文件重复的身份 4344；checkpoint 后库文件 153.9 MiB、`-wal` 0；临时目录已删除 | 只输出数字，没有路径和内容。第二次处理的 2 个是运行期间仍在写的会话文件。第二次的 8 秒大部分是两个大文件的重新解析和全库有效份的重算，没有单独计时；库的大小（约 154 MiB）在 design.md 估计的“几百 MB 量级”以内 |
| 3.5 | 脚本核对 `schema.rs` 的 5 张表和每个列名都出现在 `trace-schema.md`；`grep -c` “出现最多的会话标识”；`manifest.mjs verify` | 5 张表、全部列都有，缺失为空；“出现最多的会话标识”0 处；manifest：所有受管文件与记录一致 | 文档：`trace-schema.md` 的跨文件一节改为 D6 的做法（含创建时间平局规则），新增“本地库”一节；`domain-model.md` 加 9 个术语；`architecture.md` 登记 `trace/`、`store/`、设置页和三个命令。规则：5 处改动经用户 2026-12-12 审核同意（`project.md` 的测试数、写入范围、验证表两行；`tauri-backend.md` 的测试数和冒烟例外），改后用 `manifest.mjs record` 重新记录哈希 |
| 4.1（自动部分） | `cargo test …` 全量 | 190 通过、2 忽略。新增 `end_to_end_ingest_repeat_delete_and_rebuild`：把整个 fixture 目录当会话根目录（11 个文件），依次采集、再采集（全部跳过）、删除原会话后采集（新标记不存在 1，有效份不变）、重建（原会话消失，有效的那份换到纯复制或分叉下），每一步核对有效份视图的行数等于不同身份数加隐式轮次数，重建后无残留 | 窗口里的手动验证等用户完成后补记 |
| 4.1（范围外修复） | `netstat -ano` 查 1420 端口；`cargo test … identifier_matches` | 用户第一次手动验证时窗口显示的是另一个本地项目的前端：两个项目的 Vite 都在 1420，CodeTrail 的在 `127.0.0.1`，另一个在 `[::1]`；`devUrl` 写的 `localhost` 被解析到 IPv6 那个。经用户同意把 `devUrl` 改为 `http://127.0.0.1:1420`，与 `vite.config.ts` 的 `host` 一致；配置仍可解析，identifier 测试通过 | 不属于 N2 的范围，单独提交；N2 的后端不受影响 |
| 4.1（手动部分） | 用户在 `npm run tauri dev` 的窗口里手动验证 | 用户 2026-12-12 回复“验证通过”：窗口、仪表盘、工具管理正常；设置页显示采集结果，立即采集后结果更新，删除并重建库的确认层文案正确、取消不发生变化 | 第一次验证时窗口串到另一个项目的前端，修复 devUrl 后重做 |

## 规格一致性

2026-12-12，用 vr-spec-verify 对照 `tasks.md`、`specs/trace-store/spec.md`、`design.md` 和代码（只读代码与测试，不运行）。

| 维度 | 状态 |
|---|---|
| 完整性 | 15/15 个任务已完成；10 条 ADDED 需求，无 MODIFIED、REMOVED、RENAMED |
| 正确性 | 10/10 条需求有实现；30 个场景中 29 个有自动化测试，1 个（启动采集不阻塞窗口）靠手动验证 |
| 一致性 | D1–D12 都照做；代码风格与现有 `trace/` 模块一致 |

需求与实现、测试的对应：

| 需求 | 实现 | 测试 |
|---|---|---|
| 库的位置、模式与版本 | `main.rs` 的 `trace_db_path`；`store/schema.rs` 的 `open` | `new_db_uses_wal_version_1_and_foreign_keys`、`newer_db_version_is_refused_without_changes`、`rebuild_refuses_a_newer_database`、`identifier_matches_tauri_conf` |
| 入库内容与来源引用 | `store/ingest.rs` 的 `write_session` | `stored_sessions_read_back_equal_to_parser_output` |
| 按文件增量采集 | `fingerprint`、`ingest_files_into` | `second_ingest_skips_unchanged_files`、`appended_file_is_reprocessed_without_duplicates`、`parser_or_mask_version_change_reprocesses`、`failed_file_is_retried_and_flag_cleared`、`failed_status_alone_forces_retry` |
| 跨文件重复只有一份有效 | `recompute_canonical`、`is_copy`、`own_session_id`；视图 `canonical_turns`、`canonical_actions` | 7 个场景各一个测试（`resumed_session_copies_are_valid_under_the_original_in_either_order` 到 `turns_without_record_id_are_always_valid`），另有 `is_copy_rule` |
| 来源已不存在 | `mark_missing`；`ingest_root` 先检查根目录、遍历出错时跳过标记 | `deleted_source_is_kept_and_marked_then_cleared_when_it_returns`、`unreadable_root_fails_without_marking_anything`、`walk_errors_suppress_missing_marks` |
| 单个文件的失败不影响其他文件 | `record_failure`，每个文件一个事务 | `one_bad_file_does_not_affect_the_batch`、`read_failure_keeps_previous_content`、`locked_file_fails_alone_and_is_retried_after_unlock`（仅 Windows） |
| 入库前遮蔽密钥 | `store/mask.rs` 的 `mask_session`；`security::mask_text` | `secrets_never_reach_the_database_in_plain_text`（含 checkpoint 后的原始字节）、`sensitive_keys_are_replaced_whole_and_structure_stays_valid`、`fixtures_are_unchanged_by_masking` |
| 删除并重建库 | `rebuild` | `rebuild_reproduces_the_same_content`、`failed_rebuild_keeps_the_old_database`、`rebuild_drops_sessions_whose_source_is_gone`、`rebuild_while_database_is_open_keeps_it`（仅 Windows）、`rebuild_without_an_existing_database` |
| 采集的触发与并发 | `IngestState`、`IngestGuard`；`main.rs` 的 `start_startup_ingest`、三个命令 | `second_begin_while_running_is_busy`、`panic_while_running_releases_the_flag`、`finish_records_the_last_report`、`run_ingest_records_the_report_and_releases_the_flag` |
| 设置页的采集入口 | `src/pages/Settings.tsx` | `Settings.test.tsx` 的 7 个测试（立即采集、取消重建、采集中轮询等） |

### CRITICAL

无。

### WARNING

无。

### SUGGESTION

- 启动采集不阻塞窗口没有自动化测试（`src-tauri/src/main.rs` 的 `start_startup_ingest`）。按 D10，并发行为在 `IngestState` 上直接测，Tauri 一侧的接线靠 `npm run tauri dev` 的手动验证（任务 4.1 手动部分，用户确认通过）。不另补测试。
- `.viberigor/rules/project.md` 和 `scopes/tauri-backend.md` 写的 Rust 测试数是 189，4.1 加了端到端测试后是 190。阶段 5 回归时更新。

### 结论

没有 CRITICAL 问题，WARNING 0 个，SUGGESTION 2 个。这只是对照检查；验收的证据以下面的回归和 QA 为准。

## 回归验证

2026-12-12 在 `a7a1304` 之后的工作区（只有文档改动）上运行：

| 类别 | 命令 | 结果 | 与基线比较 |
|---|---|---|---|
| 静态检查（Rust） | `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets` | 主目标 7 个警告，测试目标 23 个 | 主目标与基线（9d4d1db）相同。测试目标的警告全在 `main.rs`（1984 行以前）和 `security.rs`，都不在 N2 改动的行上，`store/` 和 `trace/` 没有警告 |
| 静态检查（前端） | `npm run lint` | 无错误、无警告 | 与基线相同 |
| 单元与集成 | `cargo test --manifest-path src-tauri/Cargo.toml` | 190 通过，2 忽略（两个冒烟测试） | 基线 141 通过、1 忽略；新增 49 个，无失败 |
| 前端 | `npm test` | 4 个文件，26 通过 | 基线 19；新增设置页 7 个 |
| 类型检查与构建 | `npm run build` | 通过（之后还原 `tsconfig.tsbuildinfo`） | 与基线相同 |
| 兼容性回归 | 上面的全量测试，含 `main.rs` 原有 3 组测试、`security.rs`、`trace/` 的全部测试 | 全部通过 | 原有命令的契约没有改；`security::mask_secrets` 改为调用 `mask_text`，等价性由 `mask_text_matches_mask_secrets_with_and_without_key_rules` 覆盖 |
| 端到端 | `end_to_end_ingest_repeat_delete_and_rebuild`；任务 4.1 的窗口手动验证 | 通过；用户确认通过 | — |
| 性能与安全 | 冒烟运行（任务 3.4）；`npm audit`；依赖变化 | 477 个文件首次 59 秒、再次 8 秒，库 154 MiB；`npm audit` 0 个漏洞；N2 没有改 `Cargo.toml`、`Cargo.lock`、`package.json`、`package-lock.json` | 安全审查见下面的独立审查 |

- `cargo fmt --check` 不通过，但 CI 和项目规则都没有要求它，仓库原有的 `main.rs`、`security.rs`、`trace/` 也都不符合 rustfmt 排版；不算新增失败，不处理。
- 规则里的测试数随 4.1 从 189 改为 190（`project.md` 3 处、`scopes/tauri-backend.md` 1 处），用 `manifest.mjs record` 重新记录哈希。

| 类别 | 命令 | 结果 | 新增失败 | 历史遗留 |
|---|---|---|---|---|

## 审查

2026-12-12 独立审查：子 agent 只拿到 `9d4d1db..HEAD` 的代码范围、提案、规格变更、设计和项目规则，不读本文件和执行记录；只读仓库，可以在 scratchpad 复现，不读本机 AI 工具数据。结论：没有阻塞问题，1 个重要、4 个次要。逐条对照代码核实后处理如下（修复前每个新测试都先以断言失败）：

| 意见 | 来源 | 处理 |
|---|---|---|
| 重要：重建只看整次失败，有文件读不了时照样换库，这些会话从库里消失（审查方用独占锁复现） | 独立审查 | 已修复。`files_failed`、`walk_errors` 大于 0 时重建失败，原库不动；规格「删除并重建库」补写这一点，「重建失败」场景加上文件读不了；D12 同步。测试 `rebuild_with_an_unreadable_file_keeps_the_old_database`（仅 Windows） |
| 次要：采集循环中途库写入出错时跳过有效份重算，视图里出现重复 | 独立审查（只读推理） | 已修复。循环移到 `ingest_each`，无论成败都先重算再返回错误；D6 同步。测试 `database_error_midway_still_leaves_one_valid_copy`（用触发器在第三个文件注入写入错误） |
| 次要：换库在两次改名之间被中断时，原库只剩 `.bak`，下次重建开头会把它删掉；回滚改名失败仍报“已恢复” | 独立审查（只读推理） | 已修复。`restore_interrupted_swap` 在采集和重建开始前把 `.bak` 改回原名；回滚失败如实报错并说明位置；规格加场景「换库被中断」，D12 同步。测试 `interrupted_swap_is_restored_before_ingest`、`interrupted_swap_is_restored_before_rebuild`。回滚改名失败的文案没有测试（难以在测试里让改名先成功后失败） |
| 次要：两个应用实例同时运行时并发守卫不跨进程 | 独立审查（只读推理） | 未修复，见“未覆盖的范围”，待用户确认 |
| 次要：每次重算都改写整张 `turns`、`actions` 表，没有变化也产生大量 WAL（审查方用 Python sqlite3 模拟） | 独立审查 | 已修复。改为 `UPDATE … FROM` 只写值不同的行。测试 `recompute_without_changes_writes_no_rows`（临时触发器计数，修复前非 0）。修复后冒烟复跑：482 个文件，第一次 68.5 秒，第二次 9.2 秒（处理 3、跳过 479，处理的是运行期间仍在写的文件），没有变化的 479 个新增行 0，复制且有效 0，跨文件重复的身份 4344，库 156.0 MiB；第二次的耗时主要是重新解析，时间上看不出差别 |
| 次要：第一次查状态就失败时，设置页两个按钮永远不可用 | 独立审查（只读推理） | 已修复。出错时放开按钮。Vitest `查询状态失败时显示错误，按钮仍可用` |
| 次要：启动采集线程 panic 时只复位标记，不写入失败结果，设置页显示“还没有采集结果” | 独立审查（只读推理） | 未修复，见“未覆盖的范围”，待用户确认 |

修复后：`cargo test` 195 通过、2 忽略；`npm test` 27 通过；clippy 主目标 7 个、测试目标 23 个警告，与基线相同，`store/` 没有警告；lint、build 通过。

## QA

- 2026-12-12 用户在 `npm run tauri dev` 的窗口里手动验证设置页（启动时采集的结果、立即采集、删除并重建库的确认与取消），通过。第一次因 `devUrl` 解析到同端口的其他开发服务器而看到别的页面，修复后重做（见任务验证 4.1）。
- 没有用浏览器工具做自动化的界面验证；设置页的行为由 `Settings.test.tsx` 的 7 个 Vitest 测试覆盖。

## 验收条件

| 验收条件 | 证据（测试名、命令输出或可观察结果） | 结论 |
|---|---|---|
| 1 首次采集建库，WAL，版本可查 | `new_db_uses_wal_version_1_and_foreign_keys`、`identifier_matches_tauri_conf`、`default_db_dir_ends_with_identifier`；手动验证时应用在本地数据目录下建库并显示采集结果 | 满足 |
| 2 读回与解析结果一致 | `stored_sessions_read_back_equal_to_parser_output`（主会话、3 个子 agent、2 个降级 fixture 整体相等） | 满足 |
| 3 重复采集不新增 | `second_ingest_skips_unchanged_files`；端到端第二次全部跳过 | 满足 |
| 4 追加只重采这个文件 | `appended_file_is_reprocessed_without_duplicates` | 满足 |
| 5 续接复制只有一份有效、与顺序无关、有效份消失后接替 | `resumed_session_copies_are_valid_under_the_original_in_either_order`、`when_the_valid_copy_disappears_another_takes_over`，以及分叉、纯复制、同时开始的 4 个测试 | 满足 |
| 6 删除来源后仍可查并标记 | `deleted_source_is_kept_and_marked_then_cleared_when_it_returns`；端到端第三步 | 满足 |
| 7 单个失败隔离、降级入库、根目录读不了不标记 | `one_bad_file_does_not_affect_the_batch`、`locked_file_fails_alone_and_is_retried_after_unlock`、`failed_file_is_retried_and_flag_cleared`、`unreadable_root_fails_without_marking_anything`、`walk_errors_suppress_missing_marks` | 满足 |
| 8 库里无明文密钥，参数仍是 JSON | `secrets_never_reach_the_database_in_plain_text`（所有文本列和 checkpoint 后的库文件字节）、`sensitive_keys_are_replaced_whole_and_structure_stays_valid` | 满足 |
| 9 重建一致，失败时原库不变 | `rebuild_reproduces_the_same_content`、`failed_rebuild_keeps_the_old_database`、`rebuild_with_an_unreadable_file_keeps_the_old_database`、`rebuild_while_database_is_open_keeps_it`、`interrupted_swap_is_restored_before_rebuild` | 满足 |
| 10 不并发、中止后可再采 | `second_begin_while_running_is_busy`、`panic_while_running_releases_the_flag`、`run_ingest_records_the_report_and_releases_the_flag` | 满足（panic 后设置页看不到失败，见未覆盖的范围） |
| 11 设置页按钮、结果、确认；手动验证 | `Settings.test.tsx` 8 个测试；用户 2026-12-12 在 `npm run tauri dev` 窗口里验证通过 | 满足 |
| 12 真实数据冒烟 | 任务 3.4 与审查修复后各一次：没有变化的文件新增 0，记录数、重复身份数、库大小和耗时已记，临时库已删，只输出数字 | 满足 |
| 13 全量检查 | `cargo test` 195 通过、2 忽略（原有 141 个都在其中且通过）；clippy 主目标与基线同为 7 个，`store/` 无警告；lint、`npm test`（27）、build 通过；没有新增或升级依赖，`npm audit` 0 个漏洞 | 满足 |

## 未覆盖的范围

- 多实例：没有 single-instance，同时开两个应用时各自的 `IngestState` 不互斥，可能同时采集（遇到 `busy_timeout` 后整次失败，有效份会在下次重算）或在换库时互相干扰。处理要加 `tauri-plugin-single-instance` 或跨进程文件锁，属于新依赖，留给后续，待用户确认。
- 启动采集 panic：panic 后标记会复位，可以再次采集（规格「采集中途意外中止之后」满足），但设置页看不到这次失败。要在 `run_ingest` 外包 `catch_unwind` 写入失败结果；解析与入库代码里没有已知的 panic 路径，留给后续，待用户确认。
- 回滚改名失败时的错误文案没有自动化测试。
- `rebuild` 中主库改名成功、`-wal` 改名失败的回滚分支没有测试（阶段 4 已记）。
- 启动采集不阻塞窗口只有手动验证。

## 交付

变更说明（项目没有 CHANGELOG，写在这里）：

- 改了什么：应用启动时会在后台把 Claude Code 的会话记录采集到本机的库里，位置是 `%LOCALAPPDATA%\com.codetrail.app\trace.db`。来源工具清理掉的会话，库里仍保留一份；密钥在写库之前遮蔽。新增“设置”页，可以看最近一次采集的结果，手动“立即采集”，或者“删除并重建库”（先确认）。
- 对使用的影响：
  - 第一次启动会采集全部会话，本机约 1 分钟，期间界面照常可用。库的大小在百 MB 量级。
  - 之后每次启动只采集有变化的文件，通常几秒。
  - 现有的仪表盘、工具页不变，还没有读这个库。
- 升级时要注意：没有数据迁移。删除并重建库后，来源已被清理的会话不会再有。遮蔽是尽力而为，不是安全边界。开发时 `npm run tauri dev` 的窗口改为从 `http://127.0.0.1:1420` 加载。

| 步骤 | 状态 | 链接或说明 |
|---|---|---|
| 正式规格已同步 | 已完成 | 新建 `.viberigor/specs/trace-store/spec.md`（10 条需求、31 个场景），与规格变更一致 |
| 推送 | 已完成（2026-12-12，你同意） | 分支 `feat/local-trace-store`，推到提交 `ad32cc7` |
| PR | 已开（你开） | https://github.com/Jin-sjh/CodeTrail/pull/6 ，描述用 `pr-description.md` |
| CI | 通过 | PR #6（提交 `ad32cc7`，运行 https://github.com/Jin-sjh/CodeTrail/actions/runs/48988333042 ）与合并后 main 上的运行（提交 `2ee621f`，https://github.com/Jin-sjh/CodeTrail/actions/runs/48988348906 ）的 Windows、macOS、Ubuntu 全部 success。PR 是在 Windows、macOS 还没跑完时合并的，结果事后补查。公开接口只能看到各步骤成败，看不到测试输出 |
| 合并 | 已完成（你合并） | 2026-12-12 14:56 UTC 合并进 `main`，合并提交 `2ee621f` |
| 发布 | 不适用 | 本项目没有发布流程 |
| 发布后验证 | 不适用 | 同上 |

本任务记下的范围外问题：I-006（多实例下采集互斥不跨进程）、I-007（启动采集意外中止时设置页看不到失败），用户 2026-12-12 决定留到后续，状态“待提交”。

| 步骤 | 状态 | 链接或说明 |
|---|---|---|
| 范围外问题 | 全部暂缓（2026-12-12，你决定） | I-002、I-003、I-005、I-006、I-007 保持“待提交”，留到下一个任务的阶段 6 再问；其中 I-006、I-007 本任务新记 |
