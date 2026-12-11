# Tasks

检查点（L3）：CP1 = 1.x，CP2 = 2.x，CP3 = 3.x 加 4.x。每个检查点完成后停下，等用户确认再继续，并各留一个提交作为恢复点。

通用约定：
- Rust 测试命令都带 `--manifest-path src-tauri/Cargo.toml`，下面简写为 `cargo test …`。
- fixture 一律手写、虚构（D9），放在 `src-tauri/tests/fixtures/claude_code/`，测试里用 `concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/…")` 定位。
- 需要目录结构的测试把 fixture 复制进 `std::env::temp_dir()` 下的唯一子目录，与现有测试的写法一致。
- 含反斜杠的 Windows 路径字面量只用编辑工具写。

## 1. 模型、时间与 schema 文档（CP1）

- [x] 1.1 记录回归起点，加 `chrono` 依赖和空的 `trace` 模块
  - Files: `src-tauri/Cargo.toml`、`src-tauri/Cargo.lock`、`src-tauri/src/main.rs`（只加 `mod trace;`）、`src-tauri/src/trace/mod.rs`（新增）
  - Steps:
    - 改动前运行 `cargo clippy …` 和 `cargo test …`，把警告数和测试数记进 `verification.md` 作为基线。
    - 按 D6 加 `chrono = { version = "0.4", default-features = false, features = ["std"] }`。
    - 新建 `trace/mod.rs`，声明 `model`、`time` 子模块（先建空文件）。
  - Verify:
    - `cargo check …` 退出码 0。
    - `git diff src-tauri/Cargo.lock` 只出现 `chrono` 依赖关系的变化，没有新的 `[[package]]` 条目。
    - 本机有 `cargo audit` 就运行并记录结果，没有就在验证记录里写“未运行”及原因。
  - No test needed: 只加依赖和空模块，不改行为。

- [x] 1.2 时间戳解析 `time.rs`
  - Files: `src-tauri/src/trace/time.rs`
  - Steps:
    - 先写会失败的测试。
    - 实现 `parse_timestamp_ms(&serde_json::Value) -> TimestampParse`，返回三种结果：有效（i64 毫秒）、缺失、无效。用 `DateTime::parse_from_rfc3339` 加 `timestamp_millis()`，超过毫秒的部分截断。
  - Verify: `cargo test … trace::time` 通过，覆盖以下场景：
    - `Z` 结尾的时间；
    - `+08:00` 和 `-05:00` 偏移换算成同一个 UTC 毫秒；
    - `.1239` 截断为 `.123`；
    - 缺少字段返回“缺失”，非字符串或无法解析的字符串返回“无效”。
  - Depends on: 1.1

- [x] 1.3 模型类型 `model.rs`
  - Files: `src-tauri/src/trace/model.rs`
  - Steps:
    - 先写会失败的测试。
    - 按 D2 定义类型：`TraceSession`、`ParserInfo`、`SourceKind`、`ParentLink`、`Turn`、`TurnKind`、`Action`、`ActionKind`、`FileTouch`、`FileAccess`、`ParseStatus`、`Diagnostics`、`SourceRef`。
    - 常量 `SCHEMA_VERSION = 1`。
    - `ActionKind`、`TurnKind`、`SourceKind` 各带一个 `#[serde(other)]` 兜底变体，序列化用 `snake_case`。
    - 结构体不用 `deny_unknown_fields`；`Option` 序列化为 `null`，不跳过。
    - 入口暂时未被调用，按 Impact Analysis 加 `#[cfg_attr(not(test), allow(dead_code))]`，并注明“N2 接入后移除”。
  - Verify: `cargo test … trace::model` 通过，覆盖 trace-model 规格的以下场景：
    - “序列化结果含版本号”
    - “来源未提供分支与成败”：`git_branch`、`is_error` 为 `null`
    - “读取较新版本写出的 JSON”：多出的字段被忽略，未知的 `kind` 读成兜底变体
  - Depends on: 1.1

- [x] 1.4 写 `trace-schema.md`
  - Files: `.viberigor/artifacts/project/architecture/trace-schema.md`（新增）
  - Steps:
    - 写 6 个概念、每个字段的含义和是否可为空、`schema_version` 与 `parser.version` 的递增规则、兼容规则（Compatibility 一节）。
    - 写跨文件去重键与归属规则：`(source, record_id)` 和 `(source, call_id)`，归属 `origin_session_id`，由 N2 实现。
    - 写 OTel 对照表，含不对齐的项及原因：文件触达、轮次、用量未采集、thinking 未采集。
    - 先查 `open-telemetry/semantic-conventions-genai` 仓库里 span 名称和类型的建议，结论写进对照表的备注，同时关闭 design.md 的 Open Question。
  - Verify: 逐项对照验收第 1 条和 1.3 的类型定义：每个字段都出现在文档里，文档里的每个字段都存在于代码中。
  - No test needed: 文档。
  - Depends on: 1.3

## 2. 主会话解析（CP2）

- [x] 2.1 主会话 fixture
  - Files: `src-tauri/tests/fixtures/claude_code/main/<虚构会话 id>.jsonl`（新增）
  - Steps: 按核查得到的字段名手写一个主会话，依次包含：
    - 首个轮次之前的一条 assistant 文本；
    - 普通问答，以及被拆成多条记录的同一个 `message.id`；
    - `Read`、`Write`（用 `path` 和 `file_text`）、`Edit`（`old_string`/`new_string`）、`Edit`（`old_text`/`new_text`）、`MultiEdit`、`NotebookEdit`；
    - `Bash`、`Grep`、一个 `mcp__demo__x`、一个 `Agent` 调用；
    - 一个没有结果的调用，一个结果重复两次的调用，一个结果找不到对应调用；
    - 斜杠命令、`<task-notification>`、`<system-reminder>`、`isMeta` 注入、`isCompactSummary`；
    - 中途切换 `cwd`，以及一个项目目录之外的文件；
    - 一行无法解析的 JSON、一种未知的记录类型、一条 `system` 记录、一条 `custom-title`；
    - 同一 `uuid` 和同一 `tool_use` id 在文件内各重复一次；
    - 一条记录的 `sessionId` 不同于文件名（模拟复制来的历史）；
    - 一条记录缺 `timestamp`，一条记录的 `timestamp` 无效，部分记录没有 `gitBranch`。
  - Verify: 文件里没有真实路径、用户名或内容。用 `grep` 检查，不含本机用户目录名和真实项目名。
  - No test needed: 测试数据，由 2.2 到 2.5 的测试使用。

- [x] 2.2 记录分类与轮次切分
  - Files: `src-tauri/src/trace/claude_code.rs`（新增）、`src-tauri/src/trace/mod.rs`
  - Steps:
    - 先写会失败的测试。
    - 实现 `parse_session_file(path, SessionKind) -> io::Result<TraceSession>` 的骨架：逐行读取，记行号，按 D3 的 10 条规则依次判断。
    - 非人工输入的标记集中在一个常量里。
    - 会话层字段：`source_session_id`、`observed_session_ids`、首个 `cwd`、首个非空 `gitBranch`、标题、起止时间、`models`。
  - Verify: `cargo test … trace::claude_code` 通过，覆盖 claude-code-ingest 规格的以下场景：
    - “工具结果不切分轮次”
    - “系统注入和非人工输入不算用户输入”
    - “斜杠命令”
    - “压缩摘要”
    - “先有助手内容”
    - “中途切换目录”
    - “一行损坏”
    - 以及 trace-model 规格的“复制来的历史保留原始会话标识”
  - Depends on: 1.2, 1.3, 2.1

- [x] 2.3 动作识别、去重与结果回填
  - Files: `src-tauri/src/trace/claude_code.rs`
  - Steps:
    - 先写会失败的测试。
    - 按 D5 写工具名到 kind 的映射函数。
    - 按 D4 实现文件内的动作去重、按 `tool_use_id` 回填结果（第一条结果生效）、`output` 与 `output_has_non_text`、`is_error` 原样保留或为空。
  - Verify: `cargo test … trace::claude_code` 通过，覆盖以下场景：
    - claude-code-ingest：“同一调用出现两次”“调用与结果配对”“调用没有结果”
    - trace-model：“未知工具”（kind 为 `other`，保留原工具名）
    - 诊断里的 `actions_duplicate`、`results_duplicate`、`results_without_call` 计数与 fixture 一致
  - Depends on: 2.2

- [x] 2.4 文件触达
  - Files: `src-tauri/src/trace/claude_code.rs`
  - Steps:
    - 先写会失败的测试。
    - 按 D5 的表从参数提取触达；路径取原样字符串；参数缺失或类型不对时不产生触达。
  - Verify: `cargo test … trace::claude_code` 通过，覆盖以下场景：
    - claude-code-ingest：“写工具使用另一种参数名”“两种编辑参数写法”“多处编辑和笔记本编辑”“命令不推断文件”“项目目录之外的文件”
    - trace-model：“编辑产生写触达”
  - Depends on: 2.3

- [x] 2.5 溯源、时间与降级
  - Files: `src-tauri/src/trace/claude_code.rs`、`src-tauri/tests/fixtures/claude_code/degraded/`（新增：0 字节文件、只有未知类型和标题的文件）
  - Steps:
    - 先写会失败的测试。
    - 给每个轮次和动作填 `source_ref`（文件路径加行号）、`record_id`、`origin_session_id` 和时间。
    - 实现 D7 的两种 `MetadataOnly`；只有文件无法读取时才返回 `Err`。
  - Verify: `cargo test … trace::claude_code` 通过，覆盖以下场景：
    - trace-model：“动作带溯源引用”“缺少时间”“无法解析的时间”，以及 `timestamps_missing`、`timestamps_invalid` 计数
    - claude-code-ingest：“完全陌生的格式”“空文件”
    - 一个不存在的路径返回 `Err`
  - Depends on: 2.4

- [x] 2.6 CP2 改坏复核
  - Files: 无（临时改动，复核后还原）
  - Steps: 逐个临时改坏以下 3 处实现，确认对应测试变红，然后还原：
    - 把非人工输入当成普通输入；
    - 结果回填改成最后一条生效；
    - `Write` 不再识别 `path`。
  - Verify:
    - 3 次改坏各有至少一条测试失败，结果记进 `verification.md`。
    - 还原后 `cargo test … trace::` 全部通过，`git diff` 中 `claude_code.rs` 与复核前一致。
  - No test needed: 验证测试本身是否有效，不改行为。
  - Depends on: 2.5

## 3. 子 agent 与发现（CP3）

- [x] 3.1 子 agent fixture 与解析
  - Files:
    - `src-tauri/tests/fixtures/claude_code/main/<会话 id>/subagents/agent-a1.jsonl` 和 `agent-a1.meta.json`
    - 同目录的 `agent-a2.jsonl` 和 `agent-a2.json`（另一种元信息命名）
    - 同目录的 `agent-a3.jsonl`（没有元信息）
    - `src-tauri/src/trace/claude_code.rs`
  - Steps:
    - 先写会失败的测试。
    - `SessionKind::Subagent { parent_session_id, meta_path }` 时，按 D8 填 `parent`。
    - 子 agent 文件里 `isSidechain=true` 是正常记录，不计入 `records_sidechain_in_main`。
  - Verify: `cargo test … trace::claude_code` 通过，覆盖 claude-code-ingest 的“子 agent 与父调用关联”（两种元信息命名各一例）和“没有元信息”；a1 的 `parent.tool_call_id` 等于主会话 fixture 里 `Agent` 调用的 id。
  - Depends on: 2.5

- [x] 3.2 `discover_session_files`
  - Files: `src-tauri/src/trace/claude_code.rs`
  - Steps:
    - 先写会失败的测试：把 fixture 目录复制进临时目录，作为 `projects_root`，再额外放一个无关的非 `.jsonl` 文件。
    - 用 `walkdir` 实现 D8 的两层发现与元信息查找（先找 `.meta.json`，再找 `.json`）。
    - 输出按路径排序，保证结果稳定。
  - Verify: `cargo test … trace::claude_code::discover` 通过，覆盖“主会话与子 agent 都被列出”：1 个主会话加 3 个子 agent，元信息路径分别指向 `.meta.json`、`.json` 和空；无关文件不出现；根目录不存在时返回空列表。
  - Depends on: 3.1

- [x] 3.3 冒烟运行
  - Files: `src-tauri/src/trace/claude_code.rs`（`#[cfg(test)]` 里的 `smoke` 测试）
  - Steps:
    - 按 D10 写一个 `#[ignore]` 测试，没有 `CODETRAIL_SMOKE=1` 就直接返回。
    - 用 `dirs::home_dir()` 加 `.claude/projects` 调用发现与解析，只打印汇总数字：文件数、两种状态各多少、各类动作数、诊断汇总、跨文件重复的 `record_id` 与 `call_id` 数量。
    - 不打印任何路径、`Debug` 输出或内容。
  - Verify:
    - `cargo test … smoke -- --ignored --nocapture`（不设环境变量）：通过，没有输出。
    - 设 `CODETRAIL_SMOKE=1` 后再运行一次：只输出数字。把数字记进 `verification.md`，与 design.md 的核查数字对照（主会话 104 个、子 agent 341 个、跨文件重复的调用约 7054 次），差异写明原因。
    - 默认的 `cargo test …` 不运行它（显示为 ignored）。
  - Depends on: 3.2

## 4. 收尾与集成检查（CP3）

- [x] 4.1 更新 `domain-model.md`
  - Files: `.viberigor/artifacts/project/architecture/domain-model.md`
  - Steps: 加入会话、轮次、动作、文件触达、来源、解析器版本、原始会话标识等术语，指向 `trace-schema.md`；与现有术语冲突的地方写明区别。
  - Verify: 文档里的术语与 `model.rs` 的类型名一一对应。
  - No test needed: 文档。
  - Depends on: 1.4

- [x] 4.2 本需求的集成检查
  - Files: `.viberigor/changes/add-trace-model-and-claude-code-parser/verification.md`
  - Steps: 逐条对照 proposal 的 9 条验收，每条写出依据：哪个测试名或命令，以及结果。
  - Verify:
    - `cargo test …`：原有测试数不变并全部通过，新增测试全部通过，冒烟测试显示为 ignored。
    - `cargo clippy …` 的警告数不超过 1.1 记录的基线。
    - 验收 1 到 9 都有对应的测试名或命令输出。
  - No test needed: 汇总检查，不改行为。
  - Depends on: 3.3, 4.1

## 5. 阶段 5 审查后的修复

审查意见改变了解析行为，按流程先更新了规格变更和 design.md（D11），再照阶段 4 的循环执行。

- [x] 5.1 非人工输入按文本块区分，空输入不开始轮次
  - Files: `src-tauri/src/trace/claude_code.rs`、`specs/claude-code-ingest/spec.md`、`design.md`
  - Steps: 先写会失败的测试；`UserInput::from_content` 去掉以非人工标记开头的文本块并记下标记；去掉后什么都不剩的记录只计数（空记录记在 `<empty>` 下），否则按剩下文本的开头区分命令和普通输入。
  - Verify: `cargo test … trace::claude_code` 通过，覆盖规格新增的「提醒块与真实输入在同一条记录里」「没有内容的输入」，以及 `reminder_block_before_a_slash_command_still_gives_a_command_turn`、`image_only_input_starts_a_user_turn`；冒烟运行里计入系统提醒的记录数明显下降。
  - Depends on: 2.2

- [x] 5.2 没有标识的调用计数、结果归属的轮次、会话起止时间、BOM、诊断默认值
  - Files: `src-tauri/src/trace/claude_code.rs`、`src-tauri/src/trace/model.rs`、`specs/claude-code-ingest/spec.md`
  - Steps: 先写会失败的测试；加诊断 `actions_without_id`；结果的时间记到发起调用的轮次；所有没被跳过的记录都参与会话起止时间；去掉文件开头的 BOM；`Diagnostics` 加 `#[serde(default)]`。
  - Verify: `cargo test … trace::` 通过，覆盖规格新增的「调用没有标识」，以及 `a_late_result_extends_the_turn_that_made_the_call`、`session_times_span_every_kept_record`、`a_utf8_bom_does_not_cost_the_first_record`、`reads_json_written_before_a_counter_was_added`、`text_next_to_a_tool_result_does_not_start_a_turn`。
  - Depends on: 2.5

- [x] 5.3 文档跟上：去重规则、计数范围、新字段
  - Files: `.viberigor/artifacts/project/architecture/trace-schema.md`、`.viberigor/artifacts/project/architecture/domain-model.md`
  - Steps: 改写“复制来的历史”的判断（子 agent 与父会话标识比较）；补 `actions_without_id`、`<empty>`、时间计数的范围、轮次结束时间的含义。
  - Verify: 脚本核对 `model.rs` 的字段都在 `trace-schema.md` 里。
  - No test needed: 文档。
  - Depends on: 5.1, 5.2
