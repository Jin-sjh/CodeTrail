# 领域术语表

术语按代码中的实际含义整理。“代码含义”指源码或注释中的定义；标 **含义不一致** 的术语在不同工具下指的东西不同，需要用户确认后再统一。

依据：`src-tauri/src/main.rs`（结构体与统计逻辑）、`src/types.ts`、`src/pages/*.tsx`、`README.md`。

## 工具与数据来源

| 术语 | 定义（代码含义） | 代码位置 | 备注 |
|---|---|---|---|
| AI 编程工具（工具） | 被追踪的 AI 编程软件。当前只有三个：`Cursor`、`CodeBuddy`、`Claude Code` | `main.rs:247–263`，`Tools.tsx:505–521` | 显示名即标识，见下文“工具显示名” |
| 工具显示名 | 工具的字符串标识，兼作显示文字。后端 `match`、`tool_name` 字段和前端 `toolMeta` 键都用它 | 多处 | 改名须同时改前后端 |
| 工具状态（ToolInfo） | 某个工具是否安装（`status`：`found` / `not_found` / `error`）、版本、数据路径、条目数 | `main.rs:10`，`types.ts:1` | — |
| 工具统计（ToolStats） | 某个工具的 `session_count`、`action_count`、`memory_count`、`last_active` | `main.rs:30`，`types.ts:9` | 各工具的计数口径不同，见下文 |
| 项目（Project） | 用户机器上的一个代码目录，由 `project_path` 标识 | `ProjectToolData` | 同一项目可在多个工具下出现 |
| 项目数据项（ProjectDataItem） | 项目目录里某个工具的配置、规则、计划、记忆、会话或 CLAUDE.md 文件 | `main.rs:48` | `item_type` 取值见下文 |
| 活动日志（ActivityLog） | 工具产生的一条记录，如 AI 代码变更、提交评分、对话、记忆、自动化规则、CLAUDE.md、计划 | `main.rs:80` | `log_type` 取值见下文 |
| 时间线条目（AITimelineItem） | 旧的扫描结果结构，只被未被前端调用的 `scan_*` 命令返回 | `main.rs:19` | **与 ActivityLog 功能重叠，待确认是否保留** |
| 文件信息（FileInfo） | 目录浏览时的一个文件或子目录 | `main.rs:39` | 与项目无关 |

## 会话、动作与记忆（统计口径）

这三个词在 `ToolStats` 中出现，但各工具的数据源不同，**含义不一致**。

| 术语 | Cursor | CodeBuddy | Claude Code |
|---|---|---|---|
| 会话（session_count） | 不同 `conversationId` 的数量（`ai_code_hashes`，`source='composer'`） | `automation_runs` 的行数（自动化运行记录） | 恒为 0，未统计 |
| 动作（action_count） | `scored_commits` 的行数（提交评分记录） | `automations` 的行数（自动化规则） | `.claude/settings.local.json` 的个数（配置文件） |
| 记忆（memory_count） | 恒为 0，未统计 | `~/.codebuddy/memery` 下 `.md` 文件数 | 搜索目录中的 `CLAUDE.md` 个数 |
| 最后活跃（last_active） | `ai_code_hashes.createdAt` 最大值（毫秒换算成秒） | `automation_runs.created_at` 最大值（毫秒换算成秒） | 上面几类文件的修改时间最大值 |

**含义不一致**：
- “动作”在 Cursor 下是提交评分，在 CodeBuddy 下是自动化规则，在 Claude Code 下是配置文件。
- “会话”在 CodeBuddy 下是自动化运行，不是对话。
- “记忆”在 CodeBuddy 下是记忆文件，在 Claude Code 下是 `CLAUDE.md`。

## 项目数据项类型（ProjectDataItem.item_type）

代码注释给出的取值：`config`、`plan`、`rules`、`memory`、`session`、`claude_md`、`other`。

| 取值 | 含义 |
|---|---|
| `config` | 工具的配置文件，如 `.claude/settings.local.json` |
| `plan` | 计划文件，如 Cursor 的 `.cursor/plans` |
| `rules` | 规则文件，如 `.cursorrules` |
| `memory` | 记忆文件 |
| `session` | 会话文件 |
| `claude_md` | 项目根或子目录中的 `CLAUDE.md` |
| `other` | 其他 |

## 活动日志类型（ActivityLog.log_type）

代码注释给出的取值：`ai_code`、`commit`、`conversation`、`memory`、`automation`、`claude_md`、`plan`。

| 取值 | 含义 |
|---|---|
| `ai_code` | AI 生成代码的记录（Cursor `ai_code_hashes`） |
| `commit` | 提交评分（Cursor `scored_commits`） |
| `conversation` | 对话（Cursor composer） |
| `memory` | 记忆条目 |
| `automation` | 自动化规则或运行（CodeBuddy） |
| `claude_md` | CLAUDE.md 文件（Claude Code） |
| `plan` | 计划文件 |

`ActivityLog.extra` 是 JSON 字符串，内容取决于 `log_type`，代码中没有统一的 schema。

## 对话（Cursor）

| 术语 | 定义（代码含义） | 代码位置 | 备注 |
|---|---|---|---|
| 对话（conversation） | Cursor 的一次 composer 会话，由 `conversation_id`（即 composer key）标识 | `main.rs:933` | 与“会话（session_count）”的口径不同：统计时按 `conversationId` 去重 |
| 气泡（bubble） | 对话中的一条消息，由 `bubble_id` 标识 | `main.rs:68` | — |
| 消息（ConversationMessage） | 气泡的前端展示结构，包含 `msg_type`、`text`、`model`、`is_agentic`、`file_paths` | `main.rs:68`，`types.ts:56` | — |
| 消息类型（msg_type） | `1` 为用户，`2` 为 AI，其他值未定义 | `main.rs:70` | 用整数而非枚举 |
| 代理模式（is_agentic） | 该消息是否为 agent 模式生成，可空 | `main.rs:73` | — |
| 涉及文件（file_paths） | 与该消息关联的文件路径 | `main.rs:74` | — |

## 其他

| 术语 | 定义（代码含义） | 备注 |
|---|---|---|
| CLAUDE.md | Claude Code 的项目指令文件。应用把它当作一种项目数据项和统计对象 | 与本仓库的 `CLAUDE.md` 是同一种文件 |
| 工作区 / 搜索目录 | Claude Code 统计时扫描的固定目录：`~/coding`、`~/Desktop`、`~/Documents`、`~/Projects`、`~/WorkBuddy`、`~/Downloads`，各目录下一级和二级子目录 | 硬编码在 `main.rs:387–394`，**待确认是否应做成可配置** |
| 数据路径（data_path） | 工具的数据根目录，展示在工具管理页 | — |
| 时间戳 | 统一用秒级 Unix 时间（`i64`）；Cursor 数据库里的毫秒值在 `get_stats` 中换算 | 个别位置是否统一，待阶段 3 核对 |

## 待确认（需要用户回答）

1. 三个工具的“会话 / 动作 / 记忆”是否要统一定义？还是各自保留口径，只在界面上区分？
2. `AITimelineItem` 与 `ActivityLog` 是否重复？未被前端使用的 `scan_cursor`、`scan_codebuddy`、`scan_claude` 是否保留？
3. Claude Code 的搜索目录是否应该可配置？
4. “工具显示名”作为隐式主键，是否要改成稳定的内部标识（如 `cursor`、`codebuddy`、`claude_code`）加显示名映射？这会影响接口契约，需要用户决定。
