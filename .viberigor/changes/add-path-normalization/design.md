# Design

## Context

库里三处存路径：`sessions.project_path`（解析器从第一个非空 `cwd` 取得）、`file_touches.path`（工具参数里的路径）、`project_access.project_path`（授权键）。查询参数（授权命令、MCP 工具的参数）也原样和库比较。同一个项目在两个来源里写法不同，就会拆成两个键。

## 与提案的偏离（需要用户确认）

阶段 2 的评审指出，提案里的“符号链接解析”会带来两个问题：
- 迁移时把符号链接写进库是不可逆的：旧会话记录的是 `/work/cur`，当时它指向 projB；若迁移时它指向 projA 且 projA 已授权，projB 的历史会话会被误授权。
- 查询结果依赖文件系统的当前状态，同一个库在不同时间查询结果可能不同。

因此本设计改为：**规范化只做词法处理，不访问文件系统**。提案验收条件 1 中“符号链接”一项改为：符号链接不被解析，指向同一目录的两个路径不会合并（记为已知限制）。这样规范化是纯函数，结果与机器、当前目录、文件是否存在无关，也不会在不同平台上结果不同。

请你确认这一偏离。不接受的话，替代方案是：迁移时不解析符号链接，只在入库时解析，并接受入库结果与迁移结果不一致。本设计不采用此方案。

## Goals / Non-Goals

- 目标：一处规范化规则；入库和所有按路径的查询都经过它；历史库升级时重算；手动指定项目；三种串联查询。
- 非目标：界面（N8）；Cursor 采集（N4）；符号链接解析；按目录内容判断同一项目。

## Impact Analysis

- `store/path.rs`（新）：规范化规则，唯一入口。
- `store/schema.rs`：版本 4，迁移函数，新列、新表、视图。
- `store/search.rs`：`AUTHORIZED_ONLY` 常量改为按键、经视图取项目（影响 search、list、read_turns、read_session、file_history 的全部授权判断）；`file_path` 过滤与 `project_path` 过滤改为按键。
- `store/ingest.rs`：写会话与写文件触达时规范化；重建的授权复制、对账、手动指定的复制与对账按键。
- `store/grants.rs`：设置、撤销、列出都按键。
- `store/access.rs`：三种串联查询；查询参数规范化；只读打开对版本 3 返回 `UnsupportedVersion`。
- `src-tauri/src/main.rs`：新命令 `assign_session_project`；`set_project_mcp_access_core` 与 `list_trace_projects_core` 按键；它们的测试与冒烟测试（`search.rs` 的 `smoke_search_real_sessions` 直接授权 `sessions.project_path`，改为按键）。
- `src-tauri/src/mcp/`：工具参数直接交给 `access`，MCP 代码不改；守卫不变。

## Decisions

### D1 规范化规则（纯词法，`store::path`）

`pub fn canonical(raw: &str) -> Option<Canon>`，`Canon { display: String, key: String }`。

1. 首尾空白：只对 Windows 形式（盘符、UNC）去掉；Unix 与相对路径的首尾空白是名字的一部分，原样保留（安全审查后，用户决定 Windows only）。空串或全空白得到 `None`（未归属，或查询参数无效）。
2. 把 `\` 统一为 `/`。UNC 路径 `\\server\share\x`（规范化后 `//server/share/x`）保留开头的两个斜杠。
3. 合并连续的 `/`（UNC 开头除外），去掉 `.` 段，词法解析 `..`（不跨过盘符或根）。
4. 去掉尾部 `/`（根与盘符根除外：`/`、`C:/`）。
5. 盘符统一为大写（`c:/x` → `C:/x`）。
6. 不解析符号链接，不读文件系统，不依赖当前目录。相对路径保持相对，只做第 2–4 步；不把相对路径当作绝对路径。
7. `display` 是上述结果（大小写保留）。`key`：若 `display` 是“盘符路径”或“UNC 路径”（路径形式，与平台无关），`key` 为 `display` 的全小写；否则 `key = display`。

按路径形式判断而不是按平台判断，理由：结果与运行平台无关，CI 三平台的测试得到同样的结果；Windows 来源的数据在 Mac 上查询时仍能匹配。代价：Unix 系统上确实存在的 `C:` 目录（不常见）会被当作 Windows 形式大小写不敏感，记为已知限制。

备选：按平台判断（Windows 上折叠，其他平台不折叠）。不采用：同一个库在不同平台上查询结果不同，也无法在一台机器上测试 Windows 规则。

### D2 库里多两列键，比较与索引都用键

- `sessions` 新增 `project_key`（索引），`project_path` 保存 `display`。
- `file_touches` 新增 `path_key`（索引），`path` 保存 `display`。
- `project_access` 主键改为 `project_key`，新增 `project_path`（显示用）。
- 同一个键下有多种写法时，显示最早的那一种：`sessions` 按 `id` 最小，授权按 `granted_at_ms` 最早。

### D3 历史库升级：版本 3 到 4

不做文件备份。迁移在一个立即事务里完成，失败时回滚，库保持版本 3。理由：文件备份（`trace.db.bak`）与重建换库的 `.bak` 约定冲突：`recover_swap` 见到 `.bak` 就会对账并删除它，升级后规范形式与备份的原样字符串不一致，会误删授权；文件复制还要处理 WAL（需先 checkpoint）。事务回滚已经足够，且不会留下第二份可能过期的副本。

步骤：
1. 映射：对 `sessions.project_path` 和 `file_touches.path` 的每个不同值算出 `Canon`。**调整（任务 2.2）：映射放在事务内算。** 规范化没有 IO，放在事务内的代价只是 CPU 时间，而放在事务外会与并发写入竞争，迁移后可能留下未规范化的新路径。
2. 立即事务（`BEGIN IMMEDIATE`），复查版本是 3，然后：
   a. 加列 `sessions.project_key`、`file_touches.path_key`、`project_access.project_key`、`project_access.project_path`，建索引；
   b. 用映射更新 `sessions.project_path/project_key`、`file_touches.path/path_key`；
   c. 授权：对每行算键，键相同的合并为一行（`granted_at_ms` 取最早，授权取并集），删除旧行，写入新行；
   d. 建视图 `session_projects`（见 D4）；
   e. 写版本号 4。
3. 提交。

迁移后 `project_access` 的行数可能减少（合并），这是预期的。

### D4 手动指定与未归属

- 新表 `session_project_assignments(source TEXT, source_session_id TEXT, source_path TEXT, project_key TEXT, project_path TEXT, assigned_at_ms INTEGER, PRIMARY KEY (source, source_session_id, source_path))`。
- 视图 `session_projects`：每个会话一行，`project_key` 为手动指定的键（若有），否则 `sessions.project_key`；`project_path` 同理。
- `sessions.project_path` 保存解析器给出的规范形式，手动指定 MUST NOT 改它。这一点只影响手动指定；迁移时的规范化是把 `sessions.project_path` 改成规范形式，不是手动指定。
- “已授权”判断、列表、串联查询全部经过视图，而不是 `sessions` 表。
- 未归属：视图里 `project_key` 为空的会话。
- 指定命令 `assign_session_project(source, session_id, source_path, project_path)`：先取 `swap_lock`，锁内 `recover_swap`（与 `with_trace_db` 一致；规格一致性 WARNING 4 的修订）；规范化目标路径，为空则返回错误（不留记录）；目标不需要已有会话或授权。空的 `project_path` 表示清除指定。
- 重建：指定表与授权一起复制到新库，复制时按新规则重算键；对账按键比较（见 D6）。

备选：直接改 `sessions.project_path`。不采用：会丢失解析器给出的归属，重建后找不回。

### D5 三种串联查询

`store::access` 提供，每个都只计入已授权项目（经视图按键过滤）：
1. `project_sessions(project_key, filter, page)`：某项目下所有来源的会话，按开始时间从新到旧。
2. `file_trail(path_key, modified_only, include_failed, page)`：某文件被哪些会话、哪些动作触达，跨来源合并，只含已授权项目的会话。N7 的 `file_history` 保留项目参数，内部调用同一查询并限定项目键。
3. `project_activity_between(project_key, from_ms, to_ms, page)`：某时间段内某项目的活动，按时间从新到旧。

未授权项目的数据不参与计数、排序和时间范围。排序不用相关度（N6 规则）。

### D6 授权与对账按键

- `AUTHORIZED_ONLY` 改为：`s.project_key IN (SELECT project_key FROM project_access)` 并经视图取键；它的定义在 `search.rs`，被 search、list、read_turns、read_session、file_history 共用，全部改为同一个定义。
- `set_project_access`：先规范化，再按键检查“已知项目”（视图里有会话，或已有授权），不只查 `sessions`。目标项目经手动指定后有会话，因此可以授权（与 D4 一致）。
- 撤销：按键删除，不论调用方传入哪种写法。
- 列出项目：按键连接，项目集合取自视图。
- 重建的复制与对账（`ingest.rs` 198–203）：只用键。复制前后的授权集合（按键）相同。显示路径不参与对账，因此重建时显示值变化不会导致授权丢失。
- `main.rs` 的 `set_project_mcp_access_core` 与 `list_trace_projects_core` 按键；它们的测试同步改。

### D7 MCP 行为与错误

- MCP 通过只读打开（`open_readonly`）访问库，它不迁移。库是版本 3 时返回 `UnsupportedVersion`，错误信息说明需要先打开桌面应用升级库；不返回“全部未授权”。
- 所有接收路径参数的工具（`project_activity` 的项目、`file_history` 的项目与文件、`search` 的项目过滤）的参数都经 `canonical` 后再比较。`read_session` 的 `source_path` 不经规范化：它是工具上一条结果原样给出的来源文件路径，规范化会破坏翻页与读取（规格一致性 WARNING 3 的修订；原因见 verification.md 3.4）。错误信息与此前相同。
- 响应里的项目路径显示 `display`。

### D8 写入时的规范化

- `write_session`（ingest.rs 约 557 行）：`project_path` 与 `project_key` 由 `canonical` 计算后写入。
- 文件触达写入（ingest.rs 约 627 行）：`path` 与 `path_key` 同样写入。
- 增量采集的 upsert 与重复会话（D6 的“跨文件重复只有一份有效”）：比较和去重用键。

## 完整调用点清单

| 位置 | 改动 |
|---|---|
| `schema.rs` 迁移与 `access::open_readonly` | 迁移（D3）；只读打开版本 3 时 `UnsupportedVersion`（D7） |
| `search.rs` `AUTHORIZED_ONLY`（171 行）及其 5 个调用点 | 按键、经视图（D6） |
| `search.rs` `project_path` 过滤（308 行）、`file_path` 过滤（326–328 行） | 按键（D5、D8） |
| `search.rs` 冒烟测试（约 987 行，直接授权 `sessions.project_path`） | 按键（D6） |
| `access.rs` `is_project_allowed`、`list_authorized_projects`、`read_session`、`file_history`、`list`、`search` | 参数规范化，按键（D5–D7） |
| `grants.rs` 设置、撤销、列出（35–74 行） | 按键（D6） |
| `ingest.rs` 写会话（约 557 行）、写触达（约 627 行） | 规范化写入（D8） |
| `ingest.rs` 重建复制与对账（约 178–203 行） | 按键（D6） |
| `ingest.rs` 与指定相关的锁（约 103–111 行） | 指定命令取 `swap_lock`（D4） |
| `main.rs` `set_project_mcp_access_core`、`list_trace_projects_core` 及测试 | 按键（D6） |
| `main.rs` 新命令 `assign_session_project` | 新增（D4） |

## Compatibility

- 库版本 3 到 4，旧版本应用不能打开新库（与 N6 一致）。
- 版本 4 的库被旧版 MCP 程序打开：旧版返回 `NewerVersion`，不误读。
- 现有命令名、参数、前端类型不变；新增一个命令。

## Regression Scope

- 采集（增量、重复、遮蔽）：写入路径改了，跑 N2、N5b、N6 的全部测试。
- 授权（N6 全部测试、重建中断恢复、并发迁移）：键变了，必须重跑。
- 检索（N5b）：`search` 的过滤改键，要跑。
- N7 的工具与协议测试、`mcp_pipe`、`mcp_panic`。
- 前端测试与构建。

## Rollback

- 代码：分支回退。
- 数据：迁移在事务里，失败回滚；成功后回退需要降级 SQL（写进 `trace-schema.md`），降级后授权键为规范形式，旧版本按原样比较时可能与旧写法不一致，降级说明里写明。

## Checkpoints

- CP1：`store/path.rs` 的规范化与测试（纯函数）；确认 D1，包括与提案的偏离。
- CP2：迁移与中断测试、夹具库的前后对照、授权合并测试；确认 D3。
- CP3：手动指定、三种串联查询、MCP 参数规范化、调用点清单全部改完；全量测试。

## Risks / Trade-offs

- 符号链接不合并：两个指向同一目录的路径仍是两个项目。已知限制，需用户确认。
- 大小写折叠按路径形式：Unix 上的 `C:`（不常见）被折叠，记为已知限制。
- 迁移需要扫描 `file_touches` 的不同路径：映射在事务外计算，事务里只做更新。冒烟测试（用户同意时，`CODETRAIL_SMOKE=1`）只输出耗时与数量。
- 相对路径保持相对：同一文件在不同来源若一个是相对、一个是绝对，不会合并。记为已知限制。

## 工程评审记录（2026-12-15，独立设计评审）

评审提出 12 条，已逐条核实：
1. 备份与 `recover_swap` 冲突：采纳，取消文件备份（D3）。
2. 对账按显示值：采纳，对账全部按键（D6）。
3. 相对路径未定义：采纳，相对路径只做词法规范化，不当作绝对路径（D1）。
4. 符号链接迁移时永久写入：采纳，取消符号链接解析（与提案偏离，待确认）。
5. `AUTHORIZED_ONLY` 未改：采纳（D6、调用点清单）。
6. 授权与列表仍按原值：采纳（D6）。
7. 指定与重建的互斥：采纳（D4）。
8. 事务里做 IO：采纳，映射在事务外算（D3）。
9. WAL 备份复制：随 1 一并取消。
10. UNC 与键规则：采纳，UNC 保留开头斜杠，键按路径形式（D1）。
11. 调用点不完整：采纳，补全清单。
12. MCP 版本 3 行为与参数遗漏：采纳（D7）。
另：`sessions.project_path` 是否被覆盖：说明清楚（D4）；写入规范化的位置：采纳（D8）。
未核对项：`search_units` 的全部定义；未发现项目列，FTS 不需要重建，实施时核对。

## Open Questions

- 符号链接不合并是否接受（与提案偏离，见上文）。
