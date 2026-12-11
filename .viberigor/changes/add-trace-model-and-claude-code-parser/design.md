# Design

## Context

- 后端全部逻辑都在 `src-tauri/src/main.rs`，`security.rs` 以 `mod security;` 挂在 bin 下；`lib.rs` 是为 cdylib 保留的空壳。
- `Cargo.toml` 的 `crate-type` 是 `["staticlib", "cdylib"]`，没有 `rlib`。
- 直接依赖有 `serde`、`serde_json`、`walkdir`、`dirs`、`rusqlite`、`anyhow`、`tokio`。`Cargo.lock` 里已经有 `chrono 0.4.44` 和 `time 0.3.47`，它们是间接依赖。
- 2026-12-11 对本机 `~/.claude/projects` 做了两轮只读结构核查：只统计字段名、类型和数量，不输出内容，脚本放在临时目录，不进仓库。第二轮专门核实工程评审的意见。下面的数字都来自这两轮核查。

  | 事实 | 数据 |
  |---|---|
  | 会话文件 | `<编码目录>/<会话 id>.jsonl`，共 104 个；文件名与文件内 `sessionId` 一致的有 99 个 |
  | 子 agent | 在 `<会话 id>/subagents/agent-*.jsonl`（共 341 个），旁边有元信息文件：`agent-*.meta.json`（316 个）或 `agent-*.json`（262 个），两种命名都存在；25 个子 agent 没有元信息。元信息含 `toolUseId`、`agentType`、`description`、`model`；子记录的 `isSidechain` 全为 true，首行带 `agentId`；未见 `acompact` 命名 |
  | 记录类型 | 24 种。与对话有关的是 `user` 和 `assistant`；`system` 是钩子、重试、压缩等运行事件；其余是请求快照、费用、界面状态等 |
  | 内容拆分 | 每条 `assistant` 记录只含 1 个内容块（38916 条全部如此），同一个 `message.id` 被拆成 1 到 4 条以上的记录 |
  | **跨文件复制历史** | 重复的 `tool_use` id 有 7054 次，**全部**是跨文件且 `uuid` 相同；同一文件内没有重复。用户输入记录跨文件重复 1029 次。另有 875 条用户输入记录的 `sessionId` 不等于所在文件名，即续接或分叉的会话把原会话的记录原样（连同原 `uuid` 和 `sessionId`）复制进了新文件 |
  | 主会话中的 `isSidechain` 对话记录 | 0 条 |
  | `user` 记录的内容 | `tool_result` 块是工具结果；字符串或 `text`/`image` 块是"输入类"；`isMeta=true` 是系统注入。`tool_result` 与 `text` 混在同一条记录里的情况为 0 |
  | "输入类"记录里的非人工输入 | 总共 3001 条，开头可区分：`<task-notification>` 372、`<system-reminder>` 140、`<command-name>` 94、`<local-command-stdout>` 90、`[Request interrupted` 36、`<command-message>` 30；其余 2239 条是普通输入 |
  | 压缩摘要 | `isCompactSummary` 记录 110 条 |
  | 时间戳 | 全部是以 `Z` 结尾的 ISO-8601 字符串（109578 条） |
  | 文件工具参数 | 读：`file_path`；写：`file_path` 或 `path`，`content` 或 `file_text`；编辑：`file_path`，`old_string`/`new_string` 或 `old_text`/`new_text`。全部是绝对路径（4469/4469） |
  | 工具结果 | `tool_result.is_error` 有 true、false 或缺省三种；2 个 `tool_use` 没有结果 |

- OpenTelemetry 生成式 AI 语义约定：官方站点的页面已迁往 `open-telemetry/semantic-conventions-genai` 仓库。属性注册表仍能读到属性名，取值表标为 Development。可用于对照的属性：
  - 会话与操作：`gen_ai.conversation.id`、`gen_ai.operation.name`（取值含 `chat`、`execute_tool`、`invoke_agent`）
  - 模型与响应：`gen_ai.provider.name`、`gen_ai.request.model`、`gen_ai.response.model`、`gen_ai.response.id`
  - 用量：`gen_ai.usage.input_tokens`、`gen_ai.usage.output_tokens`
  - 工具调用：`gen_ai.tool.name`、`gen_ai.tool.call.id`、`gen_ai.tool.call.arguments`、`gen_ai.tool.call.result`
  - agent：`gen_ai.agent.id`、`gen_ai.agent.name`
  
  约定里没有"文件触达"和"轮次"。
- 引用的已归档经验（`2026-12-11-restrict-file-access-and-mask-secrets/knowledge.md`）：
  - Windows 上路径的规范化行为与直觉不同。本任务只原样记录路径字符串，不做规范化（这是 N5 的统一规则）。
  - 在 Git Bash 里修改含反斜杠的 Rust 字符串（Windows 路径的 fixture）一律用编辑工具。
  - 测试与实现同时写出时，用"改坏复核"证明测试有效。
  - 本任务不属于安全改动，但 v2 的 N6、N7 属于，按规则要做独立审查。

## Goals / Non-Goals

**Goals:**

- 定下 v2 的 Trace 模型：Rust 类型、JSON 形态、版本号和兼容规则，并写成字段级文档。
- 把一个 Claude Code 会话文件（含它的子 agent 文件）解析成模型，并给出解析诊断。
- 每个轮次和动作都带上"原始会话标识"和记录标识，让 N2 能在跨文件时识别被复制的历史。
- 能列出本机所有 Claude Code 会话文件，供冒烟运行和 N2 使用。

**Non-Goals:**

- 不建库，不做增量采集进度，**不做跨文件去重**（这三项都属于 N2，模型为它们准备好标识）。
- 不做路径规范化，不做跨来源归并（N5）。
- 不做密钥遮蔽（N6）。解析结果只在内存和测试里，本任务不落盘。
- 不新增 Tauri 命令，不改界面，不改现有统计。
- 不解析 `thinking` 块、用量和非对话记录。唯一的例外是 `custom-title` 记录，用来取会话标题。
- 不从命令里推断文件触达。
- 不还原 `parentUuid` 分叉（回退、编辑重发）。所有记录按文件顺序线性展开，见 Risks。

## Impact Analysis

- **Direct changes**：
  - 新增 `src-tauri/src/trace/mod.rs`、`trace/model.rs`、`trace/time.rs`、`trace/claude_code.rs`，以及测试 fixture `src-tauri/tests/fixtures/claude_code/…`。
  - `main.rs` 加 `mod trace;`。
  - `Cargo.toml` 增加直接依赖 `chrono`（见 D6）。
  - 新增 `.viberigor/artifacts/project/architecture/trace-schema.md`，修改 `domain-model.md`。
- **Upstream / downstream and interfaces**：
  - 没有上游调用方。
  - 下游是 N2（入库与跨文件去重）、N4（Cursor 适配器产出同一模型）、N5（串联）、N7（MCP 输出）。
  - 入口函数暂时只被测试调用。为此用 `#[cfg_attr(not(test), allow(dead_code))]` 压住警告，注明"N2 接入后移除"。
- **Existing data and state**：只读 `~/.claude/projects`，不写任何文件，不改应用状态。

## Decisions

### D1 模块放在 bin 下的 `trace/` 目录，暂不抽成 lib

- **决定**：`mod trace;` 挂在 `main.rs` 下，与 `security.rs` 一致。
- **理由**：
  - 现在的 `crate-type` 没有 `rlib`，第二个可执行程序本来就链接不了这个 lib。抽成 lib 需要改 crate 类型和构建结构。
  - 唯一需要它的是 N7 的 MCP 命令行程序。
- **作为 N7 的前置任务记录**：在 `crate-type` 中加入 `rlib`，把 `trace` 和 `security` 一起移进 lib。
- **备选**：现在就抽成 lib。会把构建结构的变化提前到一个不需要它的任务里，所以放弃。

### D2 模型形态：会话为根的树，加溯源引用

```
TraceSession {
  schema_version: u32,              // 当前为 1
  parser: ParserInfo { name, version },   // "claude-code" / 1
  source: SourceKind,               // "claude_code"；稳定 id
  source_session_id: String,        // 文件名主干
  observed_session_ids: Vec<String>,// 文件中出现过的全部 sessionId，按首次出现排序
  project_path: Option<String>,     // 首个 cwd，原样
  git_branch: Option<String>,       // 首个非空 gitBranch
  title: Option<String>,            // custom-title 记录的最后一个值
  started_at_ms / ended_at_ms: Option<i64>,  // 全部有效时间戳的最小值与最大值
  parent: Option<ParentLink { session_id, tool_call_id: Option, agent_id: Option, agent_type: Option }>,
  models: Vec<String>,              // 出现过的 message.model，去重，保持首次出现顺序
  turns: Vec<Turn>,
  status: ParseStatus,              // Full | MetadataOnly { reason }
  diagnostics: Diagnostics,
  source_ref: SourceRef { path, line: None },
}
Turn {
  index: u32,                       // 会话内从 0 起
  kind: TurnKind,                   // user | command | compact_summary | implicit
  record_id: Option<String>,        // 开启本轮的记录 uuid；implicit 为空
  origin_session_id: Option<String>,// 开启本轮的记录自带的 sessionId
  started_at_ms / ended_at_ms: Option<i64>,  // 开启记录的时间 / 本轮最后一条记录的时间
  user_text: Option<String>,        // 文本块按顺序以 "\n" 连接
  image_count: u32,
  assistant_text: Option<String>,   // 本轮 assistant 文本块以 "\n\n" 连接
  actions: Vec<Action>,
  source_ref: SourceRef,            // 开启记录所在行；implicit 为本轮第一条记录所在行
}
Action {
  call_id: String,                  // tool_use id；全局身份是 (source, call_id)
  record_id: Option<String>,        // tool_use 所在记录的 uuid
  origin_session_id: Option<String>,
  kind: ActionKind,                 // read | write | edit | command | search | mcp | subagent | other
  tool_name: String,
  input: serde_json::Value,         // 原始参数
  output: Option<String>,           // tool_result 的文本部分
  output_has_non_text: bool,        // 结果含图片等非文本块时为 true（这部分不进 output）
  is_error: Option<bool>,
  started_at_ms / completed_at_ms: Option<i64>,
  file_touches: Vec<FileTouch { path: String, access: read | write }>,
  source_ref: SourceRef,            // tool_use 所在行
}
Diagnostics {
  lines_total, lines_invalid_json,
  records_duplicate,                // 同一文件内 uuid 重复
  actions_duplicate,                // 同一文件内 tool_use id 重复
  results_duplicate,                // 同一调用的第二条及以后的结果
  results_without_call,
  actions_without_id,               // 没有调用标识的工具调用（D11）
  records_unknown_type: BTreeMap<String, u32>,
  records_ignored_type: u32,        // 已知、与对话无关的类型（含 system）
  records_meta: u32,                // isMeta 注入
  records_non_human_input: BTreeMap<String, u32>,  // 按开头标记计数，见 D3
  records_sidechain_in_main: u32,
  timestamps_missing, timestamps_invalid,
}
```

- **理由**：
  - 以会话为根，N2 可以按文件整体替换。
  - 动作挂在轮次下，直接对应 v2 第 3 节的概念关系。
  - 项目只是会话上的一个字段，不建实体。项目身份由 N5 的规范化规则来定，现在建实体会提前固化。
  - `record_id` 和 `origin_session_id` 让 N2 能识别被复制的历史：同一个 `(source, record_id)` 或 `(source, call_id)` 只算一次，归属于 `origin_session_id`。这样 N5 的文件轨迹和 N7 的近期活动不会重复计数。
- **来源与解析器版本只写在会话层**：轮次和动作沿用会话的值，不逐条重复。proposal 说的"每条记录带来源 id 和解析器版本"，就是以这种继承的方式满足的。
- **为空的规则**：`Option` 字段来源里没有就为 `None`，序列化为 `null`。`Vec` 为空表示"零个"。
- **备选**：做成平铺的事件流。贴近 OTel 的 span，但下游每次都要重建轮次，所以不选。与 OTel 的对应写在 schema 文档里。

### D3 记录分类与轮次切分

按以下顺序判断每条记录，先命中的规则生效：

1. 不是合法 JSON → `lines_invalid_json`。
2. 同一文件内 `uuid` 已出现过 → `records_duplicate`，跳过。
3. 主会话文件中 `isSidechain=true` 的对话记录 → `records_sidechain_in_main`，跳过。
4. `custom-title` 记录 → 更新标题；其余已知、与对话无关的类型（含 `system`）→ `records_ignored_type`；不认识的类型 → `records_unknown_type[类型名]`。
5. `user` 且 `isCompactSummary=true` → 开始 `compact_summary` 轮次（先于第 7 条判断）。
6. `user` 且 `isMeta=true` → `records_meta`，跳过。
7. `user` 且含 `tool_result` 块 → 回填结果（D4）。同一条记录里的文本块不开始新轮次（实测没有这种情况，规则只为确定性而定）。
8. `user` 的输入类内容。先去掉以非人工标记开头的文本块，这些标记是 `<task-notification>`、`<system-reminder>`、`<local-command-stdout>`、`<local-command-caveat>`、`[Request interrupted`。然后：
   - 什么都不剩（没有文本也没有图片）→ 不开始轮次，按第一个被去掉的标记计入 `records_non_human_input`；本来就是空的记在 `<empty>` 下。
   - 剩下的文本以 `<command-name>` 或 `<command-message>` 开头 → 开始 `command` 轮次（用户输入的斜杠命令）。
   - 其余 → 开始 `user` 轮次，用户文本里不含被去掉的块。
9. `assistant` → 文本块追加到当前轮次的 `assistant_text`，`tool_use` 块产生动作。
10. 第一个轮次开始之前出现的 assistant 内容，归入 `index=0`、`kind=implicit` 的轮次。

- **理由**：核查显示，3001 条输入类记录中有 762 条（25%）以这些标记开头，其中 124 条是斜杠命令，其余 638 条不是人工输入。如果不区分，会产生大量噪音轮次，这些标记也会进入检索。标记清单集中在一个常量里；新出现的标记会被当成普通输入，这一点写进 Risks。

### D4 去重、合并与结果回填

- 同一文件内：记录按 `uuid` 去重（D3 第 2 条），动作按 `tool_use` id 去重（计入 `actions_duplicate`）。实测同一文件内不会重复，这两条只是保险。
- 跨文件：不在本任务处理。每个轮次和动作都带 `record_id` 与 `origin_session_id`；跨文件去重键与归属规则写进 `trace-schema.md`，由 N2 实现。
- 同一个 `message.id` 被拆成多条记录时，按顺序归入同一轮，自然合并。
- `tool_result` 按 `tool_use_id` 回填，第一条结果生效，之后的计入 `results_duplicate`。找不到调用的计入 `results_without_call`。
  - 结果是字符串时直接作为 `output`；是块数组时，文本块以 `"\n"` 连接成 `output`，含非文本块则 `output_has_non_text = true`。
- 用量（token）不进入本版模型：按 `message.id` 重复出现、容易重复计数，主链路也不需要。schema 文档记为"未对齐 OTel 的 usage 属性"。

### D5 动作类型与文件触达

| 工具名 | kind | 文件触达 |
|---|---|---|
| `Read` | read | `file_path` → read |
| `Write` | write | `file_path`，没有则 `path` → write |
| `Edit` | edit | `file_path` → write |
| `MultiEdit` | edit | `file_path` → write |
| `NotebookEdit` | edit | `notebook_path` → write |
| `Bash`、`PowerShell` | command | 无 |
| `Grep`、`Glob` | search | 无（参数是目录或模式） |
| `mcp__*` | mcp | 无 |
| `Agent`、`Task` | subagent | 无 |
| 其他 | other | 无 |

- 编辑工具两套新旧文本参数名（`old_string`/`new_string` 与 `old_text`/`new_text`）原样保存在 `input` 里，不影响文件触达。所以规格只要求"两种参数名的编辑都能产生触达"，不对文本参数提要求。
- 路径取字符串原样。参数缺失或类型不对时，不产生触达。
- `search` 是 proposal 动作列表之外的有意新增：搜索调用占比不小，归为 `other` 会掩盖它。
- 映射集中写在一个函数里。把某个工具从 `other` 改到别的类型，或改变触达规则，都要把 `parser.version` 加 1（同样的输入得到了不同的结果）。

### D6 时间戳用 chrono 解析

- 依赖写 `chrono = { version = "0.4", default-features = false, features = ["std"] }`，用 `DateTime::parse_from_rfc3339`，再取 `timestamp_millis()`。
- **理由**：`chrono` 已在 `Cargo.lock` 中（0.4.44），加成直接依赖不会引入新的 crate；比手写日历运算（月份天数、大小写、负偏移、小数截断）更可靠。
- 加依赖后，查看 `Cargo.lock` 的差异，确认没有新增 crate。本机如果有 `cargo audit` 就运行一次，结果记入验证记录；没有就记"未运行"及原因。
- 缺失的时间戳计入 `timestamps_missing`，解析失败的计入 `timestamps_invalid`，两种情况的值都为 `None`。
- 超过毫秒的小数部分截断，不四舍五入。

### D7 降级与错误边界

- `parse_session_file(path, kind) -> io::Result<TraceSession>`：只有文件无法读取时才返回 `Err`。
- 以下情况返回 `status = MetadataOnly { reason }`，`turns` 为空，会话 id 取文件名主干，项目和时间能取到就填：
  - 0 字节文件（reason=`empty`）；
  - 文件中没有任何一条 D3 第 5、7、8、9 类的对话记录（reason=`no_conversation_records`），例如全是未知类型，或只有标题记录。

### D8 子 agent

- `discover_session_files(projects_root) -> Vec<SessionFile { path, kind: Main | Subagent { parent_session_id, meta_path: Option } }>`，列出两层：
  - `<目录>/*.jsonl`
  - `<目录>/<会话 id>/subagents/agent-*.jsonl`
- 元信息按顺序找 `agent-X.meta.json`、`agent-X.json`，都没有就为空。
- 子 agent 文件解析成独立的 `TraceSession`。`parent` 的四个字段：
  - `session_id`：取目录名
  - `tool_call_id`：取元信息里的 `toolUseId`
  - `agent_id`：取首条记录的 `agentId`
  - `agent_type`：取元信息里的 `agentType`
  
  取不到的为空。子 agent 文件中 `isSidechain=true` 是正常的，不计入 `records_sidechain_in_main`。
- 理由：子 agent 的动作也会触达文件，必须采集。作为带父链接的独立会话，N2 可以按文件增量处理。

### D9 测试数据

fixture 全部手写、虚构，例如路径用 `C:\work\demo` 和 `/home/demo/proj`。字段结构按核查得到的字段名构造，覆盖面按规格中的场景。

### D10 冒烟运行（真实数据的例外）

- 项目规则规定"新增测试只用临时目录，不读取用户真实数据"。冒烟运行是 proposal 验收第 8 条，已经用户确认，按例外处理，并加三道限制：
  - 标为 `#[ignore]`，另外要求环境变量 `CODETRAIL_SMOKE=1`，没有设置就直接返回。
  - 只打印汇总数字：文件数、两种状态各多少、各类动作数、诊断汇总、跨文件重复的 `record_id` 与 `call_id` 数量。不用 `assert_eq!` 去比较解析内容，不打印任何路径、`Debug` 输出或内容。
  - CI 里不运行。

### D11 阶段 5 审查后的修订（2026-12-11）

独立审查提出的意见经只读结构核查后，改了下面几处。它们都发生在任何数据落盘之前，`parser.version` 和 `schema_version` 仍是 1。

- **非人工输入按文本块区分，不再按整条记录**（D3 第 8 条已改写）。原来看的是整条记录的文本开头。核查发现本机有 141 条输入记录，第一个文本块是系统提醒，后面才是用户真正的话，原实现把它们整条丢掉了。改后冒烟运行的用户轮次从 2515 变为 2666，计入“系统提醒”的记录从 146 变为 8。
- **空的输入类记录不开始轮次**，计入 `records_non_human_input["<empty>"]`。真实数据里是 0 条，只为行为确定。
- **没有调用标识的工具调用计入新的诊断 `actions_without_id`**，不再无声丢弃。真实数据里是 0 条。
- **工具结果把结束时间记在发起调用的那一轮上**，不是当前轮。结果可能在下一轮开始之后才到。重复的结果和找不到调用的结果不影响任何轮次的时间。
- **会话的起止时间看所有没被跳过的记录**，包括标题和未知类型的记录，与 D2 的字面一致；原实现漏掉了这两类。缺失和无效时间的计数仍只针对 `user` 和 `assistant` 记录。
- **文件开头的 UTF-8 BOM 被去掉**，不再让第一条记录变成无效行。
- **`Diagnostics` 读取时缺少的计数当作 0**，这样“新增诊断计数是兼容变更”对新旧两个方向都成立。
- **跨文件去重规则里“复制来的历史”的判断改了**，见 `trace-schema.md`：子 agent 会话的记录带的是父会话的标识，要和 `parent.session_id` 比，不能和文件名比。只改文档，解析结果不变。

没有采纳的意见及理由记在 `verification.md` 的“审查”表里。

## Compatibility

- 现有命令、前端和统计都不变；新模块不被任何已有代码调用。
- schema 兼容规则，写进 `trace-schema.md`：
  - 新增可选字段或新增枚举值算兼容变更，`schema_version` 不变。
  - 删除、改名、改变含义或类型，算破坏性变更，`schema_version` 加 1。
  - 下游必须忽略未知字段，并把未知枚举值当作 `other`。实现上，`ActionKind`、`TurnKind`、`SourceKind` 都带 `#[serde(other)]` 的兜底变体，结构体不用 `deny_unknown_fields`，并用一个反序列化测试验证。
- 解析规则变化时，`parser.version` 加 1，供 N2 判断是否需要重新解析。

## Regression Scope

- `cargo test`：原有 76 个测试全部通过。
- `cargo clippy`：不新增警告。
- `npm run lint`、`npm test`、`npm run build`：照常运行一次。
- `Cargo.lock` 差异：除了 `chrono` 变成直接依赖之外，没有新的 crate。

## Rollback

删除 `src-tauri/src/trace/` 和 fixture，去掉 `mod trace;` 和 `chrono` 依赖，还原两份文档。不涉及数据和外部状态。

## Checkpoints

- **CP1 模型**：`model.rs`、`time.rs`、`chrono` 依赖、`trace-schema.md`（含 OTel 对照表和跨文件去重规则）。验证：序列化与版本号、空值、未知枚举与未知字段的反序列化、时间解析（偏移、截断、缺失、无效）。
- **CP2 主会话解析**：记录分类、轮次切分、去重、动作类型、文件触达、结果回填、诊断与降级。验证：主会话相关的规格场景。
- **CP3 子 agent、发现与收尾**：子 agent 解析与父链接（两种元信息命名、缺元信息）、`discover_session_files`、冒烟运行、`domain-model.md` 更新、全量回归。

## Risks / Trade-offs

- [Claude Code 的记录格式不是公开契约，会变] → 未知类型和非人工输入标记都单独计数；解析器版本可以递增；整个文件不识别时降级。冒烟运行的数字作为以后的对比基线。
- [新的非人工输入标记会被当成普通输入，产生噪音轮次] → 标记集中在一个常量里；冒烟运行时人工看 `user` 轮次数是否异常。
- [不还原 `parentUuid` 分叉：回退或编辑后放弃的分支会与正在用的分支交错排列] → 记为已知局限。被放弃分支上的动作确实发生过，它们的文件触达仍然保留。以后要还原分叉，在 `Turn` 上加 `parent_record_id`，这属于兼容新增。
- [跨文件复制的历史在 N2 实现去重之前会重复] → 本任务不落盘，不会产生重复数据。去重键已在模型中，规则写进 schema 文档。
- [不采集 thinking 和用量，会丢信息] → MVP 不需要；schema 文档写明"未采集"；以后加属于兼容新增。
- [`output` 可能很大] → 本任务不落盘；容量和截断策略在 N2 定。
- [`SourceRef.path` 和 `input` 含绝对路径，其中有操作系统用户名；`input` 和 `output` 可能含明文密钥] → 本任务不对外暴露。记给 N6：入库时遮蔽密钥，同时评估是否把用户主目录替换成 `~`。
- [项目取首个 `cwd` 会把一些会话归错] → 用户已接受；文件触达按真实路径记录；N5 提供手动归属。

## Open Questions

- （已解决，2026-12-11，任务 1.4）OTel 的 span 名称和类型的建议已从 `open-telemetry/semantic-conventions-genai` 的 `docs/gen-ai/` 读到：工具调用是 `execute_tool {工具名}`、`INTERNAL`；进程内 agent 调用是 `invoke_agent {agent 名}`、`INTERNAL`；推理是 `chat {模型名}`、`CLIENT`；全部标为 Development；没有“轮次”和文件触达。结论写进了 `trace-schema.md` 的对照表，不影响模型。
