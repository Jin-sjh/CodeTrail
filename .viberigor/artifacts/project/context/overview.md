# 项目概况

每条信息标明来源；没有验证过的放进最后一节，不混在前面。

依据范围：`README.md`、`package.json`、`src/**`、`src-tauri/**`、`.viberigor/rules/` 与 `.viberigor/workflow/`。本次只读代码，没有安装依赖、没有运行任何构建或测试命令。

## 项目是什么

CodeTrail 是一款 Tauri 2 桌面应用，读取用户本机 AI 编程工具（Cursor、CodeBuddy、Claude Code）的本地数据，做使用统计、活动日志和项目数据的可视化与文件管理。面向开发者本人使用。（依据：`README.md` 项目简介、`src-tauri/src/main.rs` 中读取的 `~/.cursor`、`~/.codebuddy`、`~/.claude` 路径）

## 技术栈

| 类别 | 使用的技术与版本 | 依据（文件或命令） |
|---|---|---|
| 桌面框架 | Tauri 2（`tauri` 2，`tauri-plugin-shell` 2，`@tauri-apps/cli` ^2.0.0） | `src-tauri/Cargo.toml`、`package.json` |
| 后端语言 | Rust edition 2021；依赖 serde、walkdir、dirs、rusqlite 0.31（bundled）、chrono、anyhow、tokio | `src-tauri/Cargo.toml` |
| 前端框架 | React（`react` 未在 `package.json` 声明，见未验证事项）；TypeScript（`tsconfig.json` 开启 strict） | `src/main.tsx`、`src/pages/*.tsx`、`package.json` devDependencies（`typescript` ^5.6.0） |
| 构建 | Vite 6（`vite` ^6.0.0，`@vitejs/plugin-react` ^4.3.0） | `package.json`、`vite.config.ts` |
| 样式 | Tailwind CSS 3（`tailwindcss` ^3.4.0）+ PostCSS + Autoprefixer；自定义 `dark-*` 色板 | `package.json`、`tailwind.config.js`、`postcss.config.js` |
| 图表与图标 | Recharts ^2.15.0；lucide-react ^0.462.0 | `package.json`、`src/pages/Dashboard.tsx` |
| 状态管理 / 路由 | zustand ^5.0.0、@tanstack/react-router ^1.0.0 **已声明但源码未使用**，页面切换用 `useState`（见 `src/App.tsx`） | `package.json`；`src/App.tsx` |
| 本地数据库 | rusqlite，以只读方式打开 Cursor 与 CodeBuddy 的 SQLite 文件 | `src-tauri/src/main.rs` 中 `SQLITE_OPEN_READ_ONLY` |

## 目录与代码地图

| 路径 | 职责 | 入口或关键文件 |
|---|---|---|
| `src/main.tsx` | 前端入口，挂载 `App` | `src/main.tsx` |
| `src/App.tsx` | 布局与页面切换（仪表盘 / 工具管理 / 设置占位） | `src/App.tsx` |
| `src/components/Sidebar.tsx` | 侧边导航 | `src/components/Sidebar.tsx` |
| `src/pages/Dashboard.tsx`（320 行） | 仪表盘：工具状态与统计图表 | 调用 `get_tools_status`、`get_stats`（:66–67） |
| `src/pages/Tools.tsx`（1181 行） | 工具管理：工具与项目数据、活动日志、目录浏览、文件读写、Cursor 对话详情 | 调用见下表 |
| `src/types.ts` | 前后端共享数据形状（与 Rust 结构体逐字段对应，snake_case） | `src/types.ts` |
| `src/utils/tauri.ts` | 只重导出 `invoke`，是前端调用后端的唯一入口 | `src/utils/tauri.ts` |
| `src-tauri/src/main.rs`（1648 行） | 全部后端逻辑：数据结构、13 个 `#[tauri::command]`、路径与数据库读取、内嵌单元测试 | `main()`（:1628）、`generate_handler!`（:1631） |
| `src-tauri/src/lib.rs` | 仅为满足 `cdylib` 要求的占位，逻辑都在 `main.rs` | `src-tauri/src/lib.rs` |
| `src-tauri/tauri.conf.json` | 窗口（1400×900，最小 1000×700）、开发与构建命令、打包目标（dmg） | `src-tauri/tauri.conf.json` |
| `src-tauri/icons/` | 应用图标 | — |
| `src-tauri/src/main.rs.bak` | 历史遗留文件，未被引用，规则要求不动 | `.viberigor/rules/project.md` |
| 根目录 `QA_TEST_REPORT*.md`、`figma-flow-visualization.html`、`tsconfig.tsbuildinfo` | 历史遗留文件，与代码运行无关，规则要求不动 | `.viberigor/rules/project.md` |

### 后端命令清单（`main.rs` 中 `generate_handler!` 注册的 13 个）

| 命令 | 行号 | 作用 | 前端是否直接调用（依据 grep 的 `invoke('…')`） |
|---|---|---|---|
| `scan_cursor` | 121 | 扫描 `~/.cursor` 的 plans 与 ai-tracking 数据库 | 未找到调用 |
| `scan_codebuddy` | 160 | 扫描 `~/.codebuddy/memory` | 未找到调用 |
| `scan_claude` | 206 | 扫描 `~/.claude` | 未找到调用 |
| `get_tools_status` | 241 | 各工具是否安装、版本、数据路径、条目数 | Dashboard、Tools |
| `get_stats` | 273 | 各工具的会话数、动作数、记忆数、最近活动时间 | Dashboard |
| `open_path` | 446 | 调用系统 `open` 打开路径（macOS 行为） | Tools |
| `read_file_content` | 462 | 读取任意路径文件内容 | Tools |
| `save_file_content` | 487 | 写入任意路径文件 | Tools |
| `list_dir_contents` | 500 | 列出任意目录内容 | Tools |
| `get_activity_logs` | 531 | 按工具汇总活动日志（Cursor 数据库、CodeBuddy、Claude 等） | Tools |
| `get_cursor_conversation_files` | 880 | 读取 Cursor 对话关联的文件记录 | 未找到调用 |
| `get_cursor_conversation_detail` | 933 | 读取 Cursor `state.vscdb` 中的对话消息 | Tools |
| `scan_project_data` | 1262 | 扫描用户项目目录下各工具的配置、规则、计划、记忆、会话文件 | Tools |

## 运行、构建与测试

| 目的 | 命令 | 实际运行结果 |
|---|---|---|
| 安装依赖 | `npm install` | 未运行（当前工作区没有 `node_modules`） |
| 前端开发服务 | `npm run dev`（端口 1420） | 未运行 |
| 前端构建（含类型检查） | `npm run build`（即 `tsc -b && vite build`） | 未运行 |
| 桌面应用开发 | `npm run tauri dev` | 未运行 |
| 桌面应用打包 | `npm run tauri build` | 未运行 |
| Rust 检查 | `cargo check --manifest-path src-tauri/Cargo.toml` | 未运行（没有 `src-tauri/target`） |
| Rust 单元测试 | `cargo test --manifest-path src-tauri/Cargo.toml`（推断，未验证） | 未运行。`main.rs` 第 1333 行起有 `#[cfg(test)] mod tests`，共 15 个 `#[test]` |
| 前端测试 / Lint | 无 | 项目没有配置 |

## 核心业务链路

以下链路均由读代码得出，未运行验证。

1. **启动**：`main()`（`main.rs:1628`）注册 `tauri_plugin_shell` 与 13 个命令 → 窗口加载 `index.html` → `main.tsx` 挂载 `App` → 默认显示 Dashboard。
2. **仪表盘**：`Dashboard.tsx` 在 `useEffect` 中调用 `get_tools_status`（`main.rs:241`）和 `get_stats`（`main.rs:273`）→ 后端用 `dirs::home_dir()` 找到 `~/.cursor/ai-tracking/ai-code-tracking.db`、`~/.codebuddy/memery`、`~/.claude` 等路径，以只读方式查询 SQLite → 返回 `ToolInfo[]`、`ToolStats[]` → 渲染统计卡片与 Recharts 图表。
3. **工具管理页的数据**：`Tools.tsx` 依次调用
   - `get_tools_status`：工具列表；
   - `scan_project_data`（`main.rs:1262`）：遍历项目目录，`scan_project_for_tool`（`main.rs:1074`）识别每个项目下的 `.cursor`、`.cursorrules`、`.claude/settings.local.json` 等，返回 `ProjectToolData[]`；
   - `get_activity_logs`（`main.rs:531`）：按工具（Cursor、CodeBuddy、Claude）汇总日志，返回 `ActivityLog[]`。
4. **Cursor 对话详情**：`Tools.tsx:364` 调用 `get_cursor_conversation_detail`（`main.rs:933`）→ 读取 `~/Library/Application Support/Cursor/User/globalStorage/state.vscdb`（路径在 `main.rs:936` 推断为 macOS 路径）→ 解析 composer 与 bubble 记录 → 返回 `ConversationMessage[]`。
5. **文件操作**：`Tools.tsx` 通过 `list_dir_contents`（`:293`）、`read_file_content`（`:314`）、`save_file_content`（`:332`）、`open_path`（`:286`）直接访问前端给出的任意路径，没有范围限制（已在 `project.md` 安全一节记录）。
6. **设置页**：`App.tsx` 中只有“开发中”占位，没有业务逻辑。

前端与后端之间只通过 `invoke` 通信，返回类型由 `src/types.ts` 手工声明，没有生成机制。

## 外部依赖

- **本机 AI 工具数据（只读）**：`~/.cursor/ai-tracking/ai-code-tracking.db`、`~/.cursor/plans`、`~/.codebuddy/memery`、`~/.codebuddy/memory`、`~/.claude`、`<项目>/.cursor`、`<项目>/.cursorrules`、`<项目>/.claude/settings.local.json`、Cursor 的 `state.vscdb`。
- **系统命令**：`open_path` 调用 `open`（`main.rs:455`），只在 macOS 上有效；`tauri.conf.json` 打包目标只有 `dmg`。
- **网络服务**：代码中未发现网络请求。
- **环境变量**：未发现项目自定义的环境变量读取。`.env*` 已被 `.gitignore` 忽略。

## 未验证事项

1. **依赖声明不完整**：`package.json` 的 `dependencies` 中没有 `react` 和 `react-dom`，但源码直接 `import` 它们。`package-lock.json` 中存在 `node_modules/react` 与 `node_modules/react-dom`（行 2861、2871），推测是 `recharts` 的 peerDependencies 被 npm 自动装入。需要 `npm install` 后确认，并判断是否应显式声明。
2. **未使用的依赖**：`zustand`、`@tanstack/react-router` 已声明，但 `src/` 中没有引用；README 中的“状态管理 Zustand”“路由 TanStack Router”与实际不符。
3. **README 目录结构过期**：README 写有 `public/`，但仓库中不存在该目录；README 写有 `utils/` 工具函数，实际只有 `tauri.ts` 一个文件。
4. **Rust 测试与项目规则不一致**：`.viberigor/rules/project.md` 与 `engineering.md` 写“项目没有测试”，但 `main.rs` 内有 15 个单元测试。需要运行 `cargo test` 确认它们是否通过。
5. **路径拼写不一致（疑似缺陷）**：`scan_codebuddy` 使用 `~/.codebuddy/memory`（`main.rs:162`），而 `get_stats`（`:331`）和 `get_activity_logs`（`:665`）使用 `~/.codebuddy/memery`，两处不一致。`main.rs:665` 的注释写明“原始拼写是 memery”。哪一个是真实路径需要对照本机数据确认。按工程流程属于范围外问题，待用户决定是否记入 `.viberigor/issues.md`。
6. **未被前端调用的后端命令**：`scan_cursor`、`scan_codebuddy`、`scan_claude`、`get_cursor_conversation_files` 注册在 `generate_handler!` 中，但 `src/` 中没有直接调用。可能是未接入的功能，也可能是动态调用，需要再核对。
7. **平台限制**：`open_path` 硬编码为 macOS 的 `open`，但 `README` 和 Tauri 配置未说明只支持 macOS；Cursor 对话详情的路径也像是 macOS 路径。Windows 上的行为未知。当前开发环境是 Windows 11。
8. **安全**：`read_file_content`、`save_file_content`、`list_dir_contents`、`open_path` 接受任意路径，已在规则中记录，但未做任何范围限制。
9. **构建状态未知**：`npm run build`、`cargo check`、`cargo test` 都没有实际运行过，不能确认当前代码能否编译。
10. **历史遗留文件**：`src-tauri/src/main.rs.bak`、`tsconfig.tsbuildinfo`、根目录 QA 报告、`figma-flow-visualization.html` 仍被版本控制，未引用，按规则不动。
