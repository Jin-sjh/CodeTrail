# Verification

## 任务验证

| 任务 | 状态 | 证据 |
|---|---|---|
| 1.1 `store::path` 的规则与测试 | 完成 | `cargo test … store::path`：18 通过；先红后绿（实现前 18 个全部失败）；改坏复核：去掉盘符大写、去掉小写折叠、去掉 `..` 弹出，各自让对应测试失败，恢复后与改前逐字节相同 |
| 1.2 CP1 复核 | 完成 | 见下 |
| 2.3 写入时规范化 | 完成 | `cargo test … store::ingest::canonical_write`：2 通过（两种写法的会话同键、显示为各自规范形式；触达同文件两种写法同键）；改坏复核：去掉会话键、把触达键置空，各自有测试失败；原有的“读回与解析结果一致”测试改为比较规范化后的解析结果（见下）；全量库 401 通过 |
| 2.4 授权按键 | 完成 | `cargo test … store::grants`：新增 5 个键测试（Windows 两种写法授权与撤销互通；两种写法列表只有一行、会话数与最近活动合并；仅由手动指定得到的项目可授权；空路径拒绝；未知项目拒绝）。原有测试中“尾部分隔符是另一项目”的期望改为“同一项目”（词法规范化）。改坏复核：撤销改回按原始路径匹配，Windows 写法测试失败。全量库 406 通过，clippy 基线不变（非测试 7、全部 23） |
| 2.5 检索与读取的授权条件改键 | 完成 | `cargo test … store::access::key_tests`：4 个新测试（同项目任一写法授权后可见；未授权经任一写法不可见；列表会话数按键合并；结构化查询的项目与文件过滤按键）。改坏复核：`AUTHORIZED_ONLY` 改回按显示路径的原条件，`a_grant_under_one_spelling…` 失败。原有测试的期望按设计 D1 更新：首尾空白、尾部分隔符、反斜杠、`./` 规范化后是同一项目或文件，只有大小写仍不同；MCP 的说明文字“原样精确匹配”改为“规范化后精确匹配”。冒烟测试的授权 SQL 改按键。全量库 410 通过，clippy 基线不变（非测试 7、全部 23） |
| 3.4 MCP 参数规范化与版本 3 的只读打开 | 完成 | `cargo test --lib project_and_file_arguments_match_by_key` 与 `a_version_3_database_is_refused_without_being_changed`（MCP 工具层）：项目参数的三种写法、文件参数的两种写法经 `project_activity`、`file_history` 得到同一批；版本 3 的库返回含“版本”“升级”的错误，不含库路径，库文件字节不变。改坏复核：文件参数用原始字符串（不规范化）、去掉版本检查，各有对应测试失败。`store::access` 中既有的 `UnsupportedVersion` 测试仍在。全量：库 426 通过 / 3 忽略，主程序 41，`mcp_panic` 2，`mcp_pipe` 12，0 失败；clippy 基线不变（非测试 7、全部 23）。**与设计 D7 的偏离**：`read_session` 的 `source_path` 不做规范化比较。它是工具上一条结果原样返回的来源文件路径（与库里的 `sessions.source_path` 字节相同），规范化后会与库里的值不一致，把正常的翻页与读取打断；它不是用户手写的项目或文件路径。这一点请用户确认是否接受 |
| 3.3 三种串联查询 | 完成 | `cargo test --lib store::access`：53 通过。新增 3 个测试：`project_sessions_lists_every_spelling_newest_first`（两种写法的会话都在、按开始时间从新到旧、别的项目不在、未授权报 `NotAuthorized`）、`file_trail_is_across_projects_but_only_authorized`（跨项目、只含授权项目、两种写法同一批、授权后多出一条）、`project_activity_between_is_bounded_by_time_and_project`（半开区间、只含动作、别的项目不计、未授权报错）。改坏复核：去掉授权条件，`file_trail_…` 与既有的 `file_history_query_has_its_own_authorization_condition` 失败。实现说明：`file_history` 与 `file_trail` 共用一个查询构造（`touch_rows`），前者带项目条件、后者不带；`project_activity_between` 复用结构化查询，限定为动作。MCP 工具暂未调用这三个函数，接入留给 3.4 之后的复核。全量库 424 通过，clippy 基线不变（非测试 7、全部 23） |
| 3.2 指定命令与重建互斥 | 完成 | `cargo test --bin code-trail assignment_command_tests`：2 通过（指定、清除、无法规范化的目标报错且不改动、空目标清除；命令在换库锁被占着时等待，放锁后才执行）。`cargo test --lib store::ingest::key_rebuild_tests`：新增 `rebuild_keeps_manual_assignments_with_recomputed_keys`（指定保留，键按新规则重算为 `c:/target`）。改坏复核：命令不取锁，等待测试失败；重建不复制指定，重建测试失败。注意：设计 D4 写的是“先 recover_swap，再取锁”，实现沿用 N6 的 `with_trace_db`：先取锁，锁内恢复并打开库，恢复也必须在锁内；与设计的差别只是顺序，没有改变互斥的效果。全量库 421 通过、主程序 41 通过，clippy 基线不变（非测试 7、全部 23） |
| 3.1 手动指定 | 完成 | `cargo test … store::assign`：6 个测试（指定后视图按指定的键、解析器路径不变；清除后回到解析器的值；无解析器值的会话可指定、清除后回到未归属；空白或 `.` 目标返回 `InvalidProject` 且不留记录；再次指定覆盖为一条；重新采集重写会话行后指定仍生效）。改坏复核：视图忽略指定，4 个测试失败。注意：函数与测试同一步写入，没有先看到测试失败。新模块 `store/assign.rs` |
| 2.6 重建的复制与对账按键 | 完成 | `cargo test … store::ingest::key_rebuild_tests`：4 个新测试（重建前后授权键集合相同；源文件换了写法、键不变，授权保留且仍可按新写法查到；对账只比键，显示路径不同仍保留，备份里没有的键删除；第 3 版的库重建，授权按迁移的同一规则得到键）。发现并修复一个真实缺陷：`write_grants` 把显示路径写进键列，每次重建都会把键改成显示值。改坏复核：对账按显示比较（两处）、写入时键列用显示值，各有测试失败。注意：第 3 版测试与修复同一步写入，没有先看到它失败。全量库 414 通过，clippy 基线不变（非测试 7、全部 23） |
| 2.2 版本 3 到 4 的迁移（路径、键、授权合并） | 完成 | `cargo test … store::schema::v4_data_tests`：5 通过（路径重写、触达重写、授权合并取最早、空白路径、注入失败整体回滚后可再次迁移）；改坏复核：去掉授权合并、授权取最晚、去掉触达重写、去掉回滚注入点，各自有对应测试失败（第一次的“去掉触达重写”变异因编译错误未算数，已重做）；全量库 399 通过 |
| 2.1 新库的结构（版本 4） | 完成 | `cargo test … store::schema::v4_tests`：7 通过；改坏复核：去掉 `idx_sessions_project_key`（2 个测试失败）、视图忽略手动指定（1 个失败）；全量库 394 通过 |

### 2.1 的实现注意

- 结构在 `SCHEMA_V4` 里用 `ALTER TABLE ADD COLUMN` 加列，新库与迁移出的库走同一段 SQL，结构相同（已由既有的“迁移出的库与新建的库结构相同”测试覆盖）。
- `project_access` 在 `SCHEMA_V4` 里重建为按键（`project_key`）主键。**2.1 的迁移只做结构，`project_key` 暂时等于原始的 `project_path`**；按规范化重算键与合并授权在任务 2.2。在 2.2 完成之前，库不能用于发布。
- 为让现有代码路径继续工作，所有直接插入 `project_access` 的地方改为同时写 `project_key` 与 `project_path`（值相同，占位）；2.4 起授权逻辑改为按键。
- 内容快照只比较原有列（`project_key`、`path_key` 不计入），否则迁移前后的内容比较会因新增列而失败；内容是否改变仍由原有列判断。
- 降级：`DOWNGRADE_V4_TO_V3`，测试 `downgrade_v4_to_v3_removes_the_new_structure` 覆盖。
- 2.3 的读回测试：库里存的是规范形式，所以“读回与解析结果一致”的比较改为比较 `as_stored(解析结果)`（解析结果的项目路径和触达路径按同一规则改写）。这是有意的变化：比较的是“库里应有的样子”，不再是原始解析结果。
- 2.5 的决定：命中结果里的项目路径仍取会话自己的规范显示值（`sessions.project_path`），不取视图的有效值；手动指定之后的显示由 3.3 的查询处理。
- 测试辅助 `downgrade_to_v1` 和若干直接降级的测试先执行 `DOWNGRADE_V4_TO_V3`，再执行原来的降级。

### 1.1 的实现注意

- clippy 初版在 `path.rs` 报两处 `stripping a prefix manually`，改为 `strip_prefix` 后清零（非测试 7 / 23 与基线相同）。

### CP1 复核

- 全量 `cargo test --manifest-path src-tauri/Cargo.toml`：库 387 通过 / 3 忽略（基线 369，新增 18），主程序 39，`mcp_panic` 2，`mcp_pipe` 12，0 失败。
- `npm test`：27 通过（与基线一致）。
- clippy（统计方式与 N7 相同：排除汇总行）：非测试目标 7 条、全部目标 23 条，与 N7 基线 7 / 23 相同。

### CP2 复核（任务 2.1–2.6）

- 全量 `cargo test --manifest-path src-tauri/Cargo.toml`：库 414 通过 / 3 忽略，主程序 39，`mcp_panic` 2，`mcp_pipe` 12，0 失败。
- 迁移前后对照：没有单独的夹具库文件，由既有测试覆盖——`store::schema::v4_data_tests`（路径与键重写、触达重写、授权合并取最早、失败整体回滚）和“迁移出的库与新建的库结构相同”“迁移保留内容与授权”（内容快照排除键列）。版本、授权数、会话数、动作数在这些测试里不变，路径按规范化重写。
- 键的行为端到端：写入、授权、检索、重建各有键测试（2.3–2.6）；改坏复核在各任务的记录里。
- `npm test` 未在本检查点重跑（本阶段没有改动前端）。
- clippy（排除汇总行）：非测试目标 7 条、全部目标 23 条，与基线相同。

### CP3 复核（任务 3.1–3.4）与 3.5 文档

- 全量 `cargo test --manifest-path src-tauri/Cargo.toml`：库 426 通过 / 3 忽略，主程序 41，`mcp_panic` 2，`mcp_pipe` 12，0 失败。
- `cargo clippy --all-targets`：非测试 7、全部 23，与基线相同。
- `npm test`：27 通过；`npm run lint`：退出码 0；`npm run build`：通过（构建后已恢复 `tsconfig.tsbuildinfo`）。
- 文档：`docs/mcp-setup.md`（`file_history` 的匹配规则）、`architecture.md`（新增 `assign_session_project`）、`domain-model.md`（项目路径、项目授权、手动指定、文件历史）已更新。
- 规则草稿：`rule-draft-tauri-backend.md`，未写入 `.viberigor/rules/`，等待用户审阅。
- 真实会话冒烟（`CODETRAIL_SMOKE=1`）：**未运行**，需要用户同意（按项目规则，只输出数字）。
- 与提案验收条件的逐条对照：在阶段 5 的独立安全审查里做。审查范围：键的规则（`store/path.rs`）、授权与对账（`grants.rs`、`ingest.rs`）、查询的授权条件（`access.rs` 的 `AUTHORIZED_ONLY`、`touch_rows`、`project_sessions`）、手动指定命令的锁（`main.rs`）、迁移（`schema.rs`）。

### 冒烟运行的数字（2026-12-15，release 构建）

命令：`CODETRAIL_SMOKE=1 cargo test --release --manifest-path src-tauri/Cargo.toml --lib smoke -- --ignored --nocapture`，运行 `trace::claude_code::tests::smoke_real_sessions`、`store::ingest::tests::smoke_ingest_real_sessions`、`store::search::tests::smoke_search_real_sessions`，共 3 个，全部通过，耗时 244 s。只输出数字；临时库运行结束后删除。

本机约 1036 个会话文件（主会话 168，子 agent 868，其中带元信息 535）。

| 项目 | 结果 |
|---|---|
| 首次采集（1036 个文件） | 90.5 s；失败 0；写入轮次 6646、动作 85219；遮蔽 9198 处 |
| 没有变化的再采集 | 5.0 s；跳过 1036，处理 0 |
| 一个文件变化后的增量采集 | 3.2 s；处理 1 个文件，单元增量 1 |
| 重采单元最多的文件（3876 个单元） | 3.3 s；新建 0 个单元 |
| 全部文件重采 | 33.1 s；单元 41032 → 41032，新建 4，库 685.1 MiB |
| 迁移（第 1 版 379.6 MiB → 第 4 版 684.4 MiB） | 39.3 s，WAL 峰值 64.0 MiB；检索单元 41031，全部有规范键 |
| `optimize` | 10.4 s；库 685.9 MiB，没有收益 |
| 长词查询第一页（迁移后 / optimize 后，ms） | `error` 146 / 162；`function` 66 / 68；`.rs` 47 / 46；`src/` 107 / 104；`cargo test` 29 / 28 |
| 短词查询第一页（迁移后 / optimize 后，ms） | `错误 信息` 762 / 760；`报错` 685 / 683；`密钥` 690 / 690；`fn` 676 / 679 |
| 授权项目 49 个：不带授权 / 带授权第一页（ms） | `error` 148 / 143；`function` 69 / 62；`.rs` 45 / 43；`src/` 110 / 100；`cargo test` 29 / 23；`错误 信息` 765 / 796；`报错` 689 / 690；`密钥` 686 / 692；`fn` 685 / 681 |
| 只读列表（不带授权 / 带授权，ms） | 250 / 275 |
| 完整性检查 | `integrity ok` |

说明：短词（少于 3 个字）走 LIKE 普通匹配，是本次最慢的路径，约 0.7 s；长词约 30–160 ms。授权过滤对耗时的影响很小。

## 规格一致性

本节由 vr-spec-verify 写入（只读检查，未运行测试；测试结果见上文各节）。

| Dimension    | Status |
|--------------|--------|
| Completeness | 14/14 tasks; 13 requirements (ADDED/MODIFIED across 5 deltas: path-normalization 4, mcp-server 1, project-access 4, trace-store 3, trace-search 1); 0 REMOVED, 0 RENAMED |
| Correctness  | 13/13 requirements mapped to code; scenario coverage: 1 scenario without a test, 2 without an explicit test, see WARNING/SUGGESTION |
| Coherence    | Issues: 2 design decisions not followed as written (D4, D7), both already recorded as deviations |

### CRITICAL

无。

### WARNING

1. **已处理：符号链接指向同一目录（path-normalization）** — 补了 `store/path.rs` 的 `symlinks_are_not_resolved`：临时目录里的符号链接与真实目录得到两个键。本机不允许创建符号链接（已用 PowerShell 探测），该测试在这里提前返回、没有实际断言；它在允许符号链接的 Unix CI 上生效。
2. **部分覆盖：迁移被中断（trace-store）** — `store/schema.rs:1206` 的 `a_failed_migration_rolls_back_every_step_and_leaves_version_3` 已断言回滚，并在失败后再次打开、断言版本为 4（即“下一次打开重新执行”）。仍未断言：重试后授权是否保留。剩余缺口记为 SUGGESTION。
3. **已处理：D7 与代码不一致** — 已修订 `design.md` 的 D7，改为 `read_session` 的 `source_path` 原样比较，原因见上文 3.4 的记录。
4. **已处理：D4 与代码不一致** — 已修订 `design.md` 的 D4 为“先取锁，锁内恢复”，与 `main.rs:2101` 经 `with_trace_db` 的实现一致。

### SUGGESTION

- **没有项目路径的会话迁移后键为空（trace-store）**：`store/schema.rs` 的迁移有这个行为，但没有直接断言它的测试。建议补一个第 3 版库的用例。
- **显示路径取最早入库的写法（path-normalization）**：实现在 `store/grants.rs:75-78`（按 `MIN(session_id)`），没有测试直接断言。建议补一个两种写法的用例。

### Assessment

No critical issues. The 4 warnings are handled above: 2 design revisions made, 1 test added (not exercised on this machine), 1 partially covered (remaining gap is a SUGGESTION). The checks read code and artifacts only; the test suite is run separately in the verification section above.

## 阶段 5 独立安全审查（N5，代码阅读为主）

审查范围：提交 fe445c5..24d92af。由独立的审查代理按只读方式审阅，结论逐条核对代码后处理。

| 编号 | 严重度 | 结论 | 处理 |
|---|---|---|---|
| 1 | 重要 | 手动指定到已授权项目后，`file_history`、`read_session`、`search` 输出的项目路径仍是会话的解析路径（可能是未授权项目），把它带了出来 | **已修**：三处输出改为视图 `session_projects` 的有效路径。回归测试 `a_reassigned_session_does_not_leak_its_parsed_project`；改回原 SQL 时失败 |
| 2 | 重要 | Unix 绝对路径里的反斜杠被当成分隔符，`/x/a\b` 与 `/x/a/b` 得到同一个键 | **已修**：Unix 绝对路径（单个 `/` 开头）不做反斜杠替换；Windows 写法（盘符、UNC、相对）不变。回归测试 `backslashes_in_unix_absolute_paths_are_part_of_the_name` |
| 2b | 重要（用户决定：Windows only） | 首尾空白被去掉，所以 Unix 上 `/p/alpha ` 与 `/p/alpha` 得到同一个键，但它们是两个不同的路径 | **已修**：只对 Windows 形式（盘符、UNC）去掉首尾空白；Unix 与相对路径保留。测试 `surrounding_whitespace_is_trimmed_for_windows_paths_only`（改回全部去空白则失败）；访问层三处期望随之更新（`allowed_means_same_key_only`、`file_history_matches_the_normalized_key_exactly`、`path_variants_of_an_authorized_project_are_the_same_project_unless_case_differs`）。设计 D1 已改写 |
| 3 | 重要 | `recover_swap` 在取换库锁之前执行，并发的恢复与管理命令会交错，可能让备份被删后读到空授权 | **已修**：恢复移到取得换库锁之后，版本检查也移到恢复之后；被拒绝的重建会删除临时库。回归测试 `recovery_waits_for_the_swap_lock`；恢复移回锁前时失败 |
| 4 | 低 | `\\?\C:\...` 前缀得到 UNC 键，与 `c:/...` 不同 | **未改**：结果是关闭（一个项目两个键），不泄露。记录在案 |
| 5 | 低 | Unix 相对路径里 `a:b` 被当成盘符 `A:` 的形式（只在 Unix 上、只在相对路径、目录名含冒号时） | **未改**：记录在案，待用户决定是否限定盘符必须是绝对形式 |
| 6 | 低 | 全空白的旧授权行迁移后保留为不可匹配的键（无害残留） | **未改**：记录在案 |

审查确认无问题的区域：SQL 拼接只插入常量和整数，用户输入全部绑定；MCP 可达的 SQL 都带授权条件；迁移整体在一个事务里并可回滚，合并保留最早的授予时间；对账只删不增；`canonical` 对已记录的输入幂等。

修复后：库 429 通过 / 3 忽略，主程序 41，`mcp_panic` 2，`mcp_pipe` 12，0 失败；clippy 基线不变（非测试 7、全部 23）。三个回归测试都经过“改回原代码则失败”的核对。

## 规则的已知限制（CP1 确认范围）

- 符号链接不解析：指向同一目录的两个路径是两个项目。
- 键的大小写折叠按路径形式（盘符或 UNC），不按平台：Unix 上以 `C:` 开头的路径也会被折叠（不常见，记录在案）。
- 相对路径保持相对，不与绝对路径合并；`.` 与纯相对路径被解析为空时得到“没有路径”。
- 规则只看字符串，不访问文件系统，所以已删除的路径与存在的路径得到同样的结果。

## 交付

- PR #12（`feat/n5-path-normalization` → `docs/n7-archive`）：已合并，合并提交 `e0d329a`。CI：运行 49449072861（提交 `770b114`），三个平台全部通过。
- PR #13（`feat/n5-path-normalization-main` → `main`）：已合并，合并提交 `3637617`，包含 N5 的 23 个提交（不含合并提交）。CI：运行 49452276275（提交 `912a4b1`），三个平台全部通过。PR 描述为 9 节模板。
- 应用无法把这两个 PR 绑定到本会话，因此 CI 是通过 GitHub API 跟踪的。
- 变更说明（用户可见）：数据库升级到第 4 版（原地迁移，失败回滚）；路径按规范形式比较，Windows 路径大小写不敏感、Unix 路径敏感；新增手动指定会话项目；新增三种串联查询；MCP 路径参数按规范化规则匹配。旧版本程序打开第 4 版的库会拒绝写入。
- 范围外问题：I-002、I-003、I-005、I-006、I-007 未处理，记在问题清单中。
- 真实会话冒烟测试（`CODETRAIL_SMOKE=1`）：未运行，需用户另行同意。
- 符号链接测试（`symlinks_are_not_resolved`）：本机不允许创建符号链接，在本机提前返回；在 Unix CI 上生效。
