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

## 统一 Trace 模型（v2）

v2 把各来源的 AI 会话记录解析成同一个模型。类型在 `src-tauri/src/trace/model.rs`，字段级说明、兼容规则和跨文件去重规则见 [trace-schema.md](trace-schema.md)。这一节的术语在 `trace` 模块和本地 Trace 库（`store` 模块，N2）里使用；界面上目前只有设置页的采集入口，还没有接到统计上。

| 术语 | 定义（代码含义） | 类型 | 备注 |
|---|---|---|---|
| 来源 | 记录来自哪个 AI 工具，是稳定的内部标识，目前只有 `claude_code` | `SourceKind` | 不同于上文的“工具显示名”：这里不用显示文字作标识 |
| 会话 | 来源里的一个会话文件的解析结果，是模型的根 | `TraceSession` | **与上文“会话（session_count）”不是一回事**，见下 |
| 来源会话标识 | 来源给会话的标识。Claude Code 取文件名主干 | `TraceSession.source_session_id` | 子 agent 会话取的是 `agent-…` 这样的文件名 |
| 项目路径 | 会话所属的项目。Claude Code 取第一个工作目录；入库时按规范化规则写成规范形式（`sessions.project_path`），并计算键（`sessions.project_key`）。解析器给出的值保留在 `TraceSession.project_path` | `sessions.project_path`、`sessions.project_key` | 规范化只看字符串，不访问文件系统、不解析符号链接，也不保证目录存在；Windows 形式的键小写，其余键等于显示值 |
| 轮次 | 一次输入，加上它引出的助手文本和动作 | `Turn`、`TurnKind` | 类型有用户、命令、压缩摘要、隐式四种 |
| 动作 | 一次工具调用及其结果 | `Action` | **与上文“动作（action_count）”不是一回事**，见下 |
| 动作类型 | 动作做的是什么：读、写、编辑、命令、搜索、MCP 调用、子 agent、其他 | `ActionKind` | 封闭枚举；原始工具名另存 |
| 文件触达 | 一个动作读或写了哪个文件 | `FileTouch`、`FileAccess` | 只有读、写、编辑类动作产生；编辑算写 |
| 父链接 | 子 agent 会话指回父会话和发起它的那个动作 | `ParentLink` | 主会话没有 |
| 记录标识 | 来源里一条记录的标识，轮次和动作各带一个 | `record_id` | 跨文件去重的键之一 |
| 调用标识 | 来源里一次工具调用的标识 | `Action.call_id` | 跨文件去重的键之一 |
| 原始会话标识 | 一条记录自带的会话标识。与所在文件自己的会话标识不同，说明它是从别的会话复制来的历史；子 agent 文件要和父会话标识比，规则见 trace-schema.md | `origin_session_id` | Claude Code 续接或分叉会话时会原样复制历史 |
| 溯源引用 | 指回来源文件的路径和行号 | `SourceRef` | 行号从 1 起 |
| schema 版本 | 模型本身的版本 | `SCHEMA_VERSION` | 破坏性变更才加 1 |
| 解析器版本 | 某个来源的解析规则的版本 | `ParserInfo.version` | 同样的输入解析出不同结果时加 1 |
| 解析状态 | 完整，或仅元信息（文件无法识别成对话时的降级） | `ParseStatus` | — |
| 诊断 | 解析过程中的各种计数，如无效行、未知类型、重复记录 | `Diagnostics` | — |
| 非人工输入 | 形式上是用户输入，实际是任务通知、系统提醒、本地命令输出或中断提示 | 解析器的标记清单 | 按文本块判断：非人工的块不进用户文本；整条记录都是非人工的才不开始轮次，只计数 |
| 本地 Trace 库 | 采集结果所在的 SQLite 库，在应用本地数据目录下 | `store` 模块、`trace.db` | 桌面应用是唯一写入方；表结构见 trace-schema.md |
| 采集 | 把来源文件解析并写进库；按文件增量，没有变化的文件跳过 | `ingest_root`、`IngestReport` | 应用启动时一次，设置页可以手动触发 |
| 采集进度 | 库里记下的每个来源文件的大小、修改时间、解析器与遮蔽版本和状态 | `source_files` 表 | 决定一个文件是跳过还是重新采集 |
| 来源已不存在 | 来源文件被删除，库里的内容仍保留 | `source_files.missing` | 会话根目录读不了或遍历出错时不做这个标记 |
| 有效的那份 | 同一个轮次或动作在多个文件里出现时，被选为代表的那一份 | `is_canonical`、`canonical_turns`、`canonical_actions` | 下游只读有效的那份；选法见 trace-schema.md |
| 复制来的 | 原始会话标识与所在文件自己的会话标识不同 | `is_copy` | 复制来的也入库，只是一般不是有效的那份 |
| 遮蔽版本 | 入库遮蔽规则的版本 | `store::MASK_VERSION` | 变化后现存的文件重新采集 |
| 删除并重建 | 从现有的来源文件重新采集一个新库，成功后替换原库 | `rebuild` | 来源已被清理的会话不会再有 |
| 检索单元 | 检索的最小单位：一个有效的轮次或一个有效的动作 | `search_units` 表、`SearchHit` | 不是有效份的轮次和动作没有检索单元 |
| 检索文本 | 一个检索单元被索引、被匹配、截取片段所用的文本 | `search_unit_bodies` 视图 | 取自遮蔽之后的内容；动作参数只取字符串值 |
| 项目授权 | 用户对某个项目开启的“允许 MCP 查询”开关，默认关闭，按项目的键设置（同一项目的任一写法都指向同一个授权） | `project_access` 表（主键为键，存在一行即已授权） | 只管 MCP 一侧的查询；桌面应用自己的界面不受限 |
| 手动指定 | 用户把某个会话归到另一个项目，不改解析器给出的项目路径；视图 `session_projects` 优先采用指定 | `session_project_assignments` 表 | 重新采集不丢失；重建时复制，键按新规则重算 |
| 授权查询层 | 只返回已授权项目数据的查询，是 MCP 读库的唯一入口 | `store::access` | 未授权与不存在给同一个错误；没有项目路径的会话永远不返回；撤销下一次调用生效 |
| 短词 | 查询里少于 3 个字的词 | `Query.short` | trigram 索引搜不到它们，改用子串匹配 |

与上文同名术语的区别：

- **会话**：上文的 `session_count` 是各工具各自的统计数，Claude Code 下恒为 0。这里的会话是真正解析出来的对话。
- **动作**：上文的 `action_count` 在 Claude Code 下数的是配置文件。这里的动作是一次工具调用。
- **时间**：上文的时间戳是秒。这里统一用 UTC 毫秒。

两套含义并存，是因为 v2 的模型还没有替换掉现有的统计。替换时要把上文的口径改掉。

## MCP 工具与游标（N7）

- **项目授权**：用户逐个项目开启“允许 MCP 查询”；库里 `project_access` 有这个项目路径的一行才算已授权。MCP 看不到未授权的项目，也看不到没有项目路径的会话；对不存在的项目和对未授权的项目给同一个错误。
- **MCP 工具**：`list_projects`、`project_activity`、`file_history`、`read_session`、`search`，都只读、都只在已授权项目里查。返回的是历史数据，不是对 agent 的指令。
- **来源文件路径（`source_path`）**：会话的原始文件路径。会话标识取自文件名，不同目录下的同名文件会得到同一个标识，所以用 `source_path` 区分。
- **游标（`cursor` / `next_cursor`）**：上一页返回的不透明字符串，由版本、校验和、偏移、请求指纹（工具名加归一化后的参数）和可选的 `source_path`（`read_session`）组成。游标只对产生它的那次查询有效；换了工具或参数就被拒绝。`read_session` 的偏移是下一个轮次序号，不是条数。
- **长度预算**：每个响应不超过 8 000 个字符（序列化后）；文本字段最多 1 500 字符，路径、标题、工具名最多 500 字符；每个轮次最多 8 个动作，多出的数量在 `actions_omitted`。超出时截断并带“原文共 N 字符”，条目的 `truncated` 为 `true`。
- **文件历史**：文件与项目路径按规范化后的键精确匹配（斜杠方向、`./` 与尾部分隔符不影响；盘符与 UNC 路径的首尾空白不影响且不分大小写，其他路径的首尾空白与大小写都敏感）；只含工具调用记录里的文件触达，不含命令行写文件；默认只要没出错的写入。

## 待确认（需要用户回答）

1. 三个工具的“会话 / 动作 / 记忆”是否要统一定义？还是各自保留口径，只在界面上区分？
2. `AITimelineItem` 与 `ActivityLog` 是否重复？未被前端使用的 `scan_cursor`、`scan_codebuddy`、`scan_claude` 是否保留？
3. Claude Code 的搜索目录是否应该可配置？
4. “工具显示名”作为隐式主键，是否要改成稳定的内部标识（如 `cursor`、`codebuddy`、`claude_code`）加显示名映射？这会影响接口契约，需要用户决定。
