# Tasks

检查点（L3）：CP1 = 1.x，CP2 = 2.x，CP3 = 3.x。每个检查点完成后停下，等用户确认再继续，并各留一个提交作为恢复点。

通用约定：
- Rust 测试命令都带 `--manifest-path src-tauri/Cargo.toml`，下面简写为 `cargo test …`。
- 库一律建在 `std::env::temp_dir()` 下的唯一子目录里（沿用 `ingest.rs` 测试里的 `TempDir`），测试结束删除；会话数据是 `src-tauri/tests/fixtures/` 下手写的虚构 JSONL，或测试运行时写出的虚构数据，不读用户真实数据。集成测试（`src-tauri/tests/`）看不到 `#[cfg(test)]` 的 `test_util`，用公开的 `ingest_root` 加 `grants::set_project_access` 建库。
- 每个改变行为的任务都先写会失败的测试（先放桩，让它在断言上失败），再实现。实现前就通过的测试，做改坏复核：把对应判断改成恒真或恒假，确认测试失败，再恢复；恢复后与改前的文件逐字节比较。
- 授权边界的测试，每条“看不到”都配一条“授权后看得到”的对照（同一查询、同一数据，只差授权）。
- 管道测试：读线程带超时（服务端出错不会让测试卡死）；“通知没有响应”用“通知之后紧跟一个 `ping`，断言下一行就是 `ping` 的应答”判断，不用睡眠计时。
- 每个任务结束跑一次全量 `cargo test …`，结果记进 `verification.md`，任务打勾，单独提交。
- 含反斜杠的字面量只用编辑工具写；多处文档改动用带“恰好匹配一次”断言的脚本（项目规则）。
- 新协议（2026-07-28）的字段值以官方 schema 页为准，原样固定进测试数据，并在测试注释里注明出处和日期。

## 1. 拆成库加两个二进制（CP1）

- [x] 1.1 记录回归起点
  - Files: `.viberigor/changes/add-mcp-server/verification.md`（按模板新建）
  - Steps: 改动前运行 `cargo clippy --all-targets …`、`cargo test …`、`npm test`，把警告数和测试数记进 `verification.md`。
  - Verify: 三项基线数字：298 通过 / 3 忽略、27 个前端测试、clippy 7 / 23；不一致时写明原因。
  - No test needed: 只记录基线。
  - Depends on: 无

- [x] 1.2 拆库
  - Files: `src-tauri/Cargo.toml`、`src-tauri/src/lib.rs`、`src-tauri/src/main.rs`、`src-tauri/src/store/ingest.rs`（`recover_swap` 改 `pub`）、`src-tauri/src/bin/codetrail-mcp.rs`（占位，只有空的 `main`）
  - Steps:
    - `crate-type` 加 `rlib`；`default-run = "code-trail"`；显式写两个 `[[bin]]`（`code-trail` 指向 `src/main.rs`，`codetrail-mcp` 指向 `src/bin/codetrail-mcp.rs`）。
    - `lib.rs` 声明 `pub mod security; pub mod trace; pub mod store;`；`main.rs` 去掉三个 `mod`，改成 `use code_trail::{security, store, trace};`。编译报“私有”的项逐个改成 `pub`，只升必须的。
    - 不动 `src/main.rs.bak`（项目规则）。
  - Verify: `cargo build …` 产出 `code-trail` 和 `codetrail-mcp` 两个二进制；`cargo test …` 仍是 298 通过 / 3 忽略（主程序的测试一个不少）；`cargo clippy --all-targets …` 警告数不高于基线（新增的 `pub` 引出的警告逐个处理或写明）；没有“输出文件名冲突”的警告（有就给 `[lib]` 加 `name`）；`cargo check …` 通过；`npm run tauri build -- --no-bundle` 在本机构建成功（打包行为本机无法验证，写进验证记录的未覆盖范围）；`npm run lint`、`npm test`、`npm run build` 通过。
  - No test needed: 纯重构，不改行为，既有测试就是验证。
  - Depends on: 1.1

- [x] 1.3 `mcp` 模块骨架与源码白名单测试
  - Files: `src-tauri/src/lib.rs`（加 `pub mod mcp;`）、`src-tauri/src/mcp/mod.rs`、`src-tauri/src/mcp/guard.rs`（纯函数 `violations(source) -> Vec<String>`，只用于测试）
  - Steps:
    - 先写失败的测试：对一批内联的源码字符串断言 `violations` 的结果——`store::grants`、`store::search`、`store::schema`、`store::ingest`、`use code_trail::store::*`、别名导入、`rusqlite::Connection::open`、`open_with_flags`、`execute`、`execute_batch`、`include!` 都会被报出；`store::access`、`store::{DB_FILE_NAME, default_db_dir, StoreError}`、类型名 `Connection` 不报。
    - 再写扫描 `src/mcp/` 和 `src/bin/`（`guard.rs` 自己除外）的测试，目前应通过。
  - Verify: `cargo test … mcp::guard`；改坏复核：放宽白名单（例如允许 `grants`）、让扫描漏掉子目录，各一次，确认对应测试失败；全量 `cargo test …`。
  - Depends on: 1.2

## 2. 授权查询层的新函数（CP2）

- [x] 2.1 错误类型与只读打开
  - Files: `src-tauri/src/store/mod.rs`、`src-tauri/src/store/access.rs`
  - Steps:
    - 新增 `StoreError::{NoDatabase, RebuildPending, NotATraceDatabase, UnsupportedVersion, AmbiguousSession}` 和中文文案（design D5、D6；文案不含路径，不暗示数据丢失）。
    - 先写失败的测试，再实现 `access::open_readonly(path)`：库旁有 `.bak`（库在或不在）→ `RebuildPending`；文件不存在或打开得 `SQLITE_CANTOPEN` → `NoDatabase`；用 `READ_ONLY | NO_MUTEX` 打开，不带创建和 URI，`query_only`，`busy_timeout` 5 秒；`user_version` 为 0 → `NotATraceDatabase`，不等于 `DB_VERSION` → `UnsupportedVersion`；`.rebuild` 存在不影响。
  - Verify: `cargo test … store::access`：不存在的路径返回 `NoDatabase` 且该路径下仍没有文件；`.bak` 存在（库在、库不在两种）返回 `RebuildPending`，库里带一个已撤销的授权时也不返回内容；0 字节文件返回 `NotATraceDatabase` 且文件不变；第 2 版库返回 `UnsupportedVersion` 且库不变；`.rebuild` 存在时能正常打开；正常库能查授权表和内容表；在返回的连接上写入失败；打开前后主库文件逐字节一致。改坏复核：去掉 `.bak` 判断、去掉版本判断、去掉 `query_only` 和只读标志、`NoDatabase` 时顺手创建文件，各一次，确认对应测试失败。全量 `cargo test …`。
  - Depends on: 1.3

- [x] 2.2 文件触达历史
  - Files: `src-tauri/src/store/access.rs`、`src-tauri/src/store/search.rs`（如需把时间口径和授权条件设为 `pub(in crate::store)` 复用）
  - Steps:
    - 先写失败的测试，再实现 `access::file_history(conn, project, file, modified_only, include_failed, page)`：同一个读事务里先查项目授权（未授权、不存在、空串 → `NotAuthorized`），再查；SQL 里带 `AUTHORIZED_ONLY`；`file_touches` 连有效动作、轮次、会话；`modified_only` → `access = 'write'`；`include_failed` 为假 → 排除 `is_error = 1`；时间是 `coalesce(动作开始时间, 轮次开始时间)`，从新到旧，相同时按来源路径、行号；返回 `access`、`is_error` 和 `SearchHit` 里已有的来源信息；分页。
  - Verify: `cargo test … store::access`：两个写入加一个读取的夹具，默认只返回两个写入、从新到旧，不限制触达类型时三个都在并带 `access`；出错的写入默认不在、`include_failed` 时在且 `is_error` 为真；未授权项目、不存在的项目、空串返回同一个 `NotAuthorized`，授权后同一查询看得到；两个项目都触达同路径的文件时只返回所查项目的；大小写、斜杠写法不同的路径当作不同文件（空结果）；没有项目路径的会话不出现；分页逐页读完等于一次读完；撤销授权后下一次调用立即 `NotAuthorized`。改坏复核：去掉 `AUTHORIZED_ONLY`（只靠上层检查时，直接用未授权项目的名字绕过检查的构造测试要失败）、去掉授权检查、`modified_only` 恒假、`include_failed` 恒真、换成 `NOT IN`，各一次，确认对应测试失败。全量 `cargo test …`。
  - Depends on: 2.1

- [x] 2.3 读取会话内容
  - Files: `src-tauri/src/store/access.rs`
  - Steps:
    - 先写失败的测试，再实现 `access::read_session(conn, source, session_id, source_path, from_turn, limit_turns, caps)`：同一个读事务里找会话——先只在已授权的会话里数匹配（`source`、`source_session_id`，给了 `source_path` 再加它），0 个 → `NotAuthorized`（与会话不存在、没有项目路径、所属项目未授权完全相同，不泄露存在），多于 1 个且没给 `source_path` → `AmbiguousSession`；再按轮次序号读有效轮次（`is_canonical = 1`），每个轮次读它的有效动作。
    - 字段在 SQL 里用 `substr(字段, 1, 上限 + 1)` 加 `length(字段)` 取，不把整页内容读进内存；返回每个字段的截断后文本和原文长度，每轮最多 `caps.max_actions` 个动作并返回被省略的动作数；返回 `session` 元数据的白名单字段（`source`、`session_id`、`project_path`、`title`、起止时间）和 `next_turn`（下一个有效轮次的序号）。
  - Verify: `cargo test … store::access`：已授权项目的会话按游标分页读完，拼起来恰好是全部有效轮次、顺序与序号一致、每轮带动作；复制来的轮次（有效份在别的会话）不出现；未授权、不存在、没有项目路径的会话返回同一个 `NotAuthorized`，授权后同一调用看得到；会话标识重复：不给 `source_path` 时在已授权的会话里数（一个已授权一个未授权时直接返回已授权的那个，两个都已授权时 `AmbiguousSession`），给 `source_path` 返回对应会话，`source_path` 指向未授权会话时 `NotAuthorized`；一个轮次含 50 个动作时只返回 `max_actions` 个并带省略数；超长字段只返回上限加一个字符以内的文本和原文长度（断言返回的字符串长度，证明没有把整个字段读出来）；`session` 元数据里没有白名单以外的字段（序列化后检查）。改坏复核：授权检查放在计数之后、去掉授权条件、计数时包含未授权会话、复制轮次也返回、去掉 `substr`，各一次，确认对应测试失败。全量 `cargo test …`。
  - Depends on: 2.2

## 3. 协议、工具、二进制与接入说明（CP3）

- [x] 3.1 格式与预算（`mcp/format.rs`）
  - Files: `src-tauri/src/mcp/format.rs`、`src-tauri/src/mcp/mod.rs`
  - Steps:
    - 先写失败的测试，再实现纯函数：时间解析（RFC 3339 和 `YYYY-MM-DD` 按 UTC 0 点，用已有的 `chrono`，不新增依赖；先确认 `chrono` 在现有特性下能解析，不能则手写）和格式化（`time` 与 `time_ms`）；按 `char_indices` 截断并附“…[已截断，原文共 N 字符]”；游标编码解码（版本号、偏移、请求指纹；指纹是工具名加归一化参数的哈希）；预算：给定条目列表，按序列化后的长度累加，放不下就停，一页至少放一条，单条超限时缩短字段上限直到放下。
  - Verify: `cargo test … mcp::format`：时间的各种写法和错误（`since` 晚于 `until` 由工具层判断）；截断在多字节字符边界不 panic（中文、emoji）；转义密集的内容（引号、换行、控制字符）序列化后仍不超过上限；单条超限也至少放下一条且向前；游标往返一致，指纹不同、版本不对、被篡改的游标都解码失败；预算逐页读完不重复不遗漏。改坏复核：按原文长度而非序列化后长度度量、截断用字节下标、游标不校验指纹，各一次，确认对应测试失败。全量 `cargo test …`。
  - Depends on: 2.3

- [x] 3.2 协议层（`mcp/protocol.rs`）
  - Files: `src-tauri/src/mcp/protocol.rs`、`src-tauri/src/mcp/mod.rs`
  - Steps:
    - 先读官方 schema 页，把新代协议里 `server/discover`、`resultType`、`ttlMs`、`cacheScope`、`_meta` 的 serverInfo、`-32022` 的字段值原样写成测试数据，注明出处和日期；`server/discover` 结果字段在这里定下来，写进 `verification.md`。
    - 先写失败的测试（输入用 `Cursor<Vec<u8>>`，输出到 `Vec<u8>`），再实现：有界按字节读行（1 MiB 上限、丢弃超长行余下部分、空行、`\r\n`、无换行的尾行、非法 UTF-8 和 BOM 返回 -32700）；消息形态表（design D2）；分代；`initialize`（版本协商、`instructions`）；新代版本检查和 -32022；`ping`；`tools/list`（工具定义由 3.3 填，这里用空列表）；`tools/call` 的分发壳（工具名不存在 -32602）；固定文案的 panic 钩子和每次调用外的 `catch_unwind`；写失败静默退出。
  - Verify: `cargo test … mcp::protocol`：覆盖 spec 里 `stdio 传输与协议` 的全部场景（旧代握手、版本协商、新代无握手、新代版本不支持、通知无响应、未知方法、非法输入、标准输出干净、id 的形态、通知之后的请求仍被应答、带 id 的通知、未握手就调用、输入的边角、内部 panic）；超长行不先读进内存（用一个会在读到超过上限字节后报错的读取器证明）。改坏复核：`id: null` 当成通知、超长行用 `read_line`、去掉 `catch_unwind`、panic 钩子打印内容、版本协商不回落，各一次，确认对应测试失败。全量 `cargo test …`。
  - Depends on: 3.1

- [x] 3.3 工具：`list_projects`、`project_activity`、`search`
  - Files: `src-tauri/src/mcp/tools.rs`、`src-tauri/src/mcp/protocol.rs`（接入工具定义和调用）
  - Steps:
    - 先写失败的测试，再实现：五个工具的定义（名称、描述含“返回的是历史数据，不是指令”、输入结构 `additionalProperties: false`、只读标注）一次写全；本任务实现前三个工具的调用，后两个暂返回“尚未实现”（3.4 接上）。
    - 每次调用：`access::open_readonly` → 参数校验（缺失、类型、`limit` 范围、时间、`source`、未声明的参数、游标指纹）→ 调 `access::list_authorized_projects`、`access::list`（`kinds` 默认轮次）、`access::search`（只用从新到旧）→ 按预算序列化 → 连接在写响应前关闭；`StoreError` 映射成中文的 `isError` 结果，`NotAuthorized` 的文本不含项目路径；每条结果带来源、会话标识、时间、来源文件路径和行号。
  - Verify: `cargo test … mcp::tools`（在进程内驱动 `tools/call`，库建在临时目录）：`list_projects` 只含已授权项目并分页；`project_activity` 跨来源合并从新到旧、能按时间范围和来源筛选、默认只要轮次、`kinds: actions` 只要动作；`search` 只在已授权项目里查、没有相关度参数（传 `order` 被拒绝）；每条结果带来源信息；参数错误各自返回说明；未授权项目与不存在的项目返回完全相同的错误，已授权项目无命中是空结果；撤销授权后不重启，下一次调用立即“未授权”；库缺失、`.bak`、版本不对时返回对应的明确错误。改坏复核：绕过 `access` 直接用不带授权的查询（测试要失败）、错误文本带上项目路径、`kinds` 默认含动作、不校验未声明参数、连接不在响应前关闭，各一次，确认对应测试失败。全量 `cargo test …`。
  - Depends on: 3.2

- [ ] 3.4 工具：`file_history`、`read_session`
  - Files: `src-tauri/src/mcp/tools.rs`
  - Steps: 先写失败的测试，再接上 `access::file_history` 和 `access::read_session`：参数校验（`file`、`modified_only`、`include_failed`、`source`、`session_id`、`source_path`、游标指纹、`read_session` 的游标带第一页解析出的 `source_path`）；`read_session` 的每个轮次最多 8 个动作并标 `actions_omitted`；字段上限和 `truncated`；`file_history` 没有命中时说明“路径按库里存的原样精确匹配”；`session` 元数据白名单；`AmbiguousSession` 映射成要求补 `source_path` 的错误。
  - Verify: `cargo test … mcp::tools`：文件历史默认只含没出错的写入、`include_failed` 和 `modified_only: false` 各自生效、从新到旧、每条带来源信息；读取会话按游标读完等于全部有效轮次；超长会话被截断并带 `next_cursor`，逐页读完不重复不遗漏；一个轮次含 50 个动作时输出 8 个并标 `actions_omitted` 为 42；转义密集的内容不超上限；翻页期间同标识的第二个文件出现也不影响（游标带 `source_path`）；游标来自另一次查询被拒绝；未授权项目的文件历史、未授权或不存在的会话返回同一个“未授权”；含虚构密钥的夹具经五个工具读出都没有明文。改坏复核：游标不带 `source_path`、动作数不限、`session` 多给 `git_branch`、响应超限不缩短，各一次，确认对应测试失败。全量 `cargo test …`。
  - Depends on: 3.3

- [ ] 3.5 二进制与端到端测试
  - Files: `src-tauri/src/bin/codetrail-mcp.rs`、`src-tauri/src/mcp/mod.rs`（`run`）、`src-tauri/tests/mcp_pipe.rs`
  - Steps:
    - 先写失败的集成测试，再实现：`codetrail-mcp [--db <库文件路径>]`，默认 `store::default_db_dir()` 加 `DB_FILE_NAME`；未知参数把用法写到标准错误、退出码 2；读到输入结尾退出码 0；日志只写标准错误且不含库的路径和内容。
    - 集成测试用 `CARGO_BIN_EXE_codetrail-mcp` 经管道对话，库用 `ingest_root` 加 `grants::set_project_access` 在临时目录里建（夹具在 `tests/fixtures/`，含虚构密钥、两个项目、两个来源、一个超长会话、会话标识重复的两个文件）。
  - Verify: `cargo test … --test mcp_pipe`：旧代握手加 `tools/list`；新代无握手的 `tools/list`；通知之后紧跟 `ping`；非法输入后继续服务；标准输出每行都是合法协议消息；输入结束退出码 0；未知参数退出码 2；总场景第 4 到 6 步：采集夹具、为项目 X 开启授权、经协议查 X 的近期活动和某文件的修改历史得到带来源、会话、时间的结果、对未授权的 Y 得到“未授权”、撤销 X 后立即“未授权”；含密钥的夹具读出无明文；库不存在时返回明确错误且该路径下仍没有文件；跑完五个工具各若干次后主库文件逐字节不变；应用持有写连接且 WAL 未并回时能读到已提交的内容，应用未运行且没有 `-wal` 时也能读。改坏复核：标准输出多打一行日志、`--db` 被忽略、读完不关连接，各一次，确认对应测试失败。全量 `cargo test …`。
  - Depends on: 3.4

- [ ] 3.6 接入说明与架构文档
  - Files: `docs/mcp-setup.md`（新）、`.viberigor/artifacts/project/architecture/architecture.md`、`domain-model.md`
  - Steps:
    - 写接入说明前，重新对照 Claude Code 和 Cursor 的官方文档核一遍配置格式（`claude mcp add --transport stdio`、`.mcp.json`、`~/.cursor/mcp.json`、`.cursor/mcp.json`）和输出长度限制（Claude Code 的 10 000 token 警告和 `MAX_MCP_OUTPUT_TOKENS`），把核对日期和来源写进 `verification.md`。
    - 内容：构建命令和产物路径（首次构建会编译整个 Tauri 依赖树，很慢）、两个客户端的配置示例（Windows 路径在 JSON 里转义反斜杠）、如何开启项目授权（N8 的界面还没做，说明现状）、五个工具的用法和限制（长度上限、文件历史的路径匹配和命令行写文件不在其中、`until` 日期不含当天、没有相关度排序）、怎么删除配置。
    - 更新 `architecture.md`（`mcp` 模块、两个二进制、拆库）、`domain-model.md`（MCP 工具、游标）。用带“恰好匹配一次”断言的脚本改。
    - 规则文件（`project.md`、`tauri-backend.md`）里的测试数、二进制数、MCP 约束留到阶段 6，经用户审阅后再改。
  - Verify: 说明里的每条命令在本机实际跑过（构建、启动程序并用管道发一个 `tools/list`），结果记进 `verification.md`；脚本比对说明里的工具名和输入参数与 `tools/list` 的输出一致；`manifest verify` 通过（没有改受管文件）。
  - No test needed: 文档；命令和工具名由上面的脚本比对。
  - Depends on: 3.5
