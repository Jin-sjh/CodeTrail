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
| 5.1 | `cargo test --manifest-path src-tauri/Cargo.toml trace::claude_code`；`CODETRAIL_SMOKE=1 cargo test … smoke_real_sessions -- --ignored --nocapture` | 全部通过；冒烟运行里计入系统提醒的记录从 146 变为 8，用户轮次从 2515 变为 2666，隐式轮次从 9 变为 2 | 先加测试：`reminder_block_before_real_input_is_dropped_but_the_input_kept`、`reminder_block_before_a_slash_command_still_gives_a_command_turn`、`empty_input_records_do_not_start_a_turn` 失败，`image_only_input_starts_a_user_turn` 本来就通过。两次冒烟之间本机数据略有增长（文件 450 变 454），所以差值不全是这次修复带来的；核查脚本数到的受影响记录是 141 条 |
| 5.2 | `cargo test --manifest-path src-tauri/Cargo.toml`（全量）；`cargo clippy …` | 141 passed，0 failed，1 ignored；clippy 7 个警告，与基线相同 | 先加测试：`a_tool_call_without_an_id_is_counted`、`a_late_result_extends_the_turn_that_made_the_call`、`session_times_span_every_kept_record`、`a_utf8_bom_does_not_cost_the_first_record` 失败；`text_next_to_a_tool_result_does_not_start_a_turn` 本来就通过，补它是为了给 D3 第 7 条把关。`turns_carry_start_and_end_times` 的一个期望值随之从 35 秒改为 33 秒：那条找不到调用的结果不再拉长当前轮次。`reads_json_written_before_a_counter_was_added`、`subagent_meta_that_is_not_an_object_is_ignored`、`crlf_line_endings_parse_the_same` 和“没有分支时分支为空”的断言也在这一步加入 |
| 5.3 | 脚本核对 `model.rs` 的每个字段名是否出现在 `trace-schema.md` | 全部出现，包括新增的 `actions_without_id` | 改了跨文件去重规则里“复制来的历史”的判断、几项计数的范围说明 |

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

阶段 5 审查修复之后又跑了一次（2026-12-11 稍晚，这期间本机又多了几个会话文件）：

| 项 | 数字 |
|---|---|
| 文件 | 主会话 109，子 agent 345（其中 320 个有元信息） |
| 解析状态 | 完整 454，仅元信息 0，读不了 0 |
| 轮次 | 用户 2666，命令 132，压缩摘要 119，隐式 2 |
| 动作 | 读 2990，写 1953，编辑 1674，命令 15665，搜索 1599，MCP 4481，子 agent 408，其他 2749；没有结果的 3 个，标为出错的 807 个 |
| 文件触达 | 读 2990，写 3627 |
| 跨文件重复 | 轮次的记录标识多出现 885 次，调用标识多出现 10004 次 |
| 诊断 | 总行数 234922；无效行、文件内重复、找不到调用的结果、没有标识的调用、未知类型、缺失时间、无效时间都是 0；已知无关类型 134103；系统注入 1037 |
| 非人工输入 | 任务通知 374，系统提醒 8，本地命令输出 98，中断提示 38 |

系统提醒从 146 降到 8、用户轮次增加约 150、隐式轮次从 9 降到 2，对应任务 5.1 的修复：原来有 141 条用户输入因为第一个文本块是系统提醒而被整条丢掉，其中几条是会话的第一条输入，所以它们后面的助手内容曾被归进隐式轮次。

与 design.md 里阶段 2 核查数字的差异（按第一次运行的数字）：

- 主会话 104 变 106、子 agent 341 变 344：阶段 2 之后本机又产生了新的会话，包括正在进行的这一个。
- 跨文件重复的调用 7054 变 10004：同一原因。本会话很长，又被续接过，每次续接都会把历史再复制一遍。独立的 Python 统计得到的也是 10004。
- 用户轮次 2515 比阶段 2 统计的“普通输入 2239”多 276。数据在这期间增长了，但两次统计的口径是否完全一致没有逐条核对，所以这个差值没有被完全解释。后来审查发现当时还少算了 141 条输入（见上），说明这个数字本身当时就不准。四类非人工输入的数量与阶段 2 接近（任务通知 372 对 373、系统提醒 140 对 146、本地命令输出 90 对 98、中断提示 36 对 38），说明标记识别在起作用。

## 规格一致性

`vr-spec-verify`，2026-12-11，对象是 a545325..95f62aa。这项检查只读产物和代码，不运行测试；测试的运行结果见“任务验证”和“回归验证”。

### Verification Report: add-trace-model-and-claude-code-parser

| Dimension | Status |
|---|---|
| Completeness | 15/15 个任务已完成；16 条需求（trace-model 7 条，claude-code-ingest 9 条，全部是 ADDED）都找到了实现；没有 REMOVED 和 RENAMED |
| Correctness | 16/16 条需求有对应实现；31 个场景中 30 个有测试覆盖，1 个只覆盖了一半（见 WARNING） |
| Coherence | design.md 的 D1–D10 都被遵守；2 处细节与文字略有出入，记为 SUGGESTION |

需求与实现的对应（文件都在 `src-tauri/src/trace/` 下）：

| 需求 | 实现 | 测试 |
|---|---|---|
| 模型带 schema 版本号 | `model.rs:16`、`model.rs:201-228`；`claude_code.rs:15-16`、`180-200` | `serialized_session_carries_schema_and_parser_version`、`session_level_fields` |
| 记录可追溯到来源 | `claude_code.rs:402-427`（轮次）、`440-470`（动作） | `actions_carry_provenance`、`copied_history_keeps_its_original_session_id`、`turns_are_split_by_user_input` |
| 时间统一为 UTC 毫秒 | `time.rs:27-37`；`claude_code.rs:299-305` | `time.rs` 的 6 个测试、`missing_and_invalid_timestamps_are_counted_separately` |
| 缺失字段为空而不是默认值 | `model.rs` 的 `Option` 字段；`claude_code.rs:473-489`（`is_error`） | `missing_fields_serialize_as_null_not_defaults`、`missing_error_flag_stays_empty`、`a_call_without_result_has_empty_outcome` |
| 动作类型是封闭枚举，并保留原始工具名 | `model.rs:150-161`；`claude_code.rs:518-529` | `tools_map_to_action_kinds`、`unknown_tool_is_other_and_keeps_name_and_input` |
| 文件触达标明读写方向 | `model.rs:164-176`；`claude_code.rs:552-566` | `both_edit_parameter_styles_yield_a_write_touch`、`read_yields_a_read_touch` |
| 兼容新增的字段和枚举值 | `model.rs:55-60`、`109-121`、`150-161` 的兜底变体 | `reads_json_from_a_newer_writer` |
| 发现会话文件 | `claude_code.rs:77-123` | `discover_lists_main_sessions_and_subagents`、`discover_prefers_the_meta_json_name`、`discover_on_a_missing_root_is_empty` |
| 会话的项目取首个工作目录 | `claude_code.rs:263-268` | `project_is_the_first_working_directory`、`a_file_outside_the_project_is_still_touched` |
| 按用户输入切分轮次 | `claude_code.rs:324-390` | `turns_are_split_by_user_input`、`tool_results_do_not_start_a_turn`、`injected_and_non_human_input_is_counted_not_turned`、`slash_command_starts_a_command_turn`、`compact_summary_is_its_own_turn`、`leading_assistant_content_goes_to_an_implicit_turn` |
| 同一文件内的重复记录去重 | `claude_code.rs:246-253`（记录）、`440-445`（动作）、`473-484`（结果） | `a_repeated_call_id_yields_one_action`、`first_result_wins_and_later_ones_are_counted`、`a_broken_line_is_skipped_and_counted` |
| 识别动作并回填结果 | `claude_code.rs:440-489`、`533-548` | `result_is_backfilled_into_its_call`、`a_call_without_result_has_empty_outcome`、`non_text_result_blocks_are_flagged_and_left_out` |
| 从文件工具提取文件触达 | `claude_code.rs:552-566` | `write_accepts_the_alternative_path_parameter`、`both_edit_parameter_styles_yield_a_write_touch`、`multi_edit_and_notebook_edit_yield_write_touches`、`non_file_tools_yield_no_touch` |
| 子 agent 记录作为带父链接的会话 | `claude_code.rs:202-212`、`569-575` | `subagent_links_to_the_parent_call`、`subagent_meta_with_the_other_file_name`、`subagent_without_meta_still_parses` |
| 局部损坏不影响整体 | `claude_code.rs:224-296` | `a_broken_line_is_skipped_and_counted`、`sidechain_records_in_a_main_file_are_left_out`、`unreadable_file_is_the_only_error` |
| 无法识别的文件降级为仅元信息 | `claude_code.rs:137-139`、`213-220` | `unrecognised_file_degrades_to_metadata_only`、`empty_file_degrades_to_metadata_only` |

#### CRITICAL

无。

#### WARNING

1. Scenario not covered（部分）：trace-model「来源未提供分支与成败」。后半句（出错标记为空）有解析层的测试 `missing_error_flag_stays_empty`；前半句（会话没有分支时分支为空）只在模型层验证了“`None` 序列化为 `null`”，没有一个测试让解析器读一份不带 `gitBranch` 的文件并断言 `git_branch` 为空。实现本身是对的（`claude_code.rs:266-268` 只在字段非空时赋值）。建议：在 `subagent_without_meta_still_parses` 里加一条断言，`agent-a3.jsonl` 正好没有 `gitBranch`。处理：已补，`subagent_without_meta_still_parses` 里加了 `git_branch` 为空的断言（任务 5.2）。SUGGESTION 2 也已补测试 `image_only_input_starts_a_user_turn`。

审查修复之后规格变更多了 3 个场景（提醒块与真实输入在同一条记录里、没有内容的输入、调用没有标识），共 34 个，都有对应测试，见任务 5.1、5.2。

#### SUGGESTION

1. design.md D8 写的是“`agent_id` 取首条记录的 `agentId`”，代码（`claude_code.rs:269-271`）取的是第一条带这个字段的记录。实测子 agent 文件的每条记录都带它，两种写法结果相同；代码的写法在首条记录是标题等无关记录时更稳。不改代码，design 的措辞在归档时不再调整。
2. 只有图片、没有文字的用户输入会开始一个用户轮次（`claude_code.rs:350-362`，文本为空、图片数大于 0），符合规格“文本、图片或斜杠命令”，但没有专门的测试。fixture 里的图片输入同时带文字。可以以后补。

#### Assessment

No critical issues。1 个 WARNING（测试覆盖缺一条断言，实现无误），2 个 SUGGESTION。

## 回归验证

2026-12-11 在本机（Windows 11）运行，对象是 95f62aa 加未提交的验证记录。失败项逐个对照测试基线，标明是新增还是历史遗留。

| 类别 | 命令 | 结果 | 新增失败 | 历史遗留 |
|---|---|---|---|---|
| 静态检查 | `npm run lint`；`cargo check --manifest-path src-tauri/Cargo.toml`；`cargo clippy --manifest-path src-tauri/Cargo.toml` | lint 无输出（通过）；check 退出码 0；clippy 7 个警告 | 无 | clippy 的 7 个警告全部在 `main.rs`，与任务 1.1 记录的基线相同；`trace` 下没有警告 |
| 单元 | `cargo test --manifest-path src-tauri/Cargo.toml`；`npm test` | Rust 129 passed，0 failed，1 ignored（冒烟测试）；前端 3 个文件 19 passed | 无 | 无。原有 76 个 Rust 测试中有 3 个文件符号链接用例在本机走跳过分支（基线已记录），与本任务无关 |
| 集成 | 同上：`discover_lists_main_sessions_and_subagents` 把发现和解析串起来，在临时目录里跑 | 通过 | 无 | 无 |
| 兼容性回归 | `npm run build`（类型检查加构建）；`git diff --stat a545325..HEAD -- src package.json package-lock.json` | build 成功，只有既有的“chunk 大于 500 kB”提示；前端路径的差异为空 | 无 | chunk 体积提示是既有的 |
| 端到端 | `CODETRAIL_SMOKE=1 cargo test … smoke_real_sessions -- --ignored --nocapture`（任务 3.3） | 450 个真实会话文件全部完整解析，数字与独立统计一致 | 无 | 无 |
| 性能与安全 | 冒烟运行的耗时；`npm audit`；`git diff a545325..HEAD -- src-tauri/Cargo.lock` | 调试构建下解析 23 万行约 21 秒；`npm audit` 0 个漏洞；`Cargo.lock` 只多一行对已有 `chrono` 的引用 | 无 | 无 |

审查修复之后重跑了 Rust 部分：`cargo test` 141 passed，0 failed，1 ignored；`cargo clippy` 7 个警告；冒烟运行 454 个文件全部完整解析。前端文件在这之后没有改动，三条前端命令没有重跑。

没有运行或没有覆盖的：

- `cargo audit`：本机没有安装，未运行。`chrono 0.4.44` 在本任务之前就在依赖树里，这次没有引入新的 crate。
- CI：只在推送到 `main` 和 PR 时触发，本任务还没有推送，所以没有三平台的结果。CI 跑的是 `npm ci`、lint、`npm test`、build、`cargo check`、`cargo test`，本机都已通过；Linux 和 macOS 上的行为以推送后的 CI 为准。
- 项目没有配置 Git Hook。
- 发布构建下的性能没有测。本任务不落盘、不接界面，解析速度到 N2 做增量采集时再评估。
- 构建会改动被跟踪的 `tsconfig.tsbuildinfo`，已用 `git checkout` 还原，没有带进提交。

## 审查

独立的子 agent 只读审查 a545325..95f62aa：只给它代码范围、需求文档和项目规则，不给我的结论；它在仓库外的临时目录里复制了一份解析器来复现问题。结论：没有 CRITICAL，9 个 WARNING，6 个 SUGGESTION。每条意见先核实再处理；取决于真实记录形状的，用一次只数数量的只读核查来判断（不输出内容和路径）。

| 意见 | 来源 | 处理 |
|---|---|---|
| W1 `trace-schema.md` 的去重规则把所有子 agent 会话都判成“复制来的历史”：子 agent 记录带的是父会话标识，而会话自己的标识是文件名 | 独立审查 | 属实。改文档：子 agent 与 `parent.session_id` 比较；并写明文件名与会话标识不一致的主会话文件要由 N2 单独处理。解析结果不变（任务 5.3） |
| W2 `verification.md` 里的泄漏检查命令写出了本机用户名、账号名和组织名 | 独立审查 | 属实。已从当前版本删去那串字样。用户决定改写历史：2026-12-11 用 `git filter-branch` 改写了本地尚未推送的 13 个提交，只替换这一处文字；改写前后逐个提交比对，除这个文件外没有差别，最终文件树完全相同 |
| W3 第一个文本块是非人工标记时，同一条记录里用户真正的话被整条丢掉 | 独立审查 | 属实，而且影响大：核查到本机有 141 条这样的记录。改为按文本块区分，先更新了规格和 design.md D11（任务 5.1） |
| W4 没有调用标识的工具调用被无声丢弃 | 独立审查 | 属实，真实数据里 0 条。加诊断 `actions_without_id` 并写进规格（任务 5.2） |
| W5 晚到的工具结果把结束时间记在了当前轮次，而不是发起调用的轮次 | 独立审查 | 属实。结果的时间改记到发起调用的轮次（任务 5.2） |
| W6 D3 第 7 条（文本与工具结果在同一条记录）有实现没有测试 | 独立审查 | 属实，真实数据里 0 条。补测试 `text_next_to_a_tool_result_does_not_start_a_turn` |
| W7 会话起止时间漏掉了标题和未知类型记录的时间，与 D2“全部有效时间”不符 | 独立审查 | 属实。改为所有没被跳过的记录都参与；文档写明被跳过的是哪两类（任务 5.2） |
| W8 文件开头的 UTF-8 BOM 让第一条记录变成无效行 | 独立审查 | 属实，真实数据里 0 个文件有 BOM。去掉 BOM（任务 5.2） |
| W9 空的输入类记录会产生空的用户轮次 | 独立审查 | 属实，真实数据里 0 条。改为不开始轮次，计入 `<empty>`，并写进规格（任务 5.1） |
| S1 少见的结果形状（字符串数组、单个对象、没有 `text` 的文本块）会丢数据 | 独立审查 | 不改。核查真实数据，这三种形状都是 0 条；结果内容只有字符串和对象数组两种。出现时 `output` 为空，原始记录仍可通过溯源引用找到 |
| S2 “元信息不是 JSON 对象”的分支没有被测试走到 | 独立审查 | 属实。补测试 `subagent_meta_that_is_not_an_object_is_ignored` |
| S3 发现只认小写 `.jsonl`，且只看第 2 层和第 4 层 | 独立审查 | 不改。核查本机会话目录下全部 `.jsonl` 文件：都在这两层、都是小写扩展名、第 4 层的都在 `subagents` 下并以 `agent-` 开头，没有遗漏。Claude Code 以后换布局时，冒烟运行的文件数会对不上，届时再改 |
| S4 “新增诊断计数是兼容变更”对旧 JSON 不成立，结构体没有默认值 | 独立审查 | 属实。`Diagnostics` 加 `#[serde(default)]`，补测试 `reads_json_written_before_a_counter_was_added`；文档写明其他结构体新增字段的规则 |
| S5 缺失和无效时间的计数范围文档没写清 | 独立审查 | 属实。文档写明只针对对话记录 |
| S6 `observed_session_ids` 包含了后来被跳过的记录的会话标识 | 独立审查 | 不改。字段的含义就是“文件中出现过的全部会话标识”，被跳过的记录也确实出现在文件里 |
| 规格一致性检查的 WARNING：缺“没有分支时分支为空”的解析层断言 | vr-spec-verify | 已补 |
| Windows 上 Git 可能把 fixture 检出成 CRLF，CI 的 Windows 机器会遇到 | 自查 | 补测试 `crlf_line_endings_parse_the_same`，结果与 LF 完全相同 |

修复之后没有再做第二轮独立审查。修复的范围小，每处都有先失败再通过的测试，冒烟运行的数字变化与预期一致。

## QA

本任务没有界面，也没有新增命令，不涉及浏览器，未做真实浏览器验证。按真实的使用方式走主要路径，用的是冒烟运行：发现本机会话目录下的全部文件并逐个解析，454 个文件全部完整解析，没有读不了的文件、无效行和未知记录类型；数字与独立的 Python 统计一致（第一次运行时对照）。

没有在应用窗口里验证，因为新模块还没有接到任何命令或页面上。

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
| 8 只读冒烟运行 | 任务 3.3：`CODETRAIL_SMOKE=1 cargo test … smoke_real_sessions -- --ignored --nocapture`，最近一次 454 个文件全部完整解析，降级 0 个，各类动作数见“冒烟运行的数字”；输出只有数字。验收写的是“结果不进入仓库”，用户 2026-12-11 确认汇总数字可以留在本记录里作对比基线，其中没有路径和内容 | 满足 |
| 9 回归 | `cargo test --manifest-path src-tauri/Cargo.toml`：141 passed，0 failed，1 ignored（冒烟测试）；原有 76 个都在其中，新增 65 个。`cargo clippy …`：7 个警告，与基线相同，`trace` 下没有警告。`git diff --stat a545325..HEAD -- src package.json package-lock.json` 为空，前端没有改动；`npm run lint`、`npm test`（19 passed）、`npm run build` 在阶段 5 都通过，见“回归验证” | 满足 |

## 未覆盖的范围

- Linux 和 macOS 上没有运行：以推送后的 CI 为准。会话文件发现用到了路径分隔符的处理，测试里已按平台分隔符换算。
- 文件符号链接、无权限读取的文件、正在被 Claude Code 写入的文件（最后一行可能不完整）：没有专门测试。不完整的最后一行会被计为无效行。
- 很大的单个文件的内存占用：解析是整个文件读入内存，冒烟运行里没有出问题，没有测上限。
- `parentUuid` 分叉没有还原，记录按文件顺序线性展开（design.md 的已知局限）。
- 新出现的非人工标记会被当成普通输入；新出现的记录类型会计入未知类型。两者都不会出错，靠冒烟运行的数字发现。
- 只在一台机器、一个 Claude Code 版本范围的数据上做过冒烟运行。
- `cargo audit` 未运行（本机没有安装）。

## 交付

变更说明（项目没有 CHANGELOG，写在这里）：

- 改了什么：后端新增统一 Trace 数据模型（schema 版本 1）和 Claude Code 会话解析，能把主会话和子 agent 记录解析成“会话 → 轮次 → 动作 → 文件触达”。模型说明见 `.viberigor/artifacts/project/architecture/trace-schema.md`。
- 对使用的影响：没有。界面、Tauri 命令和仪表盘统计都不变；新模块只被测试调用，要到 N2 建库后才接入应用。
- 升级时要注意：无。不涉及数据迁移和配置。`chrono` 变为直接依赖，`Cargo.lock` 只多一行。

| 步骤 | 状态 | 链接或说明 |
|---|---|---|
| 正式规格已同步 | 已完成 | 新建 `.viberigor/specs/trace-model`（7 个要求、11 个场景）和 `.viberigor/specs/claude-code-ingest`（9 个要求、23 个场景），内容与规格变更一致 |
| PR | 已完成 | 用户同意后推送到 `feat/trace-model-and-claude-code-parser`（123307c），用户开 https://github.com/Jin-sjh/CodeTrail/pull/5 |
| 合并 | 已完成 | 用户合并，main 在 c27016b。合并时 CI 还没跑完，之后两次运行都通过。CI 三平台全部通过：PR 运行 https://github.com/Jin-sjh/CodeTrail/actions/runs/48785287855 （提交 123307c）和合并后 main 运行 https://github.com/Jin-sjh/CodeTrail/actions/runs/48785311719 （提交 c27016b），Windows、macOS、Ubuntu 均 success |
| 发布 | 不适用 | 本任务不改应用行为，不单独发布 |
| 发布后验证 | 不适用 | 同上 |

本任务记下的范围外问题：无。问题清单里还有前面任务留下的 I-002、I-003、I-005（待提交），推送和 PR 之后已请用户决定：三条全部暂缓（2026-12-11），留到下一个任务的阶段 6 再问。
