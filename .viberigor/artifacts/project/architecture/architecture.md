# 架构

本文按代码的实际结构还原现状（依据：`src/**`、`src-tauri/src/main.rs`、`src-tauri/tauri.conf.json`、`package.json`、`README.md`）。历史原因无法从代码或文档确认的写“待确认”。

## 技术栈与选型

| 选择 | 理由 | 考虑过的其他方案 |
|---|---|---|
| Tauri 2 桌面应用 | README 核心特性写“体积小、性能高”；前端通过 `invoke` 调用 Rust 命令，可直接读本机文件和 SQLite | 待确认 |
| Rust 后端，全部在 `main.rs` | 读取本地数据库和文件系统由后端完成，前端不直接接触路径以外的系统能力（但文件命令接受任意路径，见接口契约） | 待确认 |
| rusqlite 0.31（`bundled`） | 以只读方式读取 Cursor、CodeBuddy 的 SQLite 数据库；`bundled` 表示自带 SQLite，不依赖系统库 | 待确认 |
| React 18 + TypeScript（strict）+ Vite 6 | 现有前端框架，`package.json` 与 `tsconfig.json` 体现 | 待确认 |
| Tailwind CSS 3 + 自定义 `dark-*` 色板 | README 写“深色主题”；`tailwind.config.js` 定义色板 | 待确认 |
| Recharts | 仪表盘图表 | 待确认 |
| zustand、@tanstack/react-router | **已声明但源码未使用**，现状是 `useState` 切换页面（见 `src/App.tsx`）。这是历史遗留的依赖，还是计划中的方案，待确认 | 待确认 |

## 模块

### 后端（`src-tauri/src/main.rs`，单文件 1648 行）

后端没有分模块，按功能分段放在同一文件中。逻辑上的模块如下：

| 模块（文件内分段） | 职责 | 依赖 | 对外提供 |
|---|---|---|---|
| 数据结构（`:9–91`） | 前后端共享的 serde 结构体 | serde | 被命令返回 |
| 辅助函数（`:95–116`） | `gen_id`、`now_ts`、`mod_time` | std | 内部使用 |
| 工具扫描（`:121–240`） | `scan_cursor`、`scan_codebuddy`、`scan_claude`：生成时间线条目 `AITimelineItem` | 文件系统、rusqlite | 命令（前端未调用，见未验证事项） |
| 工具状态与统计（`:242–444`） | `get_tools_status`、`get_stats` | 文件系统、rusqlite | 两个命令，被仪表盘和工具页使用 |
| 文件操作（`:446–527`） | `open_path`、`read_file_content`、`save_file_content`、`list_dir_contents` | 文件系统、系统命令 `open` | 四个命令，被工具页使用 |
| 活动日志（`:529–878`） | `get_activity_logs`：按 `tool_name` 分支（`Cursor` / `CodeBuddy` / `Claude Code`）汇总日志 | 文件系统、rusqlite | 命令，被工具页使用 |
| Cursor 对话（`:880–1072`） | `get_cursor_conversation_files`、`get_cursor_conversation_detail`：解析 `state.vscdb` 中的 composer 与 bubble | rusqlite | 两个命令，详情被工具页使用 |
| 项目扫描（`:1074–1332`） | `scan_project_for_tool`、`scan_project_data`：遍历用户项目目录 | 文件系统 | 命令，被工具页使用 |
| 单元测试（`:1333–1626`） | `#[cfg(test)]` 模块 | — | — |
| 入口（`main()`） | 注册插件、`AccessScope` 与 `IngestState` 两个状态、启动时的后台采集和 16 个命令 | tauri | 应用启动 |

`lib.rs` 只有注释，用于满足 `cdylib` 的 crate-type 要求，不含逻辑。

v2 起，新功能放在 `main.rs` 之外的子模块里，不依赖 Tauri，测试直接传入临时目录：

| 模块 | 职责 | 对外提供 |
|---|---|---|
| `trace/`（`model.rs`、`time.rs`、`claude_code.rs`） | 统一 Trace 模型；Claude Code 会话文件的发现与解析（N1、N3） | `TraceSession` 等类型、`discover_session_files_with_errors`、`parse_session_file` |
| `store/`（`mod.rs`、`schema.rs`、`ingest.rs`、`mask.rs`、`search_index.rs`、`search.rs`、`grants.rs`、`access.rs`） | 本地 Trace 库：建库、版本与迁移、按文件增量采集、跨文件有效份、入库遮蔽、删除并重建、采集状态（N2）；检索单元与全文索引的同步（`search_index`）、结构化查询与关键词检索（`search`，N5b，对 `store` 以外不可见）；项目授权的读写与全部项目列表（`grants`，N6，管理用）、只读的授权查询层（`access`，N6，N7 读库的唯一入口）。表结构与查询约定见 [trace-schema.md](trace-schema.md) | `ingest_root`、`rebuild`、`run_ingest`、`IngestState`、`grants::set_project_access`、`grants::list_projects`、`access::search`、`access::list` |

`main.rs` 里与库有关的只有 `trace_db_path`（经 Tauri 取 `app_local_data_dir`）、五个命令和启动时的后台采集。

### 前端（`src/`）

| 模块 | 职责 | 依赖 | 对外提供 |
|---|---|---|---|
| `main.tsx` | 挂载 React 根节点（`StrictMode`） | `App` | — |
| `App.tsx` | 布局；用 `useState<TabType>` 切换页面 | `Sidebar`、`Dashboard`、`Tools`、`Settings` | — |
| `components/Sidebar.tsx` | 导航按钮 | `types.ts` | — |
| `pages/Dashboard.tsx`（320 行） | 工具卡片、统计图表、活动趋势（模拟数据，见未验证事项） | `utils/tauri.ts`、`types.ts`、Recharts | — |
| `pages/Tools.tsx`（1181 行） | 工具列表、项目数据、活动日志、目录浏览、文件查看与编辑、Cursor 对话详情 | `utils/tauri.ts`、`types.ts` | — |
| `pages/Settings.tsx` | 本地 Trace 库的采集入口：最近一次结果、立即采集、删除并重建库（带确认层）；采集进行中每 2 秒查询一次状态 | `utils/tauri.ts`、`types.ts` | — |
| `types.ts` | 与 Rust 结构体对应的 TypeScript 类型 | — | 被页面导入 |
| `utils/tauri.ts` | 只重导出 `invoke`，是唯一的后端调用入口 | `@tauri-apps/api/core` | `invoke` |

`Tools.tsx` 体量最大，把列表、详情、文件查看、编辑、对话详情放在同一个组件中，没有拆分。这是现状，不在本阶段处理。

## 数据流

```
本机数据（只读）                 Rust 命令（main.rs）                  前端页面
~/.cursor/ai-tracking/*.db  ─┐
~/.cursor/plans             ─┤
~/.codebuddy/memery         ─┤   扫描、只读查询、解析 JSON/SQLite   ──invoke/JSON──>  Dashboard.tsx
CodeBuddy CN/automations.db ─┼──> 返回 serde 结构体                                   Tools.tsx
~/.claude（配置、CLAUDE.md）─┤                                                         │
<用户项目>/.cursor 等       ─┘                                                         ▼
                                                                                   React 状态，
文件系统（任意路径，读写）  <── read/save/list/open 命令 <── Tools.tsx 的文件视图    渲染
```

- **没有自己的持久化**：应用不写数据库，不缓存扫描结果。每次进入页面或点击“重新扫描”都重新读取本机数据。
- **写操作只有一个**：`save_file_content` 可以覆盖任意路径的文件，由工具页的编辑功能调用。
- **没有后台任务**：所有读取都由前端触发。

## 实体与关系

核心实体和它们之间的关系。术语定义见 [domain-model.md](domain-model.md)。

- **工具（Tool）**：三个固定值之一——`Cursor`、`CodeBuddy`、`Claude Code`。`ToolInfo`、`ToolStats` 各一条/工具；`ActivityLog.tool`、`ProjectToolData.tool_name` 都引用它。
- **项目（Project）**：由 `ProjectToolData.project_path` 标识。一个项目下有多条 `ProjectDataItem`，且按工具分组，即同一项目可以同时出现在多个工具下。
- **活动日志（ActivityLog）**：归属一个工具，可选地关联一个 `project_path` 和 `file_path`。
- **对话（Conversation）与消息（ConversationMessage）**：Cursor 的一个对话由 `conversation_id` 标识，包含多条消息（bubble），每条有 `msg_type`（1=用户，2=AI）。
- **文件（FileInfo）**：目录浏览的结果，与项目数据无关联。

## 接口契约

### 前端调用的命令

所有命令返回 `Result<T, String>`，错误字符串是中文文案，前端直接显示或打印。

| 命令 | 参数（前端写法） | 返回 | 调用方 |
|---|---|---|---|
| `get_tools_status` | 无 | `ToolInfo[]` | Dashboard、Tools |
| `get_stats` | 无 | `ToolStats[]` | Dashboard |
| `scan_project_data` | 无 | `ProjectToolData[]` | Tools |
| `get_activity_logs` | `{ toolName, limit }`，`toolName` 为工具显示名 | `ActivityLog[]` | Tools（`limit: 200`） |
| `get_cursor_conversation_detail` | `{ conversationId }` | `ConversationMessage[]` | Tools |
| `read_file_content` | `{ path }` | `string`（上限 10MB） | Tools |
| `save_file_content` | `{ path, content }` | `void` | Tools |
| `list_dir_contents` | `{ path }` | `FileInfo[]` | Tools |
| `open_path` | `{ path }` | `void` | Tools |
| `get_ingest_status` | 无 | `IngestStatus` | Settings |
| `ingest_now` | 无 | `IngestReport`；已有采集在进行或整次失败时返回错误 | Settings |
| `rebuild_trace_store` | 无 | `IngestReport`；失败时返回错误，原库不变 | Settings |
| `list_trace_projects` | 无 | `TraceProject[]`（项目路径、会话数、最近活动、是否允许 MCP 查询） | 无（N8 使用） |
| `set_project_mcp_access` | `project_path`、`allowed` | 无；不认识的项目、空路径返回中文错误；采集进行时可设置，只与重建换库的一小段互斥 | 无（N8 使用） |
| `assign_session_project` | `source`、`session_id`、`source_path`、`project_path`（空表示清除） | 无；无法规范化的目标返回中文错误；与重建换库互斥 | 无 |

参数对象用 camelCase，Tauri 自动对应 Rust 的 snake_case 参数名（如 `conversationId` → `conversation_id`）。这是现有调用的写法，`frontend.md` 也有要求。

### 已注册但前端未调用的命令

`scan_cursor`、`scan_codebuddy`、`scan_claude`、`get_cursor_conversation_files`。返回 `AITimelineItem[]` 或 `ActivityLog[]`，`AITimelineItem` 在 `types.ts` 中没有对应类型。

### 数据格式（前后端共享）

- 结构体派生 `Serialize, Deserialize`，字段名为 snake_case，与 `types.ts` 同名字段逐一对应（已逐个核对：`ToolInfo`、`ToolStats`、`FileInfo`、`ProjectDataItem`、`ProjectToolData`、`ConversationMessage`、`ActivityLog` 字段一致）。
- 字符串枚举只写在注释里，没有类型约束：`ProjectDataItem.item_type`（`config` / `plan` / `rules` / `memory` / `session` / `claude_md` / `other`）、`ActivityLog.log_type`（`ai_code` / `commit` / `conversation` / `memory` / `automation` / `claude_md` / `plan`）、`ConversationMessage.msg_type`（1 / 2）。
- **工具显示名是隐式主键**：后端的 `match`、`tool_name` 字段、前端的 `toolMeta` 键、`Dashboard` 的过滤条件（`s.tool_name === 'Cursor'`）都使用 `Cursor`、`CodeBuddy`、`Claude Code` 这三个字符串。改名需要同时改动后端多处和前端多处，没有常量统一。

### 外部依赖（不能随意改动）

- 本机 AI 工具的数据路径和表结构：`~/.cursor/ai-tracking/ai-code-tracking.db`（表 `ai_code_hashes`、`scored_commits`）、`~/Library/Application Support/CodeBuddy CN/automations/automations.db`（表 `automations`、`automation_runs`）、Cursor 的 `state.vscdb`。这些由外部工具决定，版本变化可能导致查询失败。`main.rs:947` 的错误文案已经承认“Cursor 版本更新后路径发生变化”。
- 系统命令 `open`（`main.rs:455`），只在 macOS 有效。

## 工程约定

- 目录：`src/`（前端）、`src-tauri/`（后端）、`.viberigor/`（工程体系）。
- 构建与检查命令：见 [overview.md](../context/overview.md) 的运行与构建一节，全部未运行过。
- 代码风格：前端沿用现有写法（函数组件、Tailwind 工具类、相对路径导入）；后端中文错误文案，`Result<T, String>`。
- 没有 Lint、格式化配置和 CI。
- 提交信息格式：`<类型>: <中文描述>`。

## 测试策略

| 层 | 覆盖 | 运行方式 | 状态 |
|---|---|---|---|
| Rust 单元测试 | 15 个 `#[test]`（`main.rs:1333`）。多数断言结构体字段或 `Vec` 操作（如 `test_truncate_logs` 测试的是本地 `Vec::truncate`，不是命令）；`test_get_tools_status_cursor_not_installed`、`test_cursor_conversation_detail_error_messages` 涉及真实命令，但未逐个核对其断言内容 | `cargo test --manifest-path src-tauri/Cargo.toml` | 未运行 |
| 前端 | 无 | — | — |
| 集成 / 端到端 | 无 | 人工：`npm run tauri dev` 后操作页面 | 未做 |
| 解析逻辑（SQLite 查询、日志拼装、项目扫描） | 基本无覆盖 | — | — |

阶段 3 的测试基线会评估哪些关键模块需要补特征测试。

## MCP 程序（N7，v2）

本节记录 N7 之后的结构；上文的单文件后端描述是 v1 的现状，v2 的 `store`、`trace`、`security` 已经拆成模块（见 `src-tauri/src/`）。

- **拆库**：`src-tauri` 同时是库（`code_trail_lib`，声明 `security`、`trace`、`store`、`mcp` 四个模块）和两个二进制：`code-trail`（桌面应用，`src/main.rs`）和 `codetrail-mcp`（`src/bin/codetrail-mcp.rs`，只调 `mcp::run`）。`Cargo.toml` 里 `default-run = "code-trail"`，所以 `cargo run`、`npm run tauri dev` 仍然启动桌面应用。
- **`mcp` 模块**：`protocol`（stdio 上按行的 JSON-RPC、旧代握手和新代无握手两种形态、`ping`、`tools/*`）、`format`（响应长度预算、时间、游标、截断）、`tools`（五个只读工具）、`mod.rs` 的 `run`（命令行）。
- **只读与授权边界**：MCP 的源码只能经 `store::access` 读库（`access::open_readonly` 只读打开、每次工具调用一个新连接、响应写出前已关闭）；`mcp/guard.rs` 的测试扫描 `src/mcp/`（不含 `guard.rs` 和名为 `tests` 的目录）和 `src/bin/`，不允许引用 `store::grants`、`store::search`、写库或不带授权条件的查询。授权在库里：`project_access` 表，有一行就是已授权。
- **进程与库的关系**：`codetrail-mcp` 是独立进程，和桌面应用同时运行时靠 SQLite 的 WAL 互不阻塞；桌面应用“删除并重建库”换库时每次调用重新打开，所以撤销授权和换库对下一次调用立即生效。
- **使用与限制**：见 `docs/mcp-setup.md`。

## 兼容约束与已确认的决策

- **只读访问外部数据库**：所有 SQLite 访问都用 `SQLITE_OPEN_READ_ONLY`，这是现有代码的行为，不得改成写入。
- **MCP 程序只能读已授权项目**：`codetrail-mcp` 经 `store::access` 读本地库，不引用授权管理和不带授权的查询（由 `mcp/guard.rs` 的测试把关）；不得为它放宽文件读取的允许范围。
- **工具显示名不得随意改动**：它是跨前后端的隐式主键（见接口契约）。
- **命令名与参数名**：前端直接调用，改名或改参数必须同时改 `Dashboard.tsx` / `Tools.tsx` 和 `main.rs`。
- **文件命令的路径范围**：`read_file_content`、`save_file_content`、`list_dir_contents`、`open_path` 没有路径限制，已在 `project.md` 记录。扩大能力前必须先在设计中写明范围。
- **已确认的决策 ADR**：本阶段没有找到可从代码或文档确认的重要决策，因此没有写 ADR。`architecture/decisions/` 目录暂不创建。

## 待确认（需要用户回答）

1. `scan_codebuddy` 与 `get_stats` / `get_activity_logs` 对 CodeBuddy 记忆目录的拼写不一致（`memory` vs `memery`），哪个是真实路径？
2. `ToolStats` 的 `session_count` / `action_count` 对不同工具含义不一致（见 domain-model.md），是否要统一？
3. `Dashboard.tsx` 中的“活动趋势”是模拟数据（`Math.random()`），是临时占位还是应当接真实数据？
4. `zustand`、`@tanstack/react-router` 是否保留？
5. 声明 `react` / `react-dom` 的方式（见 overview 未验证事项 1）。
