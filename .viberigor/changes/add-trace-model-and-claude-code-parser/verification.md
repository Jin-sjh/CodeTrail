# 验证记录：add-trace-model-and-claude-code-parser

任务起点提交：a545325

## 任务验证

每个任务完成时追加一行。只有这里有通过记录的任务才能在 `tasks.md` 里打勾。

| 任务 | 运行的命令或检查 | 结果 | 备注 |
|---|---|---|---|
| 基线 | `cargo clippy --manifest-path src-tauri/Cargo.toml`；`cargo test --manifest-path src-tauri/Cargo.toml` | clippy 7 个警告（全在 bin）；76 passed，0 failed，0 ignored | 改动前在 a545325 上运行，作为“不新增警告”和“原有测试不受影响”的对照 |
| 1.1 | `cargo check --manifest-path src-tauri/Cargo.toml`；`git diff src-tauri/Cargo.lock`；`cargo audit --version` | check 退出码 0；`Cargo.lock` 只在 `code-trail` 的依赖列表里多一行 `"chrono"`，没有新的 `[[package]]`；`cargo audit` 未运行 | 本机没有安装 `cargo audit`（`error: no such command`）。check 有一条 `unused dependency chrono` 的清单警告，1.2 用上后消失 |
| 1.2 | `cargo test --manifest-path src-tauri/Cargo.toml trace::time`；`cargo clippy --manifest-path src-tauri/Cargo.toml` | 6 passed，0 failed；clippy 7 个警告，与基线相同，`trace` 下没有警告，`unused dependency chrono` 已消失 | 先写测试加空实现：6 个里 4 个失败。`absent_or_null_is_missing` 和 `offsets_convert_to_the_same_utc_instant` 在空实现下就通过（空实现恒返回“缺失”），前者属于约束类测试，后者的换算值由 `utc_z_suffix` 的固定毫秒数把关 |
| 1.3 | `cargo test --manifest-path src-tauri/Cargo.toml trace::model`；`cargo clippy …`；`cargo test …`（全量） | 5 passed，0 failed；clippy 7 个警告，与基线相同；全量 87 passed（原有 76 加新增 11），0 failed | 测试与类型同时写出，所以做了一次改坏复核：去掉三个 `#[serde(other)]`、`rename_all`，并把 `SCHEMA_VERSION` 改成 0，5 个测试里 3 个失败（版本号、枚举写法、读取较新 JSON）；还原后全部通过。`missing_fields_serialize_as_null_not_defaults` 和往返测试在改坏时仍通过，它们防的是以后有人加 `skip_serializing_if` 或改字段 |
| 1.4 | 脚本核对：`model.rs` 里每个 `pub` 字段名是否出现在 `trace-schema.md`；文档“字段”一节的每个名字是否在代码里；人工对照验收第 1 条 | 代码的 63 个字段全部在文档里；文档里多出的 11 个名字都是枚举取值，对应枚举变体；6 个概念、可空性、两个版本号、兼容规则、OTel 对照表（含未对齐项及原因）、跨文件去重规则都已写入 | OTel 文档由取网页的子 agent 读取 `semantic-conventions-genai` 仓库 6 个页面后转述；推理和远程 agent 两页只读了属性表，文档末尾已注明。`.viberigor/README.md` 的索引还没有加这份文档，留到 4.1 一起处理 |
| 2.1 | Python 逐行 `json.loads`；`grep -c` 检查本机用户目录名、账号名、组织名和真实项目名（具体字样不写进仓库） | 47 行，只有第 10 行不是合法 JSON（有意为之）；grep 计数 0 | fixture 全部手写、虚构（路径 `C:workdemo`、`/home/demo/proj`，会话标识 `demo-session-0001`）。写之前又做了一次只读核查，只取记录类型名、字段名和数量（24 种类型、`custom-title` 的字段是 `customTitle`、工具结果的内容是字符串或块数组），不读内容 |
| 2.2 | `cargo test --manifest-path src-tauri/Cargo.toml trace::claude_code`；`cargo clippy …` | 13 passed，0 failed；clippy 7 个警告，与基线相同 | 先写测试加空实现（不读任何行）：13 个里 12 个失败；`sidechain_records_in_a_main_file_are_left_out` 是“不得发生”类测试，空实现下就通过。接上逐行处理后全部通过。本任务里动作只有调用标识、工具名和参数，类型、去重、结果、文件触达、时间留给 2.3–2.5 |
| 2.3 | `cargo test --manifest-path src-tauri/Cargo.toml trace::claude_code`；`cargo clippy …` | 21 passed，0 failed；clippy 7 个警告，与基线相同 | 先加 8 个测试：7 个失败，`unknown_tool_is_other_and_keeps_name_and_input` 在占位实现（类型恒为 `other`）下就通过，它的把关由 `tools_map_to_action_kinds` 里的另外 10 个类型间接完成。实现后全部通过。动作的开始和完成时间也在这一步填了，比任务清单写的早（原定 2.5）。补丁脚本一度把换行转义写成字符串里的真换行，已用编辑工具改回，行为不变 |
| 2.4 | `cargo test --manifest-path src-tauri/Cargo.toml trace::claude_code`；`cargo clippy …` | 28 passed，0 failed；clippy 7 个警告，与基线相同 | 先加 7 个测试：5 个失败；`non_file_tools_yield_no_touch` 和 `missing_or_mistyped_path_yields_no_touch` 是“不得发生”类测试，占位实现（恒返回空）下就通过，2.6 的改坏复核不覆盖它们，它们防的是以后有人给命令或未知工具加上路径推断。实现后全部通过 |
| 2.5 | `cargo test --manifest-path src-tauri/Cargo.toml trace::claude_code`；`cargo clippy …`；`cargo test …`（全量） | 34 passed，0 failed；clippy 7 个警告，与基线相同；全量 121 passed（原有 76 加新增 45），0 failed | 先加 6 个测试和 2 个降级 fixture（0 字节文件、只有标题和未知类型的文件）：5 个失败；`unreadable_file_is_the_only_error` 在实现前就通过（读文件失败本来就返回错误），属约束类测试。补丁脚本第一次因反斜杠转义没匹配上，断言在写入前拦下，文件未被改动；含反斜杠的那一处改用编辑工具 |
| 2.6 | 逐个临时改坏 `claude_code.rs` 后运行 `cargo test … trace::claude_code`，每次用 `git checkout` 还原 | 改坏 1（非人工输入当成普通输入）：10 个测试失败；改坏 2（去掉“第一条结果生效”的提前返回）：1 个失败（`first_result_wins_and_later_ones_are_counted`）；改坏 3（`Write` 不再识别 `path`）：1 个失败（`write_accepts_the_alternative_path_parameter`）；还原后 34 passed，`git status` 干净 | 改坏 2 和 3 各只有 1 个测试把关，属预期：每条行为对应一个场景 |
| 3.1 | `cargo test --manifest-path src-tauri/Cargo.toml trace::claude_code`；`cargo clippy …`；fixture 的 `grep -rc` 真实名字检查 | 39 passed，0 failed；clippy 7 个警告，与基线相同；5 个子 agent fixture 文件的 grep 计数都是 0 | 先加 5 个测试和 fixture（a1 带 `.meta.json`，a2 带 `.json`，a3 没有元信息）：4 个失败；`subagent_file_parses_as_its_own_session` 在实现前就通过，因为解析本身不依赖父链接。实现后全部通过。子 agent 会话的 `source_session_id` 取文件名主干（如 `agent-a1`），文件内记录的会话标识是父会话的，体现在 `observed_session_ids` 里 |
| 3.2 | `cargo test --manifest-path src-tauri/Cargo.toml trace::claude_code`；`cargo clippy …`；运行后检查临时目录 | 42 passed，0 failed；clippy 7 个警告，与基线相同；测试通过后临时目录里没有残留的 `codetrail-trace-*` | 先加 3 个测试加空实现：2 个失败；`discover_on_a_missing_root_is_empty` 在空实现下就通过，属约束类测试。测试把 fixture 复制进系统临时目录下的唯一子目录，再放入 5 个不该被列出的文件（非 jsonl、层级不对、不在 `subagents` 下、不以 `agent-` 开头）。失败的那次运行留下 2 个临时目录，已手工删除 |
| 3.3 | ① `cargo test … smoke_real_sessions -- --ignored --nocapture`（不设环境变量）；② 同一命令前加 `CODETRAIL_SMOKE=1`；③ `cargo test …`（全量）；④ 临时目录里的独立 Python 统计（只数数量）与 ② 背靠背对照 | ① 通过，没有任何输出；② 只输出以 `smoke:` 开头的数字行，汇总见下方“冒烟运行的数字”；③ 129 passed，0 failed，1 ignored（就是冒烟测试）；④ 文件数、各类动作数、跨文件重复的调用数、压缩摘要数、系统注入数全部一致，只有命令类动作差 1、总行数差 12，是两次运行之间本会话自己又写了几行 | 冒烟运行读取本机真实会话目录，是经确认的例外（design.md D10）。仓库里只记汇总数字，不含路径和内容 |
| 4.1 | 脚本核对：`model.rs` 的每个公开类型名和常量名是否出现在 `domain-model.md`；`node .claude/skills/vr-onboard/scripts/manifest.mjs record .viberigor/README.md` | 14 个名字全部出现；README 的哈希已重新登记（输出 `recorded`） | 术语表新增“统一 Trace 模型（v2）”一节，写明“会话”“动作”“时间”与现有统计口径的区别。`.viberigor/README.md` 的索引加了 `trace-schema.md`（任务清单里没有列这个文件，是 1.4 留下的） |
| 4.2 | `cargo test --manifest-path src-tauri/Cargo.toml`；`cargo clippy …`；`git diff --stat a545325..HEAD -- src package.json package-lock.json`；逐条填“验收条件”表并用脚本核对表中引用的 19 个测试名都存在 | 129 passed，0 failed，1 ignored；clippy 7 个警告，与基线相同；前端路径的差异为空；9 条验收里 8 条满足，第 9 条的 Rust 部分满足、前端三条命令留到阶段 5；第 8 条有一处措辞待用户确认 | 见下方“验收条件” |

### 冒烟运行的数字（任务 3.3，2026-12-11）

只读解析本机 `~/.claude/projects`，只有汇总数字。以后格式变化时拿它作对比基线。

| 项 | 数字 |
|---|---|
| 文件 | 主会话 106，子 agent 344（其中 319 个有元信息） |
| 解析状态 | 完整 450，仅元信息 0，读不了 0 |
| 轮次 | 用户 2515，命令 132，压缩摘要 118，隐式 9 |
| 动作 | 读 2977，写 1913，编辑 1644，命令 15516，搜索 1599，MCP 4457，子 agent 407，其他 2745；没有结果的 4 个，标为出错的 801 个 |
| 文件触达 | 读 2977，写 3557 |
| 子 agent 父链接 | 带调用标识 319（等于有元信息的个数），带 agent 标识 344 |
| 跨文件重复 | 轮次的记录标识多出现 881 次，调用标识多出现 10004 次；带有复制历史的会话 24 个 |
| 诊断 | 总行数 232748；无效行 0；文件内重复的记录、动作、结果都是 0；找不到调用的结果 0；未知类型 0；已知无关类型 132783；系统注入 1033；主会话里的旁支记录 0；缺失时间 0；无效时间 0 |
| 非人工输入 | 任务通知 373，系统提醒 146，本地命令输出 98，中断提示 38 |

与 design.md 里阶段 2 核查数字的差异：

- 主会话 104 变 106、子 agent 341 变 344：阶段 2 之后本机又产生了新的会话，包括正在进行的这一个。
- 跨文件重复的调用 7054 变 10004：同一原因。本会话很长，又被续接过，每次续接都会把历史再复制一遍。独立的 Python 统计得到的也是 10004。
- 用户轮次 2515 比阶段 2 统计的“普通输入 2239”多 276。数据在这期间增长了，但两次统计的口径是否完全一致没有逐条核对，所以这个差值没有被完全解释。四类非人工输入的数量与阶段 2 接近（任务通知 372 对 373、系统提醒 140 对 146、本地命令输出 90 对 98、中断提示 36 对 38），说明标记识别在起作用。

## 规格一致性

<`vr-spec-verify` 的汇总表、问题清单和结论。CRITICAL 写明如何修复；WARNING 写明已修复或留待用户确认的理由。检查不可用而改为手工检查时在这里注明。>

## 回归验证

失败项逐个对照测试基线，标明是新增还是历史遗留。

| 类别 | 命令 | 结果 | 新增失败 | 历史遗留 |
|---|---|---|---|---|
| 静态检查 | | | | |
| 单元 | | | | |
| 集成 | | | | |
| 兼容性回归 | | | | |
| 端到端 | | | | |
| 性能与安全 | | | | |

没有运行的类别写明原因。

## 审查

| 意见 | 来源 | 处理 |
|---|---|---|

## QA

<实测的路径和结果。没有浏览器工具时写“未做真实浏览器验证”，并写明用什么代替。>

## 验收条件

对应 `proposal.md` 的验收条件，逐条给出证据。

| 验收条件 | 证据（测试名、命令输出或可观察结果） | 结论 |
|---|---|---|
| 1 模型说明文档 | `.viberigor/artifacts/project/architecture/trace-schema.md`：6 个概念、每个字段的含义与可空性、`schema_version` 与 `parser.version`、兼容规则、OTel 对照表（含未对齐项及原因）、跨文件去重规则。任务 1.4 的脚本核对：代码的 63 个字段全部在文档里 | 满足 |
| 2 版本号可读取并出现在 JSON 里 | 常量 `trace::model::SCHEMA_VERSION`；测试 `trace::model::tests::serialized_session_carries_schema_and_parser_version` | 满足 |
| 3 虚构 fixture 与解析结果 | fixture：`src-tauri/tests/fixtures/claude_code/main/demo-session-0001.jsonl` 及其 `subagents/` 下 3 个子 agent。测试：`turns_are_split_by_user_input`（轮次数与类型）、`tools_map_to_action_kinds`（读、写、编辑、命令、MCP、子 agent、其他）、`read_yields_a_read_touch` 等 7 个文件触达测试（路径与方向）、`result_is_backfilled_into_its_call` 与 `turns_carry_start_and_end_times`（时间）、`a_broken_line_is_skipped_and_counted`（坏行与未知类型）、`subagent_links_to_the_parent_call`（子 agent） | 满足 |
| 4 中途改变工作目录 | `project_is_the_first_working_directory`、`a_file_outside_the_project_is_still_touched` | 满足 |
| 5 缺失字段为空 | `trace::model::tests::missing_fields_serialize_as_null_not_defaults`、`missing_error_flag_stays_empty`、`missing_and_invalid_timestamps_are_counted_separately`、`a_call_without_result_has_empty_outcome`；fixture 第 3 行没有分支，第 43 行没有时间 | 满足 |
| 6 降级与单行损坏 | `unrecognised_file_degrades_to_metadata_only`、`empty_file_degrades_to_metadata_only`、`a_broken_line_is_skipped_and_counted`、`unreadable_file_is_the_only_error` | 满足 |
| 7 解析器版本与溯源引用 | `session_level_fields`（解析器名与版本）、`actions_carry_provenance`（文件路径加行号、记录标识、原始会话标识）、`turns_are_split_by_user_input`（轮次的行号） | 满足 |
| 8 只读冒烟运行 | 任务 3.3：`CODETRAIL_SMOKE=1 cargo test … smoke_real_sessions -- --ignored --nocapture`，450 个文件全部完整解析，降级 0 个，各类动作数见“冒烟运行的数字”；输出只有数字。**需要用户确认的一点**：验收写的是“结果不进入仓库”，而任务清单和 design.md 的 Risks 要求把数字留作对比基线。本记录里只放了汇总数字，没有路径和内容；如果汇总数字也不该进仓库，删掉“冒烟运行的数字”一节即可 | 满足，一处待确认 |
| 9 回归 | `cargo test --manifest-path src-tauri/Cargo.toml`：129 passed，0 failed，1 ignored（冒烟测试）；原有 76 个都在其中，新增 53 个。`cargo clippy …`：7 个警告，与基线相同，`trace` 下没有警告。`git diff --stat a545325..HEAD -- src package.json package-lock.json` 为空，前端没有改动；`npm run lint`、`npm test`、`npm run build` 按流程在阶段 5 运行 | Rust 部分满足；前端三条命令待阶段 5 |

## 未覆盖的范围

<没有验证到的行为、环境或数据，以及原因。>

## 交付

变更说明：<项目没有 CHANGELOG 时写在这里；有的话写“见 CHANGELOG”。>

| 步骤 | 状态 | 链接或说明 |
|---|---|---|
| 正式规格已同步 | | |
| PR | | |
| 合并 | | |
| 发布 | | |
| 发布后验证 | | |

本任务记下的范围外问题：<问题清单里的编号和当前状态；没有时写“无”。>
