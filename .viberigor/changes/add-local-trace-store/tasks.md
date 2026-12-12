# Tasks

检查点（L3）：CP1 = 1.x，CP2 = 2.x，CP3 = 3.x 加 4.x。每个检查点完成后停下，等用户确认再继续，并各留一个提交作为恢复点。

通用约定：
- Rust 测试命令都带 `--manifest-path src-tauri/Cargo.toml`，下面简写为 `cargo test …`。
- 库一律建在 `std::env::temp_dir()` 下的唯一子目录里，测试结束删除，与现有测试的写法一致。
- 新的 fixture 手写、虚构，放在 `src-tauri/tests/fixtures/claude_code/store/`。含密钥的数据只在测试运行时生成（D9），不进仓库。
- 每个改变行为的任务都先写会失败的测试，再实现；关键判断在 CP 结束前做改坏复核（把判断改成恒真或恒假，确认对应测试失败，再恢复）。
- 含反斜杠的字面量只用编辑工具写；多处文档改动用带“恰好匹配一次”断言的脚本（项目规则）。

## 1. 库与基础采集（CP1）

- [x] 1.1 记录回归起点，拆出可复用的遮蔽函数
  - Files: `src-tauri/src/security.rs`、`.viberigor/changes/add-local-trace-store/verification.md`（按模板新建）
  - Steps:
    - 改动前运行 `cargo clippy …` 和 `cargo test …`，把警告数和测试数记进 `verification.md` 作为基线。
    - 先写测试：`mask_text(content, true)` 与 `mask_secrets(content, Path::new("x.env"))` 结果相同，`mask_text(content, false)` 与 `mask_secrets(content, Path::new("x.rs"))` 结果相同，覆盖按键名、形态、URL 密码、私钥块、YAML 块标量几类输入。
    - 新增 `pub fn mask_text(content: &str, key_rules: bool) -> (String, usize)`，把 `mask_secrets` 的主体移进去，`mask_secrets` 改为调用 `mask_text(content, is_config_file(path))`。
    - `is_sensitive_key` 改为 `pub(crate)`。
  - Verify: `cargo test … security` 全部通过，包括原有的路径范围、遮蔽和审查回归测试；新增的等价测试通过。
  - Depends on: 无

- [x] 1.2 建库：路径、打开方式、版本、表、索引与视图
  - Files: `src-tauri/src/main.rs`（只加 `mod store;`）、`src-tauri/src/store/mod.rs`、`src-tauri/src/store/schema.rs`（新增）
  - Steps:
    - 先写会失败的测试。
    - `store/mod.rs`：常量 `IDENTIFIER = "com.codetrail.app"`、`DB_FILE_NAME = "trace.db"`；`default_db_dir()` 用 `dirs::data_local_dir()` 拼 identifier（D2）。
    - `schema.rs`：`open(path) -> Result<Connection, StoreError>`，按 D3 先读 `user_version`（大于 1 时关闭并返回“库的版本比应用新”，不改文件），再设 WAL、`foreign_keys`、`synchronous`、`busy_timeout`、`journal_size_limit`；版本为 0 时按 D4 建表、索引和视图 `canonical_turns`、`canonical_actions`，写入版本 1。
    - 模块暂时只被测试调用，加 `#[cfg_attr(not(test), allow(dead_code))]`，注明“3.2 接入后移除”。
  - Verify: `cargo test … store::schema` 通过，覆盖：
    - 「首次采集建库」：新库的 `journal_mode` 是 `wal`，`user_version` 是 1，`foreign_keys` 是 1；
    - 再次打开已有的库不报错、不重复建表；
    - 「库的版本比应用新」：`user_version` 为 2 的库打开失败，错误是“库的版本比应用新”，之后读到的 `user_version` 仍是 2，`journal_mode` 没有被改动；
    - 用 `pragma_foreign_key_list` 和 `pragma_index_list` 检查：每个外键子列都有以它开头的索引；
    - 两个视图存在；
    - `IDENTIFIER` 等于 `src-tauri/tauri.conf.json` 里的 `identifier`。
  - Depends on: 无

- [x] 1.3 写入一个会话并读回
  - Files: `src-tauri/src/store/ingest.rs`（新增）、`src-tauri/src/store/mod.rs`
  - Steps:
    - 先写会失败的测试。
    - `write_session(tx, file_id, &TraceSession)`：按 D4 写入会话、轮次、动作、文件触达，枚举存 snake_case 字符串，JSON 列存序列化文本，`is_copy` 按 D6 的规则计算，`is_canonical` 先写 1（2.1 再改为重算）。
    - 测试用的读回函数：按来源路径把会话树读出来，转成与解析器输出可比较的结构（不含库内主键）。
  - Verify: `cargo test … store::ingest` 通过：
    - 「读回与解析结果一致」：主会话 fixture 和三个子 agent fixture 写入后读回，与 `parse_session_file` 的输出逐字段相等，包括来源路径和行号、`Option` 为空的字段、父链接、诊断；
    - 降级 fixture（空文件、无法识别）读回后状态和原因一致；
    - 同一主会话里 `origin_session_id` 不等于文件名的轮次（fixture 第 30 行开始的那一轮）`is_copy = 1`，子 agent 的轮次 `is_copy = 0`。
  - Depends on: 1.2

- [x] 1.4 按文件增量采集
  - Files: `src-tauri/src/store/ingest.rs`、`src-tauri/src/store/mod.rs`
  - Steps:
    - 先写会失败的测试。
    - `ingest_files(db_path, files: &[SessionFile], now_ms) -> IngestReport`：每个文件先 `stat`，按 D5 比较指纹 `(size, mtime_ms, parser_name, parser_version, mask_version)`，上次失败的文件不跳过；需要处理的文件在一个事务里删掉原来的会话再写入，成功后更新指纹和状态。
    - 读文件失败：不动库里原有的内容，`status = failed`、写 `error`，不更新指纹，继续下一个文件（D8）。
    - `IngestReport` 按 D10 的字段先实现文件数、处理、跳过、失败、写入的轮次和动作数。
    - 每次调用打开自己的连接，结束时关闭（D3）。
  - Verify: `cargo test … store::ingest` 通过，覆盖规格场景：
    - 「重复采集」：同一批文件采两次，第二次处理数为 0、跳过数等于文件数，各表行数不变；
    - 「文件追加了内容」：复制主会话 fixture 进临时目录、采集、追加一轮后再采，只有它被处理，新的一轮出现，原有的轮次数不变、不重复；
    - 「解析器版本变化」：把库里记录的 `parser_version` 改小后再采，这个文件被处理；
    - 「上次失败的文件」：先用一个名为 `x.jsonl` 的目录让读取失败，库里记下失败；换成正常文件、并把修改时间调回与失败时相同的值后再采，它被处理，失败标记清除；
    - 读取失败时，库里这个文件原来的会话仍在。
  - Depends on: 1.3

## 2. 有效份、清理、失败、遮蔽与重建（CP2）

- [x] 2.1 跨文件有效份的重算
  - Files: `src-tauri/src/store/ingest.rs`、`src-tauri/src/store/schema.rs`、`src-tauri/tests/fixtures/claude_code/store/`（新增虚构 fixture）
  - Steps:
    - 写 fixture：
      - 原会话 A；
      - 续接会话 B，复制 A 的前两轮（带 A 的会话标识）后再有自己的一轮；
      - 分叉会话 C，复制 A 的第一轮但改写成 C 的会话标识，开始时间晚于 A；
      - 分叉会话 E，复制 A 的第一轮（带 A 的时间）并改写成 E 的会话标识，与 A 同时开始，文件名排在 A 前面；测试里把 E 的文件创建得比 A 晚。
      - 纯复制文件 D，内容全部来自 A。
    - 先写会失败的测试。
    - `source_files` 加 `created_ms` 列（库仍是第 1 版，尚未发布），采集时写入 `Metadata::created()`，取不到时为空。
    - `recompute_canonical(tx)`：按 D6 的排序，用窗口函数对 `turns` 按 `(source, record_id)`、对 `actions` 按 `(source, call_id)` 重算 `is_canonical`；`record_id` 为空的轮次总是 1。每次 `ingest_files` 写完所有文件后在同一事务里调用。
  - Verify: `cargo test … store::ingest` 通过，覆盖规格场景：
    - 「续接会话复制了原会话的历史」：A、B 按两种顺序各采一次（用两份库），`canonical_turns`、`canonical_actions` 的内容相同，复制的两轮有效的那份在 A 下；
    - 「原会话后来才出现」：先只采 B，复制的两轮在 B 下有效且 `is_copy = 1`；再加入 A 后重采，改为在 A 下有效；
    - 「分叉改写了会话标识」：A、C 都采后，那一轮在 A 下有效；
    - 「分叉与原会话同时开始」：A、E 都采后，那一轮在 A 下有效；改坏复核去掉创建时间这一条后它失败；
    - 「有效的那份消失」：把 A 改写成不含第一轮后重采，B 下的那份变为有效，`canonical_turns` 里仍有这一轮；
    - 「文件只含复制来的内容」：D 的轮次和动作都不是有效的那份；
    - 「没有记录标识的轮次」：隐式轮次总是有效。
    - 改坏复核：把排序的第一条（不是复制来的优先）去掉，确认“原会话后来才出现”的测试失败。
  - Depends on: 1.4

- [x] 2.2 发现文件与来源已不存在
  - Files: `src-tauri/src/trace/claude_code.rs`、`src-tauri/src/store/ingest.rs`、`src-tauri/src/store/mod.rs`
  - Steps:
    - 先写会失败的测试。
    - `claude_code.rs` 新增 `discover_session_files_with_errors(root) -> (Vec<SessionFile>, u32)`，返回遍历出错数；原来的 `discover_session_files` 改为调用它并丢弃出错数，行为不变。
    - `ingest_root(db_path, root, now_ms) -> IngestReport`：先检查根目录存在且可读，否则整次失败、库不变；发现文件后调用 `ingest_files`；遍历出错数为 0 时，把本次没列出的已知文件标 `missing = 1`；重新出现的文件按变化文件处理并清除标记（D7）。
    - 报告加上“新标记为不存在”和遍历出错数。
  - Verify: `cargo test … store` 通过，覆盖规格场景：
    - 「来源文件被删除」：采集后删掉一个文件再采，它的会话和内容仍可读到，`missing = 1`，仍参与有效份的重算；
    - 「来源文件重新出现」：放回后再采，被处理且 `missing = 0`；
    - 「会话根目录读不了」：根目录不存在时整次失败，原因写明，库里没有任何文件被标为不存在；
    - 遍历出错数大于 0 时不做不存在标记（直接用构造的出错数调用标记函数验证）；
    - `trace::claude_code` 原有的发现测试全部通过。
  - Depends on: 2.1

- [x] 2.3 单个文件的失败不影响其他文件
  - Files: `src-tauri/src/store/ingest.rs`
  - Steps:
    - 先写会失败的测试（1.4 已实现读失败的处理，这里补批量与降级的组合）。
    - 降级结果照常写入，`status_kind`、`status_reason` 保留，`source_files.status = metadata_only`。
  - Verify: `cargo test … store::ingest` 通过，覆盖规格场景「一个文件读不了」「一个文件整体无法识别」：一批文件里有一个读不了、一个无法识别、两个正常，正常的两个完整入库，读不了的记下原因、原有内容不变，无法识别的以仅元信息入库并带原因。
  - Depends on: 2.2

- [x] 2.4 入库遮蔽
  - Files: `src-tauri/src/store/mask.rs`（新增）、`src-tauri/src/store/ingest.rs`
  - Steps:
    - 先写会失败的测试。测试数据在运行时拼出虚构密钥（形态规则能识别的令牌、`XXX_TOKEN=` 形式的键值、参数里敏感键名的字段、URL 里的密码），写进临时目录的会话文件，不提交进仓库。
    - `MASK_VERSION = 1`；`mask_session(&mut TraceSession) -> u32` 按 D9 遮蔽标题、用户与助手文本、动作输出和参数：参数逐个遮蔽 JSON 字符串值，键名是敏感键名的整个值换成遮蔽标记；有文件触达的动作按目标文件 `is_config_file` 决定是否启用按键名遮蔽，其余文本一律启用。
    - `ingest_files` 在写入前调用它，遮蔽处数计入报告，`mask_version` 写进指纹。
  - Verify: `cargo test … store` 通过，覆盖规格场景：
    - 「各处的密钥都被遮蔽」：遍历 `sqlite_master` 里每张表、`pragma_table_info` 里每个 TEXT 列，都找不到任何虚构密钥；`wal_checkpoint(TRUNCATE)` 之后在库文件和 `-wal` 文件的原始字节里也找不到；报告的遮蔽处数大于 0；
    - 「参数里的敏感键名」：入库后该字段的值是遮蔽标记，`input` 列能用 `serde_json` 解析；
    - 读 `.env` 的输出启用按键名遮蔽，读 `.ts` 的输出不启用（与工具页一致）；
    - 1.3 的读回比较在启用遮蔽后仍然通过（fixture 里没有会被遮蔽的内容，遮蔽处数为 0）；
    - 改坏复核：让 `mask_session` 跳过动作输出，确认“各处的密钥都被遮蔽”失败。
  - Depends on: 2.3

- [x] 2.5 删除并重建
  - Files: `src-tauri/src/store/ingest.rs`、`src-tauri/src/store/mod.rs`
  - Steps:
    - 先写会失败的测试。
    - `rebuild(db_path, root, now_ms) -> Result<IngestReport, StoreError>`：库的版本更新时拒绝；删掉残留的 `trace.db.rebuild` 后完整采集进它；成功后把现库三个文件改名为 `.bak`、临时库改名为 `trace.db`、删掉备份；任何一步失败都删临时库、保留或恢复原库并返回错误（D12）。只操作这几个固定名字。
  - Verify: `cargo test … store` 通过，覆盖规格场景：
    - 「重建后内容一致」：按来源路径、行号、记录标识和字段值比较重建前后的四张内容表，相同；
    - 「重建失败」：根目录不存在时重建返回错误，原库的文件和内容不变，目录里没有残留的 `.rebuild`、`.bak`；
    - 「来源已清理的历史」：标为不存在的会话在重建后不再出现；
    - 版本更新的库拒绝重建，库不变。
  - Depends on: 2.4

## 3. 触发、界面与收尾（CP3）

- [x] 3.1 采集状态与并发守卫
  - Files: `src-tauri/src/store/mod.rs`
  - Steps:
    - 先写会失败的测试。
    - `IngestState`：`try_begin() -> Result<IngestGuard, Busy>`，守卫在 `Drop` 时复位标记；`finish(report)` 记下最近一次结果；`status()` 返回是否正在采集和最近一次结果。取锁遇到中毒时取出里面的值。
    - `IngestReport` 补齐 D10 的全部字段（含触发方式、跨文件重复的身份数、遮蔽处数、整次失败原因），派生 `Serialize`，字段用 snake_case。
  - Verify: `cargo test … store` 通过，覆盖规格场景：
    - 「采集进行中再次触发」：持有守卫时 `try_begin` 返回 `Busy`；
    - 「采集中途意外中止之后」：在 `catch_unwind` 里持有守卫后 panic，之后 `try_begin` 成功；
    - 「查询采集状态」：`finish` 之后 `status()` 返回这次的开始与结束时间、各项文件数和遮蔽处数。
  - Depends on: 2.5

- [x] 3.2 接入应用：启动时采集与三个命令
  - Files: `src-tauri/src/main.rs`、`src-tauri/src/store/mod.rs`
  - Steps:
    - `main()` 增加 `.manage(IngestState::default())` 和 `setup` 钩子：用 `app.path().app_local_data_dir()` 取目录，同步 `try_begin()` 拿到守卫，再用 `tauri::async_runtime::spawn_blocking` 在后台调用 `ingest_root`，结束时 `finish`（D10）。
    - 新增命令 `ingest_now`、`rebuild_trace_store`、`get_ingest_status`，写成 `async` 加 `State<'_>`、返回 `Result<…, String>`，错误文案为中文，并在 `generate_handler!` 里注册。命令体只做取状态、拿守卫、调用 `store` 函数。
    - 去掉 `trace` 和 `store` 的 `dead_code` 豁免。
  - Verify:
    - `cargo check …` 通过；`cargo clippy …` 的警告数与 1.1 记录的基线相同；
    - `cargo test …` 全量通过；
    - 三个命令都在 `generate_handler!` 里（`grep` 核对）；
    - 启动时的后台采集在 4.1 的手动验证里确认。
  - Depends on: 3.1

- [x] 3.3 设置页
  - Files: `src/pages/Settings.tsx`、`src/pages/Settings.test.tsx`（新增）、`src/App.tsx`、`src/types.ts`
  - Steps:
    - 先写会失败的测试，只对 `src/utils/tauri.ts` 打桩。
    - `types.ts` 加 `IngestReport`、`IngestStatus`，字段与 Rust 的 serde 字段一致（snake_case）。
    - `Settings.tsx`：加载时调用 `get_ingest_status`；正在采集时显示“正在采集”、按钮禁用，每 2 秒再查一次直到结束；显示最近一次结果（时间、处理、跳过、失败、不存在的文件数和遮蔽处数，整次失败时显示原因）；“立即采集”调用 `ingest_now` 后显示返回的结果，出错时显示错误；“删除并重建库”先弹确认层，文案写明来源已清理的会话在重建后不会再有，确认后才调用 `rebuild_trace_store`。
    - `App.tsx` 的设置分支改为渲染 `Settings`。
  - Verify: `npm test` 通过，`Settings.test.tsx` 覆盖规格场景：
    - 「立即采集」：点击后调用 `ingest_now`，显示返回的结果；
    - 「取消删除」：取消后不调用 `rebuild_trace_store`；确认后调用；确认层含有那句后果说明；
    - 「采集进行中打开设置页」：用假定时器，状态先返回正在采集、后返回结束，页面先显示正在采集且按钮禁用，推进时间后显示结果；
    - 命令返回错误时显示错误文案；
    - `npm run lint`、`npm run build` 通过；原有的 19 个前端测试不受影响。
  - Depends on: 3.2

- [x] 3.4 真实数据冒烟运行
  - Files: `src-tauri/src/store/ingest.rs`（测试模块）、`.viberigor/changes/add-local-trace-store/verification.md`
  - Steps:
    - 写 `smoke_ingest_real_sessions`：`#[ignore]`，只在 `CODETRAIL_SMOKE=1` 时读取本机会话目录；在临时目录建库，`ingest_root` 连续两次，再 `wal_checkpoint(TRUNCATE)`；只输出数字（D11）；结束删除临时目录。
    - 运行并把数字记进 `verification.md`，不写路径和内容。
  - Verify:
    - 不设环境变量时 `cargo test … smoke_ingest_real_sessions -- --ignored` 立即通过且不读真实目录；
    - 设 `CODETRAIL_SMOKE=1` 时，第二次采集里两次之间没有变化的文件新增为 0，失败文件数为 0；输出各表行数、`is_copy` 与 `is_canonical` 的分布、跨文件重复的身份数、遮蔽处数、库大小和两次耗时；
    - 运行后临时目录已删除。
  - Depends on: 3.2

- [x] 3.5 文档与规则
  - Files: `.viberigor/artifacts/project/architecture/trace-schema.md`、`.viberigor/artifacts/project/architecture/domain-model.md`、`.viberigor/artifacts/project/architecture/architecture.md`、`.viberigor/rules/project.md`、`.viberigor/rules/scopes/tauri-backend.md`、`.viberigor/manifest.json`
  - Steps:
    - `trace-schema.md`：新增“本地库”一节（表、列与模型字段的对应、索引、视图、`user_version`、`MASK_VERSION`、查询只读有效的那份）；把“跨文件去重”一节改写成 D6 的做法，删掉“改用出现最多的会话标识”的建议。
    - `domain-model.md`：加“采集进度”“来源已不存在”“有效的那份”等概念。
    - `architecture.md`：登记 `store` 模块和三个命令。
    - 规则改动先交用户审核：`project.md` 的写入范围补上库目录；`tauri-backend.md` 的冒烟例外补上 `smoke_ingest_real_sessions`，并更新测试数。审核通过后改，再用 `manifest.mjs record` 重新记录哈希。
  - Verify:
    - 脚本核对 D4 的每张表、每个列名都出现在 `trace-schema.md` 里；
    - `grep` 确认 `trace-schema.md` 里不再有“出现最多的会话标识”；
    - 规则改动有用户审核的记录（写进执行记录），`node .claude/skills/vr-onboard/scripts/manifest.mjs verify` 没有报告哈希不符。
  - No test needed: 文档与规则。
  - Depends on: 3.3、3.4

## 4. 集成检查

- [x] 4.1 端到端：fixture 目录与真实窗口
  - Files: `src-tauri/src/store/ingest.rs`（测试模块）、`.viberigor/changes/add-local-trace-store/verification.md`
  - Steps:
    - 写一个测试，把 `claude_code` 的全部 fixture 和 2.1 的 fixture 复制成一个会话根目录，依次执行 `ingest_root`、再一次 `ingest_root`、删除一个文件后 `ingest_root`、`rebuild`，每一步检查报告和 `canonical_*` 视图的行数。
    - 请用户在 `npm run tauri dev` 的窗口里手动验证：启动后打开设置页，能看到启动时的采集结果（或正在采集，结束后自动更新）；点“立即采集”后结果更新；点“删除并重建库”能看到确认层，取消不发生变化。
  - Verify:
    - `cargo test … store` 通过；
    - 用户的手动验证结果记进 `verification.md`（谁、何时、看到了什么）。
  - Depends on: 3.5

## 5. 阶段 5 审查追加

- [x] 5.1 处理独立审查意见：不完整采集不换库、换库中断恢复、中途出错仍重算、重算只写变化行、设置页出错可重试
  - Files: `src-tauri/src/store/ingest.rs`、`src/pages/Settings.tsx`、`src/pages/Settings.test.tsx`、`specs/trace-store/spec.md`、`design.md`、`.viberigor/artifacts/project/architecture/trace-schema.md`
  - Steps:
    - 规格「删除并重建库」补写“有文件读不了或遍历出错不算完整采集”和“换库中断后先恢复”；「重建失败」场景加上文件读不了；新增场景「换库被中断」。D6、D12 同步。
    - 先写失败的测试，再改 `rebuild`、新增 `restore_interrupted_swap` 与 `roll_back`、把采集循环移到 `ingest_each` 并在出错时仍重算、`recompute_canonical` 改为只写值不同的行、设置页出错时放开按钮。
  - Verify:
    - `rebuild_with_an_unreadable_file_keeps_the_old_database`、`database_error_midway_still_leaves_one_valid_copy`、`interrupted_swap_is_restored_before_ingest`、`interrupted_swap_is_restored_before_rebuild`、`recompute_without_changes_writes_no_rows`、Vitest `查询状态失败时显示错误，按钮仍可用` 修复前失败、修复后通过；
    - `cargo test …` 全量、`npm test`、clippy 不新增警告；冒烟复跑没有变化的文件新增 0。
  - Depends on: 4.1
