# Design

## Context

- 现状（已核对代码）：
  - `src-tauri` 是一个包，只有一个二进制 `code-trail`：`security`、`trace`、`store` 三个模块都在 `main.rs` 里 `mod` 声明，`lib.rs` 只是占位（`crate-type = ["staticlib", "cdylib"]`）。`main.rs` 里没有 `crate::` 路径，对三个模块的引用都是 `store::…`、`security::…`；只有 `store::ingest::recover_swap` 是 `pub(crate)`，其余用到的都已是 `pub`。`main.rs` 的测试模块不用 `store::test_util`。
  - 库是第 3 版。`store::default_db_dir()`（不经过 Tauri 取库所在目录，与 `app_local_data_dir()` 相同）和 `DB_FILE_NAME` 已经为 N7 备好。
  - N6 的 `store::access` 有 `is_project_allowed`、`list_authorized_projects`、`search`、`list`，不带授权的 `search`、`list` 对 `store` 以外不可见（可见性是 `pub(in crate::store)`）。`store::grants` 是 `pub`（桌面应用的命令要用），所以拆成库之后，MCP 模块在编译期够得着它，只能靠约定和测试守住。
  - `SearchHit` 已带来源、会话标识、项目路径、来源文件路径与行号、轮次与动作序号、工具名、时间、片段；`list` 的片段是正文开头，`search` 的片段围绕命中词。`file_touches` 有 `path` 和 `access`（`read`/`write`）。
  - 重建换库是三次改名，Windows 上有进程占着库文件时改名会失败（已有测试）；库不在而备份在的空档里，任何只读打开都会得到“库不存在”。
- 外部协议（2026-12-14 查官方文档，细节见 D2）：MCP 现在有两代。2026-07-28 的新版取消了 `initialize` 握手，每个请求在 `_meta` 里带协议版本和客户端能力，服务端逐个请求接受或拒绝；2025-11-25 及更早的旧版仍用 `initialize`。stdio 的分帧两代都是“一行一条 JSON-RPC，消息里不能有换行”，标准输出只能有协议消息。Claude Code 在工具输出超过 10 000 个 token 时给出警告（环境变量 `MAX_MCP_OUTPUT_TOKENS` 可调），Cursor 的配置是 `mcpServers` 下的 `command`、`args`。Claude Code 和 Cursor 目前各自说哪一代协议，没有从官方文档里查到，由用户用真实客户端验证。
- 引用的经验（`archive/2026-12-14-add-project-access-control/knowledge.md`）：
  - 打开库的入口会在库文件不在时建出空库：MCP 的打开方式必须只读、不建库、不迁移，库不在就报错（D5）。
  - 替换数据文件的流程有中断状态：MCP 每次调用重新打开只读连接、不长期占着库文件，换库时不会被它挡住，撤销授权也立即生效（D5）。
  - 授权边界上的排序不能用全库统计量：搜索工具只提供从新到旧（D3）。
  - 安全边界的改动要独立审查，审查方在仓库外用虚构数据复现：阶段 2 做设计评审，阶段 5 做代码审查。
  - 并发和锁的测试不靠睡眠计时：协议测试用管道同步读写，不用固定延时。

## Goals / Non-Goals

**Goals:**

- 一个独立的只读 MCP 程序，stdio 方式，从构建产物运行，不需要桌面应用在运行；同时说新旧两代协议。
- 五个工具，结果带来源、会话标识、时间、来源位置；响应有长度上限并分页。
- 所有读库经 `store::access`；未授权与不存在给同一个错误；每次调用现读授权。
- 拆成库加两个二进制，现有桌面应用的行为和测试不变。
- 接入说明。

**Non-Goals:**

- 授权界面、时间线界面（N8）；路径规范化与跨来源文件归并（N5）；Cursor 采集（N4）。
- 随安装包分发；Streamable HTTP 等其他传输；资源、提示词、采样等 MCP 的其他能力。
- 任何写入：不写库、不写来源文件、不向 agent 写入内容。
- 使用审计日志（需求没有要求）。

## Impact Analysis

- **Direct changes**:
  - `src-tauri/Cargo.toml`：`crate-type` 加 `rlib`；`default-run = "code-trail"`；显式声明两个 `[[bin]]`；不新增依赖。
  - `src-tauri/src/lib.rs`：声明 `pub mod security; pub mod trace; pub mod store; pub mod mcp;`。
  - `src-tauri/src/main.rs`：去掉三个 `mod`，改为 `use code_trail::{security, store, trace};`。`store::ingest::recover_swap` 改为 `pub`。
  - 新增 `src-tauri/src/mcp/`：`mod.rs`（循环和入口）、`protocol.rs`（JSON-RPC、两代协议、版本）、`tools.rs`（五个工具的定义与调用）、`format.rs`（时间、截断、预算）。
  - 新增 `src-tauri/src/bin/codetrail-mcp.rs`：解析 `--db`，调用 `mcp::run`。
  - `src-tauri/src/store/access.rs`：新增 `open_readonly`、`read_session`、`file_history`；`store/mod.rs`：新增错误 `NoDatabase`、`UnsupportedVersion`、`UnknownSession` 的处理（见 D5、D6）。
  - 新增 `docs/mcp-setup.md`（接入说明）。
- **Upstream / downstream and interfaces**:
  - 对外多了一个程序 `codetrail-mcp` 和它的五个工具；桌面应用的 Tauri 命令、前端不变。
  - `store::access` 的公开函数多三个；`search`、`list` 的语义不变。
- **Existing data and state**: 不改库表结构，不迁移；MCP 只读。只读连接打开 WAL 库时可能在库旁创建 `-wal`、`-shm` 文件，主库文件内容不变。

## Decisions

### D1 拆成库加两个二进制

`lib.rs` 声明四个公开模块，`code-trail`（`main.rs`）和 `codetrail-mcp`（`src/bin/codetrail-mcp.rs`）都依赖这个库。协议和工具放在库里的 `mcp` 模块，二进制只是一层薄壳，这样协议和工具可以在进程内测试，二进制本身再用管道测一遍。

- 为什么不放在二进制里：`main.rs` 是桌面应用的入口，带 `windows_subsystem = "windows"`；MCP 要有控制台标准输入输出，所以必须是单独的二进制。
- 为什么不拆工作区：改动面大（构建配置、CI、Tauri 的构建路径），MVP 不需要。
- `[[bin]]` 显式声明 `code-trail`（路径 `src/main.rs`）和 `codetrail-mcp`，`default-run = "code-trail"` 保证 `cargo run`、`npm run tauri dev` 不受影响。
- MCP 模块只引用 `store::access`、`store::{DB_FILE_NAME, default_db_dir, StoreError}` 和模型类型；不引用 `store::grants`、`store::search`、`store::schema`。因为库里的 `grants` 是 `pub`，编译器拦不住，所以加一个测试：扫描 `src/mcp/` 和 `src/bin/` 下的源码，出现这些路径就失败；阶段 5 的审查也核对这一点。
- Tauri 打包：Tauri 的命令行工具如何处理除主程序之外的二进制，没有从文档里确认。任务 1.2 先实测（`tauri build --no-bundle` 或读它的构建输出）；如果它会被打进安装包，在 `[[bin]]` 上用 `required-features` 把它从默认构建里拿掉，MCP 程序改用 `cargo build --bin codetrail-mcp --features mcp` 构建，接入说明相应改写。

### D2 协议：逐请求判断新旧两代

不握手、不保存状态：每一行输入独立处理。

- **分帧**：按行读 UTF-8，一行一条 JSON-RPC；响应也是一行，写完立刻刷新；输入读到结尾就退出。单行超过 1 MiB 的当作非法请求（`-32600`），丢弃该行剩余部分。数组（批处理）不支持，同样 `-32600`。
- **分代**：`params._meta` 里有 `io.modelcontextprotocol/protocolVersion` 就是新代请求；方法是 `initialize` 就是旧代；其余一律按旧代的响应形状处理（旧代客户端握手之后发的 `tools/list`、`tools/call` 不带 `_meta`）。
- **新代**（支持 `2026-07-28`）：版本不支持返回 `-32022`，`data` 里带 `supported` 和 `requested`。结果里带 `resultType: "complete"`，`_meta` 里带 `io.modelcontextprotocol/serverInfo`；`tools/list` 另带 `ttlMs: 0` 和 `cacheScope: "private"`（所有工具定义可以随时变，不让客户端缓存）。`server/discover` 必须实现，字段以规格页的 schema 为准，任务 3.1 对照 schema 实现。
- **旧代**：`initialize` 返回 `protocolVersion`、`capabilities: {tools: {}}`、`serverInfo`。版本协商：客户端要的版本在 `["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"]` 里就原样返回，否则返回 `2025-11-25`。`notifications/initialized` 和其他通知忽略；没握手就来的 `tools/list`、`tools/call` 照样处理（不保存会话状态，所以无所谓）。
- **方法**：`ping` 返回空对象；`tools/list`；`tools/call`；其他方法 `-32601`；非法 JSON `-32700`（`id` 为 `null`）；通知（没有 `id`）永远没有响应。
- **工具错误**：参数缺失、类型不对、授权失败、库的问题，都是正常的 `tools/call` 结果，`isError: true`，文本是中文说明；只有“工具名不存在”和请求本身不合 `tools/call` 的结构才是 `-32602`。
- 为什么手写、为什么两代都支持：用户选了手写（不新增依赖）；只实现旧代，遇到只说新代的客户端就连不上，只实现新代，遇到旧代客户端同样连不上。两代的差别只是握手和几个字段，用一个“响应整形”函数隔开，工具逻辑只写一份。

### D3 五个工具

服务名 `codetrail`。每个工具的 `annotations` 里 `readOnlyHint: true`、`destructiveHint: false`、`idempotentHint: true`、`openWorldHint: false`。结果是一个文本块，内容是压缩的 JSON；时间同时给 `time`（RFC 3339，UTC）和 `time_ms`。

| 工具 | 输入 | 输出 |
|---|---|---|
| `list_projects` | 无 | `projects`：`project_path`、`session_count`、`last_active`（已授权的项目，含暂时没有会话的） |
| `project_activity` | `project`（必填）、`source`、`since`、`until`、`limit`、`cursor` | `items`：从新到旧的轮次和动作，每条含 `kind`、`source`、`session_id`、`time`、`tool_name`、`source_path`、`source_line`、`turn_index`、`action_index`、`summary`（正文开头）；`next_cursor` |
| `file_history` | `project`（必填）、`file`（必填，绝对路径，与库里存的原始路径完全相等）、`modified_only`（默认 true，只要写入类触达）、`limit`、`cursor` | `items`：触达过该文件的动作，从新到旧，含 `access`（`read`/`write`）、`tool_name`、`source`、`session_id`、`time`、`source_path`、`source_line`；`next_cursor` |
| `read_session` | `source`、`session_id`（必填）、`source_path`（可选，会话标识重复时用来区分）、`cursor`（轮次序号）、`limit` | `session`（项目、标题、起止时间）、`turns`：有效的轮次，含用户文本、助手文本、动作（工具名、输入、输出、文件、是否出错、时间）；`next_cursor` |
| `search` | `query`（必填）、`project`、`source`、`since`、`until`、`limit`、`cursor` | `items`：同 `project_activity`，`summary` 是围绕命中词的片段 |

- 时间参数接受 RFC 3339 或 `YYYY-MM-DD`（按 UTC 的 0 点），半开区间 `[since, until)`；解析失败返回参数错误。`source` 取 `claude_code` 或 `cursor`（库里存的来源名）。
- `limit` 默认 10，最大 20；`cursor` 是上一页返回的不透明字符串（内部是十进制偏移，调用方不要解析），非法时返回参数错误。
- `search` 只提供从新到旧，不提供相关度排序（N6 的审查结论：全库词频会泄露未授权内容）；工具说明里写明。
- `file_history` 不复用 `access::list`：`list` 看不到触达的 `access` 字段，也无法只取写入类触达；新增 `access::file_history`（D6）。
- `read_session` 只给有效的轮次和动作（`is_canonical = 1`），与检索看到的是同一批内容；复制来的轮次，有效份在别的会话时这里不出现。

### D4 长度上限与分页

- 每个响应的文本不超过 **8 000 个字符**（Unicode 标量值）。依据：Claude Code 超过 10 000 个 token 就警告，中文最坏接近一字一个 token，8 000 字符留有余量；Cursor 的限制没查到官方数字，保守取同一个值。以后查到再调，常量集中在 `mcp/format.rs`。
- 单个字段（用户文本、助手文本、动作的输入、输出、摘要）超过 **1 500 个字符**时截断，截断处附 `…[已截断，原文共 N 字符]`，所在条目带 `truncated: true`。
- 按条目累加长度，放不下下一条就停，`next_cursor` 指向它；单条条目本身超过上限时，先对它的字段逐个截断，保证至少能放下一条，所以翻页一定向前走，不会死循环。
- `read_session` 的游标是下一轮的序号，按轮次翻页，读完整个会话时拼起来恰好是全部有效轮次（被截断的字段除外，截断有标记）。其余工具的游标是偏移。

### D5 只读打开

`access::open_readonly(path) -> Result<Connection, StoreError>`：

1. 文件不存在：返回 `NoDatabase`（文案：“还没有本地库，请先打开 CodeTrail 完成一次采集”；重建换库的空档里也会得到它，文案加一句“或正在重建，请稍后再试”）。不创建文件。
2. `Connection::open_with_flags(READ_ONLY)`，再 `PRAGMA query_only = ON`，`busy_timeout` 5 秒。
3. 读 `user_version`：不等于 `DB_VERSION`（3）返回 `UnsupportedVersion`（文案：库版本不对，请先升级并打开 CodeTrail）。更旧的库不当作“全部未授权”去查，避免读到没有授权保护的旧结构。
4. 返回连接。

每次 `tools/call` 调用一次，用完即丢，不缓存连接。为什么不长期持有：撤销授权“下一次调用生效”只对连接指向的文件成立，重建会换文件；Windows 上被占着的库文件还会让重建失败。

### D6 `access` 的新函数

都带授权，写法沿用 N6：同一个读事务里先检查，再查询，查询的 SQL 里再带一道 `AUTHORIZED_ONLY`。

- `read_session(conn, source, session_id, source_path, cursor, budget)`：按 `(source, source_session_id)`（可再加 `source_path`）找会话；找不到、没有项目路径、项目未授权，一律返回 `NotAuthorized`（不泄露“有这个会话”）；匹配到多个且没给 `source_path` 返回 `AmbiguousSession`（文案要求补 `source_path`；这条只在项目已授权的前提下才会出现，所以不泄露未授权会话的存在——歧义判断先过授权：只在已授权的会话里数）。
- `file_history(conn, project, file, modified_only, page)`：`file_touches` 连有效动作、会话；项目必须已授权，否则 `NotAuthorized`；按时间从新到旧，时间相同按来源路径、行号。
- `open_readonly`（D5）。

### D7 命令行与日志

`codetrail-mcp [--db <库文件路径>]`：不给就用 `store::default_db_dir()` 加 `DB_FILE_NAME`。不认识的参数写一条用法到标准错误并以退出码 2 结束。日志只写标准错误，只含版本号、启动、协议错误的类别，不含库的路径、项目路径或任何库里的内容。读到标准输入结尾以退出码 0 结束。

### D8 接入说明

`docs/mcp-setup.md`：构建命令（`cargo build --release --bin codetrail-mcp`）和产物路径；Claude Code 的 `claude mcp add --transport stdio codetrail -- <路径>` 和项目里的 `.mcp.json`；Cursor 的 `~/.cursor/mcp.json` 和项目里的 `.cursor/mcp.json`（`mcpServers`、`command`、`args`）；Windows 路径在 JSON 里要转义反斜杠；如何在桌面应用里开启项目授权（N8 的界面还没做，目前通过 Tauri 命令，说明现状）；五个工具的用法与长度上限；`MAX_MCP_OUTPUT_TOKENS`。写之前对照 Claude Code 和 Cursor 的官方文档再核一遍。

### D9 文档与规则

阶段 3 的最后一个任务更新 `architecture.md`（`mcp` 模块、两个二进制、拆库）、`domain-model.md`（MCP 工具、游标）；阶段 6 经用户审阅后更新 `project.md` 和 `tauri-backend.md` 里的测试数、二进制数、MCP 约束。

## Compatibility

- 桌面应用：命令、事件、前端页面不变；`main.rs` 只改模块引用；`default-run` 让 `cargo run`、`npm run tauri dev` 仍然启动桌面应用。
- 库：不改表结构、不迁移；MCP 对库版本不是 3 的库报错，不修改它。
- 已有的 `store` 模块可见性：`search`、`list` 仍是 `pub(in crate::store)`；只有 `recover_swap` 从 `pub(crate)` 升到 `pub`（桌面应用的命令要用，拆库后跨 crate）。

## Regression Scope

- 拆库之后全量 `cargo test`（298 个）、`cargo clippy --all-targets`（警告数不增）、`npm run lint`、`npm test`、`npm run build`；三平台 CI。
- N6 的授权边界测试：`access` 的既有测试必须全部通过。
- 冒烟：不新增读本机真实数据的测试；MCP 程序对真实数据的连通性由用户在真实客户端里验证。

## Rollback

回退只涉及代码：不改库、不改数据，撤销提交即可；MCP 程序没有安装到任何位置。用户在 Claude Code、Cursor 里配过的 MCP 条目需要自己删除（接入说明里写明）。

## Checkpoints

- CP1：拆库完成，桌面应用的全部测试和 CI 三平台通过，Tauri 对第二个二进制的行为已实测（D1）。
- CP2：`access` 的三个新函数完成，授权与只读的测试和改坏复核通过。
- CP3：协议、五个工具、二进制、接入说明完成，管道端到端测试和总场景第 4 到 6 步的自动化通过。

## Risks / Trade-offs

- [Tauri 把第二个二进制打进安装包或改变构建行为] → 任务 1.2 实测；备选是 `required-features`（D1）。
- [手写协议与真实客户端不兼容，尤其是新代协议的 `server/discover`、`resultType` 等细节没有在本机验证] → 两代都按官方规格页逐字段实现并写测试；真实客户端连通性由用户验证（验收 10）；不兼容时以客户端报错为准修正。
- [`grants` 在库里是 `pub`，MCP 模块编译期够得着] → 源码扫描测试加阶段 5 审查（D1）；不为此拆 crate。
- [只读连接在 WAL 库旁创建 `-wal`、`-shm`] → 测试只比较主库文件；接入说明里提一句。
- [8 000 字符的上限对 Cursor 是否合适没查到官方数字] → 常量集中，用户验证时调整。
- [`file_history` 只按原始路径精确匹配，不同来源或相对路径写法的同一文件不会合并] → 已知限制，工具说明里写明，N5 之后升级。
- [会话标识重复] → `source_path` 可选参数和 `AmbiguousSession`（D6）。

## Open Questions

- 新代协议 `server/discover` 的结果字段，任务 3.1 对照 schema 页确定，不影响其他任务。
- Claude Code 和 Cursor 当前实际发哪一代协议：不影响实现（两代都支持），只影响接入说明里的措辞。
