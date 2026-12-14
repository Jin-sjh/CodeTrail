# Trace 数据模型（schema 版本 1）

统一 Trace 模型是 CodeTrail v2 各部分共用的契约：各来源的解析器产出它，入库（N2）、串联（N5）、MCP（N7）读取它。

- 类型定义：`src-tauri/src/trace/model.rs`。改类型时同时改本文档。
- 设计依据：`.viberigor/changes/archive/2026-12-11-add-trace-model-and-claude-code-parser/design.md`。
- 行为规格：`.viberigor/specs/trace-model/`、`.viberigor/specs/claude-code-ingest/`（本需求交付时同步）。

## 概念

| 概念 | 类型 | 含义 |
|---|---|---|
| 来源 | `SourceKind` | 数据来自哪个 AI 工具。稳定标识，目前只有 `claude_code` |
| 会话 | `TraceSession` | 来源里的一个会话文件的解析结果，是模型的根 |
| 项目 | `TraceSession.project_path` | 会话所属的项目路径。现在只是会话上的一个字段，不是独立实体；项目身份由 N5 的路径规范化规则来定 |
| 轮次 | `Turn` | 一次输入，加上它引出的助手文本和动作 |
| 动作 | `Action` | 一次工具调用及其结果 |
| 文件触达 | `FileTouch` | 一个动作读或写了哪个文件 |

关系：会话包含若干轮次，轮次包含若干动作，动作包含若干文件触达。子 agent 是独立的会话，用 `parent` 指回父会话。

## 通用规则

- **空值**：标为“可空”的字段，来源里没有就是 `null`，不用默认值顶替。序列化时键始终存在。列表为空表示“零个”。
- **时间**：都是 UTC 毫秒（自 1970-01-01T00:00:00Z 起的整数）。来源里超过毫秒的精度被截断，不四舍五入。来源里没有时间，或时间无法解析，值都是 `null`，两种情况在诊断里分开计数。
- **路径**：来源里的字符串原样保存，不规范化，不展开，不改分隔符。
- **枚举**：序列化为小写加下划线的字符串。
- **来源与解析器版本只写在会话层**：轮次和动作沿用所在会话的值。

## 字段

### 会话 `TraceSession`

| 字段 | 类型 | 可空 | 含义 |
|---|---|---|---|
| `schema_version` | 整数 | 否 | 模型版本，当前为 1 |
| `parser` | `ParserInfo` | 否 | 产生这份结果的解析器 |
| `source` | `SourceKind` | 否 | `claude_code`；读到不认识的值时为 `other` |
| `source_session_id` | 字符串 | 否 | 来源里的会话标识。Claude Code 取文件名主干 |
| `observed_session_ids` | 字符串列表 | 否 | 文件中出现过的全部会话标识，按首次出现排序。多于一个说明文件里有从别的会话复制来的历史 |
| `project_path` | 字符串 | 是 | 会话的项目路径。Claude Code 取文件中第一个工作目录 |
| `git_branch` | 字符串 | 是 | 第一个非空的分支名 |
| `title` | 字符串 | 是 | 会话标题。Claude Code 取最后一条标题记录的值 |
| `started_at_ms` | 整数 | 是 | 文件中所有没被跳过的记录的有效时间的最小值。被跳过的是文件内重复的记录和主会话里的旁支记录 |
| `ended_at_ms` | 整数 | 是 | 同上，取最大值 |
| `parent` | `ParentLink` | 是 | 子 agent 会话指向父会话的链接；主会话为 `null` |
| `models` | 字符串列表 | 否 | 出现过的模型名，去重，保持首次出现顺序 |
| `turns` | `Turn` 列表 | 否 | 按文件顺序 |
| `status` | `ParseStatus` | 否 | 解析的完整程度 |
| `diagnostics` | `Diagnostics` | 否 | 解析过程中的计数 |
| `source_ref` | `SourceRef` | 否 | 来源文件；`line` 为 `null` |

### `ParserInfo`

| 字段 | 类型 | 可空 | 含义 |
|---|---|---|---|
| `name` | 字符串 | 否 | 解析器名，如 `claude-code` |
| `version` | 整数 | 否 | 解析规则的版本 |

### `ParentLink`

| 字段 | 类型 | 可空 | 含义 |
|---|---|---|---|
| `session_id` | 字符串 | 否 | 父会话的 `source_session_id` |
| `tool_call_id` | 字符串 | 是 | 父会话里发起这个子 agent 的动作的 `call_id` |
| `agent_id` | 字符串 | 是 | 来源给子 agent 的标识 |
| `agent_type` | 字符串 | 是 | 子 agent 的类型名 |

### `ParseStatus`

带 `kind` 字段的对象：

| 写法 | 含义 |
|---|---|
| `{"kind": "full"}` | 正常解析 |
| `{"kind": "metadata_only", "reason": "<原因>"}` | 文件无法识别成对话，只有会话层的元信息，`turns` 为空。`reason` 目前有 `empty`（0 字节）和 `no_conversation_records`（没有任何对话记录） |

### `SourceRef`

| 字段 | 类型 | 可空 | 含义 |
|---|---|---|---|
| `path` | 字符串 | 否 | 来源文件的路径。含操作系统用户名，对外暴露前由 N6 处理 |
| `line` | 整数 | 是 | 从 1 起的行号 |

### 轮次 `Turn`

| 字段 | 类型 | 可空 | 含义 |
|---|---|---|---|
| `index` | 整数 | 否 | 会话内从 0 起 |
| `kind` | `TurnKind` | 否 | 见下 |
| `record_id` | 字符串 | 是 | 开启本轮的来源记录的标识。`implicit` 轮为 `null` |
| `origin_session_id` | 字符串 | 是 | 开启本轮的记录自带的会话标识 |
| `started_at_ms` | 整数 | 是 | 开启记录的时间 |
| `ended_at_ms` | 整数 | 是 | 本轮最后一条记录的时间。工具结果算在发起调用的那一轮上，即使它在下一轮开始之后才到 |
| `user_text` | 字符串 | 是 | 输入的文本。多个文本块按顺序用换行连接。以非人工标记开头的文本块（如工具附带的系统提醒）不在其中 |
| `image_count` | 整数 | 否 | 输入里的图片数。图片内容不保存 |
| `assistant_text` | 字符串 | 是 | 本轮助手的文本。多个文本块用空行连接 |
| `actions` | `Action` 列表 | 否 | 按文件顺序 |
| `source_ref` | `SourceRef` | 否 | 开启记录所在行。`implicit` 轮为本轮第一条记录所在行 |

`TurnKind` 的取值：

| 值 | 含义 |
|---|---|
| `user` | 用户输入的普通消息 |
| `command` | 用户输入的斜杠命令 |
| `compact_summary` | 上下文压缩后的摘要 |
| `implicit` | 第一个输入之前就出现的助手内容 |
| `other` | 读到不认识的值时的兜底。解析器不产出它 |

### 动作 `Action`

| 字段 | 类型 | 可空 | 含义 |
|---|---|---|---|
| `call_id` | 字符串 | 否 | 来源里的调用标识 |
| `record_id` | 字符串 | 是 | 调用所在来源记录的标识 |
| `origin_session_id` | 字符串 | 是 | 调用所在记录自带的会话标识 |
| `kind` | `ActionKind` | 否 | 见下 |
| `tool_name` | 字符串 | 否 | 来源里的原始工具名 |
| `input` | 任意 JSON | 否 | 原始参数。可能含明文密钥，入库时由 N6 遮蔽 |
| `output` | 字符串 | 是 | 结果的文本部分。没有结果为 `null`。可能很大，也可能含明文密钥 |
| `output_has_non_text` | 布尔 | 否 | 结果里有图片等非文本块。这部分不进 `output` |
| `is_error` | 布尔 | 是 | 来源没有标明成败时为 `null` |
| `started_at_ms` | 整数 | 是 | 调用记录的时间 |
| `completed_at_ms` | 整数 | 是 | 结果记录的时间 |
| `file_touches` | `FileTouch` 列表 | 否 | 见下 |
| `source_ref` | `SourceRef` | 否 | 调用所在行 |

`ActionKind` 是封闭枚举：

| 值 | 含义 |
|---|---|
| `read` | 读文件 |
| `write` | 整个写入文件 |
| `edit` | 修改文件的一部分 |
| `command` | 执行命令 |
| `search` | 按模式搜索文件名或内容 |
| `mcp` | 调用 MCP 工具 |
| `subagent` | 发起子 agent |
| `other` | 其他工具，以及读到不认识的值时的兜底 |

各来源的工具名对应哪个类型，由该来源的解析器决定，写在解析器的规格里。

### 文件触达 `FileTouch`

| 字段 | 类型 | 可空 | 含义 |
|---|---|---|---|
| `path` | 字符串 | 否 | 来源里的路径，原样 |
| `access` | `read` 或 `write` | 否 | 读写方向。`edit` 类动作产生的是 `write` |

只有读、写、编辑类动作产生文件触达。命令和搜索不推断它们碰了哪些文件。

### 诊断 `Diagnostics`

全部是计数，不可空。

| 字段 | 含义 |
|---|---|
| `lines_total` | 文件的行数 |
| `lines_invalid_json` | 不是合法 JSON 的行 |
| `records_duplicate` | 同一文件内记录标识重复，被跳过的记录 |
| `actions_duplicate` | 同一文件内调用标识重复，被跳过的调用 |
| `results_duplicate` | 同一调用的第二条及以后的结果 |
| `results_without_call` | 找不到对应调用的结果 |
| `actions_without_id` | 没有调用标识的工具调用。它没有全局身份，不产生动作 |
| `records_unknown_type` | 不认识的记录类型，按类型名计数 |
| `records_ignored_type` | 已知、与对话无关的记录 |
| `records_meta` | 系统注入的记录 |
| `records_non_human_input` | 整条都不是人工输入的“输入类”记录，按第一个非人工文本块的标记计数；没有任何文本和图片的记在 `<empty>` 下。记录里只有一部分文本块是非人工的，不计入这里 |
| `records_sidechain_in_main` | 主会话文件里出现的子 agent 记录，被跳过 |
| `timestamps_missing` | 没有时间的对话记录（`user`、`assistant`）。标题等记录本来就没有时间，不计 |
| `timestamps_invalid` | 时间无法解析的对话记录，范围同上 |

## 跨文件重复（N2 实现）

续接或分叉一个 Claude Code 会话时，原会话的历史会被复制进新文件，记录标识和调用标识不变。所以同一轮、同一个动作会出现在多个会话文件的解析结果里。解析器只在单个文件内去重；跨文件的处理在入库时做（`store::ingest`，N2 design.md D6）：

- 轮次的全局身份是 `(source, record_id)`，动作的全局身份是 `(source, call_id)`。
- 每个文件的内容都完整入库，不在写入时跳过。每次采集结束后，对全库按身份分组，选出唯一有效的一份（`is_canonical = 1`）。下游只读有效的那份，库里的 `canonical_turns`、`canonical_actions` 两个视图固定了这个条件。
- 是不是复制来的（`is_copy`）：`origin_session_id` 与“所在文件自己的会话标识”不同。这个标识按文件种类取：
  - 主会话：取 `source_session_id`（文件名）。
  - 子 agent 会话（`parent` 不为空）：取 `parent.session_id`。子 agent 文件里的记录带的是父会话的标识，而 `source_session_id` 是 `agent-…` 这样的文件名，两者本来就不同，不能拿来比。
- 组内选出有效那份的顺序：
  1. 不是复制来的优先；
  2. 所在会话开始得早的优先；
  3. 开始时间相同时，来源文件创建得早的优先（取不到创建时间的排后）；
  4. 来源路径小的优先；
  5. 行的主键小的优先（只为让结果确定）。
- 第 2、3 条用来认出改写了会话标识的分叉：这类分叉复制来的记录带的是新会话的标识，按第 1 条区分不出来；分叉复制来的记录又带着原来的时间，两个会话常常同时“开始”，所以还要看文件的创建时间。会话文件被复制或从备份恢复后创建时间会变，这时可能选到分叉那份，但仍然只有一份有效，也不丢数据。
- 结果与文件的处理顺序无关。有效的那份所在的文件被改写、不再包含它时，下一次采集会在其余各份里重新选出一份。
- 文件名与文件内会话标识不一致的“纯复制”主会话文件，内容全部是 `is_copy = 1`，有效的那份都在原会话下；不需要特殊处理。
- `record_id` 为空的轮次（`implicit`）没有全局身份，总是有效。
- 文件触达跟随动作，只读有效的动作，触达也就只算一次。

## 本地库（N2）

采集结果存在应用本地数据目录下的 SQLite 库里：`<本地数据目录>/com.codetrail.app/trace.db`，Windows 上是 `%LOCALAPPDATA%\com.codetrail.app\trace.db`。桌面应用是唯一的写入方；以后的独立程序（N7）只读打开，路径用 `store::default_db_dir()` 的规则自己算。

- 版本：`PRAGMA user_version`，现在是 3（第 2 版加了检索，第 3 版加了项目授权，见后面两节）。读到更高的版本时不打开、不改动库文件。表结构以后只原地迁移，不删库重建：来源文件可能已被清理，库里的历史是唯一的副本。
- 打开方式：WAL，`foreign_keys` 开启，`busy_timeout` 5 秒；每次采集各开各的连接。
- 时间都是 UTC 毫秒；枚举存 snake_case 字符串；`Option` 为空存 NULL。

| 表 | 一行是 | 主要的列 |
|---|---|---|
| `source_files` | 一个来源文件，也是采集进度 | `source`、`path`（唯一）、`size`、`mtime_ms`、`created_ms`、`parser_name`、`parser_version`、`mask_version`、`status`（`ok`、`metadata_only`、`failed`）、`error`、`missing`、`last_ingested_at_ms` |
| `sessions` | 一个文件解析出的会话（`file_id` 唯一） | `TraceSession` 的字段；父链接拆成 `parent_session_id`、`parent_tool_call_id`、`parent_agent_id`、`parent_agent_type`；`models`、`observed_session_ids`、`diagnostics` 存 JSON 文本；`status_kind`、`status_reason`；`schema_version`；`source_path` |
| `turns` | 一个轮次 | `session_id`、`source`、`idx`、`kind`、`record_id`、`origin_session_id`、`is_copy`、`is_canonical`、`started_at_ms`、`ended_at_ms`、`user_text`、`image_count`、`assistant_text`、`source_line` |
| `actions` | 一个动作 | `turn_id`、`session_id`、`source`、`idx`（在轮次内的顺序）、`call_id`、`record_id`、`origin_session_id`、`is_copy`、`is_canonical`、`kind`、`tool_name`、`input`（JSON 文本）、`output`、`output_has_non_text`、`is_error`、`started_at_ms`、`completed_at_ms`、`source_line` |
| `file_touches` | 一次文件触达 | `action_id`、`idx`、`path`、`access` |

- 外键都是删除级联，每个外键子列都有索引；跨文件身份 `turns(source, record_id)`、`actions(source, call_id)` 有普通索引（不唯一）；另有按项目路径、开始时间、动作类型、触达路径的索引。
- 视图：`canonical_turns`、`canonical_actions`，只含有效的那份。
- 采集：按文件增量。`size`、`mtime_ms`、解析器版本、遮蔽版本都没变、上次没有失败、也没有标记为不存在的文件跳过；否则整份重新解析，在一个事务里替换这个文件原来的会话。读不了的文件记 `failed`，库里原有的内容保留，下次重试。
- 来源已不存在：文件被删后，库里的内容保留，`missing = 1`，照常参与有效份的选择；会话根目录读不了、或列文件时遍历出错时，不做这个标记。
- 入库遮蔽：会话标题、用户与助手文本、动作的输出和参数在写库之前遮蔽，规则沿用 `security` 模块（有文件触达的动作按目标文件是否为配置文件决定是否启用按键名遮蔽，其余一律启用）。遮蔽是尽力而为，不是安全边界。规则的版本是 `store::MASK_VERSION`，变化后现存的文件会重新采集。
- 删除并重建：先完整采集到 `trace.db.rebuild`，成功后才换下原来的库；有文件读不了、遍历出错或任何一步失败时，原库不变。换库中途被中断时原库留在 `trace.db.bak`，下一次采集或重建前自动恢复。来源已被清理的会话在重建后不会再有。

## 检索（N5b）

第 2 版在内容表之外加了三个对象，内容表和两个视图都不变。第 1 版的库在新版本第一次打开时原地迁移：一个事务里建这三个对象、为已有的有效份建检索单元和索引、把版本改成 2；任何一步失败都回滚，库仍是第 1 版、内容不变，采集以“库升级失败，原来的库没有改动”结束，下次重试。

| 对象 | 是什么 | 列 |
|---|---|---|
| `search_units` | 每个有效的轮次、每个有效的动作一个检索单元；不是有效份的没有 | `id`（AUTOINCREMENT，也是索引的 rowid）、`kind`（`turn`、`action`）、`turn_id`、`action_id`（二选一，各自唯一）、`ident`（目标的跨文件身份）、`body_hash`（检索文本的哈希） |
| `search_fts` | FTS5 全文索引，trigram 分词，不存原文（`content=''`、`contentless_delete=1`） | `body`：只用于匹配，读不回 |
| `search_unit_bodies` | 视图，检索文本的唯一定义；建索引、短词匹配、命中片段都从它取 | `id`、`body` |

- **检索文本**：轮次是“用户文本、换行、助手文本”；动作是“工具名、换行、参数里所有字符串值（按出现顺序，用换行连接）、换行、输出”。参数取 JSON 里反转义后的值，Windows 路径按单个反斜杠就能搜到；键名、数字、布尔不进检索文本。参数不是合法 JSON 时用原文。文本取自内容表，已经遮蔽过。
- **同步**：`turn_id`、`action_id` 不声明外键，删除内容时不连带删除检索单元和索引行。每次采集重算有效份之后，在同一个事务里同步一次（`search_index::refresh`）：找出目标已不存在或已不是有效份的过期单元；为还没有单元的有效份建单元、算检索文本的哈希；新单元与某个过期单元类型、身份、哈希都相同时，把过期单元改指到新目标、删掉新单元，索引行原样保留；剩下的过期单元达到 1000 个、且占全部单元的四分之一以上时清空索引后整体重建，否则逐个删除，再把新单元写进索引。同步可以重复执行，没有变化时不写库。
- **复用**：来源文件变化时整份重采，轮次和动作都换了新行。按身份复用之后，只有内容真的变了或新加的才重新写索引，正在使用、不断变长的会话每次采集不必整份重建索引；有效份从复制换到原会话时也复用。身份是 `source` 加 `record_id`（轮次）或 `call_id`（动作），中间用 `char(31)` 隔开；没有 `record_id` 的轮次没有身份，每次重采都换新单元。哈希是 64 位 FNV-1a，只和同一身份的旧文本比较。
- **单元 id**：一个单元存在期间 id 不变；内容表和单元的主键都不复用，目标被删掉的单元不会指到别的行。重新采集后，内容没变、有身份的轮次和动作沿用原来的单元 id，其余的得到新的；按位置引用时用来源路径、行号和轮次、动作位置，不要保存单元 id。
- **开发中间版本的库**：任务 2.3 之前的开发版本写出的第 2 版库，检索单元表少 `ident`、`body_hash` 两列；打开时在一个事务里按现在的结构重建三个检索对象，内容表不动。
- **回退到旧版本应用**：旧版本只认第 1 版，会拒绝打开第 2 版的库。回退前用 sqlite3 命令行（3.43 及以上，要支持 trigram 和 `contentless_delete`，否则删不掉虚拟表）打开库执行下面这段，库回到第 1 版、内容不变；执行后可以再 `VACUUM` 回收空间。降级会清掉单元 id 的计数，再次升级后 id 从 1 重新分配。代码里同一段 SQL 是 `schema::DOWNGRADE_V2_TO_V1`，有测试保证降级后的结构与新建的第 1 版相同。

  ```sql
  BEGIN;
  DROP VIEW search_unit_bodies;
  DROP TABLE search_fts;
  DROP TABLE search_units;
  PRAGMA user_version = 1;
  COMMIT;
  ```

### 查询接口

`store::search` 有两个只读函数，参数是一个已打开的连接。它们不带授权，会返回全部项目的内容，所以只对 `store` 模块内部可见（`pub(in crate::store)`）；`store` 以外的代码（包括 N7 的 MCP 程序）读库只能走下一节的 `access`：

- `search(conn, text, filter, order, page)`：关键词检索。
- `list(conn, filter, order, page)`：结构化查询，不带关键词。

过滤条件 `SearchFilter`：`project_path`、`source`、`from_ms`、`to_ms`（半开区间 `[from_ms, to_ms)`）、`file_path`、`kinds`（`Both`、`Turns`、`Actions`）。排序 `SearchOrder`：`Relevance`、`Newest`、`Oldest`。分页 `Page`：`offset`、`limit`（取 1 到 100，越界按边界值）。

每条结果 `SearchHit`：

| 字段 | 含义 |
|---|---|
| `unit_id` | 检索单元的 id |
| `kind` | `turn` 或 `action` |
| `source` | 来源 |
| `session_id` | 会话在来源里的标识（`source_session_id`） |
| `project_path` | 会话的项目路径 |
| `source_path`、`source_line` | 来源文件路径和行号 |
| `turn_index` | 轮次在会话里的位置 |
| `action_index`、`tool_name` | 动作在轮次里的位置和工具名；轮次单元为空 |
| `time_ms` | 单元的时间：轮次取开始时间；动作取开始时间，为空时取所在轮次的开始时间 |
| `snippet` | 片段 |

一页结果 `SearchPage`：`hits`，以及 `next_offset`（为空表示没有下一页）。结果类型可以直接序列化，字段是 snake_case。

约定：

- 只返回有效的那份，同一轮不会出现两次；来源已不存在的会话照常能查到。
- 项目路径和文件路径按原始字符串完全匹配（N5 统一路径之前，大小写或斜杠不同就匹配不上）。文件路径过滤：动作要有一条触达路径等于它；轮次要求轮次里有这样的动作。设了时间过滤时，时间为空的单元被排除。
- 查询按空白和控制字符切成词，所有词都要出现在同一个单元的检索文本里（子串匹配，英文不分大小写）。3 个字及以上的词走全文索引，每个词都当作字面短语，输入里的引号、括号、`AND`、`*` 不是查询语法；少于 3 个字的词（按字符数）在检索文本上做子串匹配，全是短词时要扫描全部单元。查询为空、超过 8 个词或 200 个字时返回错误。
- 短词的大小写不敏感只对 ASCII 字母成立；其他字母（如西里尔字母）在短词里大小写要完全一致。长词按 Unicode 规则不分大小写。
- 排序：`Relevance` 按 bm25；没有长词（`list`、全是短词）时按 `Newest`。时间为空的排在最后。依据相同时按来源路径、行号、轮次位置、类型（轮次在前）、动作位置定序，不依赖库内 id，所以重建前后顺序相同。
- 片段：关键词检索取第一个命中词前后各 40 个字，结构化查询取检索文本开头 120 个字；两头被截断时加“…”，换行换成空格。
- 翻页期间库被采集更新时，不保证不重不漏。
- `schema::open` 会建表、迁移，只读的独立程序（N7）需要自己的只读打开方式。

## 项目授权（N6）

第 3 版加了一张表，决定哪些项目的数据能被 MCP 这类外部查询读到。内容表、检索对象都不变。

| 表 | 一行是 | 列 |
|---|---|---|
| `project_access` | 一个已授权的项目 | `project_path`（`TEXT NOT NULL PRIMARY KEY`，`CHECK (project_path <> '')`）、`granted_at_ms` |

- **存在即授权**：没有行就是关闭（默认）；开启授权插入一行，撤销授权删除这一行。`project_path` 与 `sessions.project_path` 按原始字符串完全相等比较（二进制排序规则），大小写、斜杠、首尾空白不同的写法是另一个项目，没授权就是关闭（N5 做路径规范化之后再迁移这张表的键）。不加外键：会话被清理后授权仍保留，直到用户撤销。
- **升级**：第 1 版、第 2 版的库在新版本第一次打开时依次原地迁移，每一步一个立即事务（`BEGIN IMMEDIATE`），事务里先复查版本号：别的连接刚迁移完就直接成功，不重复建表。第 2 到 3 步失败时库停在第 2 版、内容不变，下次打开重试；错误信息带数据库报出的对象名。升级后所有项目都是未授权。
- **删除并重建库**：授权是用户设置的，不能从来源文件重新得到，重建把原库的授权带进新库，写入后核对行数；读不出或写不进，整次重建失败、原库不变。换库后再从 `.bak` 对账一次：新库里不在旧库里的授权删掉（只删不加，处理重建期间被别处撤销的授权）；读不出备份时清空新库的授权（偏向关闭）。从读授权到对账结束持有 `IngestState::swap_lock`，管理授权的命令也先取这把锁，所以不会在换库的空档里打开库（那时 `schema::open` 会在原路径建出空库）。普通采集不取这把锁。
- **中断后的恢复**：重建在换库之后、对账之前被结束时，新库和 `.bak` 同时存在；在两次改名之间被结束时，库文件不在而 `.bak` 在。采集、重建和两个命令打开库之前都先调用 `ingest::recover_swap`：后一种把备份改回来，前一种补做对账（新库里不在备份里的授权删除）再删备份。直接打开会在库文件不在时建出空库，授权随之丢失，所以任何打开库的新入口都要先恢复。
- **回退到旧版本应用**：旧版本不认第 3 版，会拒绝打开。回退前用 sqlite3 命令行先执行下面这段（授权记录随表一起丢掉，再升级后全部关闭）：

  ```sql
  BEGIN;
  DROP TABLE project_access;
  PRAGMA user_version = 2;
  COMMIT;
  ```

  要继续回到第 1 版，再执行上一节“检索（N5b）”里的降级 SQL。降级前最好先记下已授权的项目。
- **残留的 `project_access` 表**：库在第 2 版、但已有一张同名的表（比如手工降级做了一半）时，升级会报“库升级失败”并带上这个名字；确认里面没有要保留的授权后，`DROP TABLE project_access` 再打开即可。

### 授权查询层

模块分成两个，边界是编译期的：

- `store::access`（只读，给 N7 用）：`is_project_allowed`、`list_authorized_projects`（只列已授权的项目，含已没有会话的）、`search`、`list`。**这是 N7 读库的唯一入口**；以后读会话内容等新查询也放在这里，并先过同样的授权检查。
- `store::grants`（管理用，只给 Tauri 命令和重建用）：`set_project_access`、`list_projects`（列出全部项目和授权状态）、`read_grants`、`write_grants`。不要从 MCP 一侧调用，否则未授权项目的路径会泄露。

`access::search`、`access::list` 的参数、结果和排序、分页、片段与 `search::search`、`search::list` 相同，差别只有：

- 不带项目过滤时只在已授权项目里查；带项目过滤而该项目未授权（包括库里不存在、空串）时返回 `StoreError::NotAuthorized`，不是空结果，也不回显路径；已授权项目里没有命中才是空结果。
- 没有项目路径的会话（`NULL`）永远不出现，包括没有项目路径的子 agent 会话——即使它的父会话已授权。
- 授权检查和查询在同一个读事务里（同一份快照），授权每次现读，撤销后下一次调用立即生效。SQL 里另有一道条件 `s.project_path <> '' AND s.project_path IN (SELECT project_path FROM project_access)`，即使上层检查漏了也不会返回未授权项目的内容。授权表读不出来时报错，不退化成不带授权的结果。
- 有效份属于哪个会话，就按那个会话的项目判断授权：已授权的 X 里复制自未授权 Y 的轮次，Y 的原件是有效份时，X 里看不到；Y 的会话被清理后复制变成有效份，Y 的原对话内容会出现在 X 名下（那份内容本来就在 X 的会话文件里）。
- 没有相关度排序：bm25 用的是全库的词频，未授权内容会改变已授权结果的相对顺序（安全审查复现过），所以 `access::search` 把 `Relevance` 按 `Newest` 处理；N7 不要在授权层之外自己做相关度排序，要相关度只能在已授权子集上另算。

对 N7 的约束：

- **每次工具调用都重新打开一个只读连接**（`SQLITE_OPEN_READ_ONLY`，加 `query_only`），不能长期持有。“撤销立即生效”只对连接指向的库文件成立：重建会换掉库文件，常驻进程如果一直拿着旧连接，在类 Unix 系统上会继续读旧文件里的授权。
- 只读、不迁移的打开方式由 N7 自己做；对它来说第 2 版的库没有授权表，等于全部关闭。
- 只能用 `access`，不能用 `grants`，也不能直接调 `store::search`（编译不过）。

## 版本与兼容

两个版本号各管一件事：

| 版本号 | 何时加 1 | 下游怎么用 |
|---|---|---|
| `schema_version` | 删除字段、改名、改变字段的含义或类型 | 版本高于自己认识的，不读 |
| `parser.version` | 同样的输入会解析出不同的结果：分类规则、工具到类型的映射、文件触达规则变了 | 版本变了就重新解析已入库的会话 |

兼容变更不改 `schema_version`：新增可空字段、新增枚举值、新增诊断计数。`Diagnostics` 读取时缺少的计数当作 0，所以新版本也能读旧版本写出的 JSON；其他结构体新增字段时，要么可空并带默认值，要么算破坏性变更。

读取方必须做到：

- 忽略不认识的字段。
- 把不认识的 `source`、轮次类型、动作类型当作 `other`。

Rust 类型已经这样实现（三个枚举带兜底变体，结构体不拒绝未知字段），由 `trace::model` 的测试 `reads_json_from_a_newer_writer` 保证。`ParseStatus` 和 `FileAccess` 没有兜底，给它们加新值算破坏性变更。

## 与 OpenTelemetry 生成式 AI 语义约定的对应

对照的是 `open-telemetry/semantic-conventions-genai` 仓库 `docs/gen-ai/` 下的文档（2026-12-11 读取）。那里的每一页都标着 Status: Development，属性名和取值还会变，所以本模型只做对照，不直接采用它的结构，也不承诺能无损导出。

本模型是为“事后读取本地记录”设计的树；OTel 是为“运行时上报”设计的 span。对应关系如下：

| 本模型 | OTel | 说明 |
|---|---|---|
| `TraceSession.source_session_id` | `gen_ai.conversation.id` | 含义相同：一个会话的标识 |
| `TraceSession.source` | `gen_ai.provider.name` | 不完全相同。OTel 指模型提供方，这里指产生记录的工具 |
| `TraceSession.models` | `gen_ai.request.model`、`gen_ai.response.model` | OTel 记在每次推理的 span 上，这里只在会话层去重汇总 |
| `Action` | `execute_tool` span | 名称建议是 `execute_tool {gen_ai.tool.name}`，类型建议 `INTERNAL` |
| `Action.tool_name` | `gen_ai.tool.name` | 相同 |
| `Action.call_id` | `gen_ai.tool.call.id` | 相同 |
| `Action.input` | `gen_ai.tool.call.arguments` | 相同 |
| `Action.output` | `gen_ai.tool.call.result` | 这里只保留文本部分 |
| `Action.is_error` | span 状态与 `error.type` | 这里只有是否出错，没有错误类型 |
| `Action.started_at_ms`、`completed_at_ms` | span 的起止时间 | 这里取的是调用记录和结果记录的时间 |
| `kind = subagent` 的 `Action` | `execute_tool` span | OTel 对“把工作交给另一个 agent 的工具调用”的建议是只报这一个 span，不再另报 |
| 子 agent 的 `TraceSession` | `invoke_agent` span | 名称建议是 `invoke_agent {gen_ai.agent.name}`，进程内调用的类型建议 `INTERNAL` |
| `ParentLink.agent_id`、`agent_type` | `gen_ai.agent.id`、`gen_ai.agent.name` | `agent_type` 近似于名称 |
| `ParentLink.session_id`、`tool_call_id` | span 的父子关系 | OTel 用 span 的父子表达，这里用显式的标识 |

没有对齐的部分：

| 本模型或 OTel 的项 | 情况 | 原因 |
|---|---|---|
| `Turn` | OTel 没有“轮次” | 在读过的文档里没有找到轮次或用户输入级别的 span。最接近的是一次推理的 span（`chat {模型名}`，类型 `CLIENT`），但一轮里有多次推理 |
| `FileTouch` | OTel 没有文件触达的属性 | 通用工具只有名称、调用标识、参数和结果。文件路径只能从参数里取 |
| `ActionKind` | OTel 没有这样的分类 | 在读过的文档里没有找到按“读、写、编辑、命令”区分工具的属性 |
| `TurnKind`、`ParseStatus`、`Diagnostics`、`SourceRef`、`record_id`、`origin_session_id` | OTel 没有 | 它们描述的是“从本地文件解析”这件事本身 |
| `gen_ai.usage.input_tokens`、`gen_ai.usage.output_tokens` | 本模型未采集 | 来源里同一条消息的用量会重复出现，容易重复计数；主链路也不需要。以后加属于兼容新增 |
| `gen_ai.response.id` | 本模型未采集 | 一条消息被拆成多条记录，这里合并进轮次，不保留消息标识 |
| 推理 span（`gen_ai.operation.name = chat`） | 本模型没有对应的层 | 助手文本直接并入轮次的 `assistant_text` |
| 思考内容 | 本模型未采集 | MVP 不需要。以后加属于兼容新增 |

对照的范围有限：推理和远程 agent 调用两页只读了属性表，没有逐行读完。
