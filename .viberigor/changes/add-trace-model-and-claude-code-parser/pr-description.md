## 1. 需求文档与关联任务

- 需求文档：[proposal.md](.viberigor/changes/add-trace-model-and-claude-code-parser/proposal.md)；原始需求 `source/product-requirements-v2.md` 的 N1、N3
- 关联 Issue：无

## 2. 功能描述

产品需求 v2 把 CodeTrail 定位为“个人 AI 数据基础设施”，后面的本地库（N2）、串联（N5）和 MCP 查询（N7）都依赖一套统一的 Trace 数据模型。本 PR 定下这个模型（N1，schema 版本 1），并把 Claude Code 的会话记录解析成它（N3）。

- 模型是一棵以会话为根的树：会话 → 轮次 → 动作 → 文件触达。每条记录带溯源引用（来源文件和行号）、来源中的原始标识、UTC 毫秒时间和解析器版本；来源里拿不到的字段留空，不填默认值。
- 解析器读取主会话文件和子 agent 记录：按用户输入切分轮次，按工具调用识别动作并回填结果，从文件工具提取读写触达。坏行、未知记录类型等问题只计入诊断，不中断解析；整个文件都识别不了时降级为“只有会话元信息”。
- 不建库，不新增 Tauri 命令，不改界面。入口只有供测试和后续任务调用的解析函数。

## 3. 修改范围

- `src-tauri/src/trace/`（新增）：
  - `model.rs`：模型类型、schema 版本号和诊断计数，6 个测试。
  - `time.rs`：时间戳解析为 UTC 毫秒，6 个测试。
  - `claude_code.rs`：会话文件发现、记录分类、轮次切分、动作识别与结果回填、文件触达、子 agent 父链接、降级，53 个测试；另有 1 个读取本机真实数据的冒烟测试，默认跳过。
- `src-tauri/src/main.rs`：挂上 `mod trace;`。模块目前只被测试调用，所以非测试构建对它关闭了 `dead_code` 警告，N2 接入后去掉。
- `src-tauri/Cargo.toml`、`Cargo.lock`：`chrono` 改为直接依赖（它原本已经是间接依赖），只开 `std` 特性。
- `src-tauri/tests/fixtures/claude_code/`（新增）：手写的虚构会话记录，不含真实数据。
- `.viberigor/`：
  - 需求目录（提案、设计、规格变更、任务、验证记录）。
  - 新建正式规格 `specs/trace-model`、`specs/claude-code-ingest`。
  - 新增模型说明 `artifacts/project/architecture/trace-schema.md`，包括字段说明、兼容规则和与 OpenTelemetry 生成式 AI 语义约定的对应表。
  - 领域模型、文档索引和执行记录相应更新。

有意未改动的部分：

- 现有 Tauri 命令和界面都没动，Claude Code 仪表盘的统计口径也不变（仍是数配置文件，改成真实会话数是需求里单列的小任务）。
- 跨文件复制的历史（续接、分叉的会话会复制之前的记录）本 PR 不去重：去重键已在模型里，规则写进了 `trace-schema.md`，由 N2 入库时实现。
- 不还原 `parentUuid` 分叉，记录按文件顺序展开；不采集 thinking 和用量。
- 范围外问题 I-002、I-003、I-005 仍在 `.viberigor/issues.md` 中，本任务没有新增条目。

## 4. 实现方案

详见 [design.md](.viberigor/changes/add-trace-model-and-claude-code-parser/design.md)。

- 模块放在 bin 下的 `trace/` 目录，与 `security.rs` 一致，暂不抽成 lib：现在的 crate 类型链接不了第二个可执行程序，抽 lib 放到真正需要它的 N7 再做（D1）。
- 记录分类先于轮次切分：压缩摘要、系统注入、工具结果、命令和普通输入各有规则；以已知非人工标记（任务通知、系统提醒等）开头的文本块不进用户文本，整条都是非人工内容的记录只计数（D3、D11）。
- 文件内按记录标识和调用标识去重，同一调用的第一条结果生效；结果的时间记在发起调用的那一轮上（D4、D11）。
- 文件触达只从带明确路径参数的工具（读、写、编辑、笔记本编辑等）提取，命令不推断文件触达（D5）。
- 子 agent 记录解析为独立会话，通过元信息文件链接到父会话中的调用（D8）。
- 未采用的方案：
  - 现在就抽成 lib：会把构建结构的变化提前到一个不需要它的任务里（D1）。
  - 做成平铺的事件流：更贴近 OpenTelemetry 的 span，但下游每次都要重建轮次（D2）。与 OpenTelemetry 的对应关系写在 `trace-schema.md` 里。

## 5. 测试与验证

详见 [verification.md](.viberigor/changes/add-trace-model-and-claude-code-parser/verification.md)。

- 测试方式：
  - 每个任务先写会失败的测试再实现；阶段 4 对关键分支做了改坏复核，3 处改坏都被测试抓到。
  - 用本机真实会话目录做了只读冒烟运行（`CODETRAIL_SMOKE=1` 时才运行，只输出数字），结果与一个独立的 Python 统计脚本对得上。
  - 一个独立的子 agent 对全部提交做了只读审查，意见逐条核实后处理。
- 测试结果（Windows 本机，提交 `5698915`）：
  - `cargo test`：141 passed，1 ignored（冒烟测试）。原有 76 个都在其中，新增 65 个。
  - `cargo clippy`：7 个警告，与基线相同，没有新增。
  - `cargo check`：通过。
  - `npm run lint`：0 个问题。
  - `npm test`：3 个文件，19 passed。
  - `npm run build`：通过。
  - `npm audit`：0 vulnerabilities。
- 冒烟运行：主会话 109 个、子 agent 345 个，454 个文件全部完整解析；无效行、未知记录类型、缺失时间都是 0。
- 回归验证结果：没有新增失败。前端代码没有改动。
- CI 报告：https://github.com/Jin-sjh/CodeTrail/actions/runs/48785287855 ，提交 `123307c`，Windows、macOS、Ubuntu 三个平台全部 success；合并后 main 的运行 https://github.com/Jin-sjh/CodeTrail/actions/runs/48785311719 （`c27016b`）同样三平台 success。（PR 开出时这里写的是“推送后补”，合并后补记。）

## 6. 影响与风险

- 对外接口：无变化。新模块只被测试调用，不改任何 Tauri 命令和界面。
- 依赖：`chrono` 从间接依赖变为直接依赖，`Cargo.lock` 只多一行。
- 契约：模型的 schema 版本 1 是后续 N2、N5、N7 的公共契约。兼容规则写在 `trace-schema.md`：新增可空字段、枚举值和诊断计数是兼容变更；读旧 JSON 时缺少的诊断计数当作 0。
- 风险：
  - Claude Code 的记录格式不是公开契约，可能会变。未知类型和非人工输入都单独计数，冒烟运行的数字可作对比基线。
  - 项目取会话的首个工作目录，中途切换目录的会话可能被归错（需求阶段已接受）。
  - 溯源路径和工具输入里含本机绝对路径，输出可能含密钥。本 PR 不对外暴露，入库时的遮蔽记给 N6。
- 回退：删除 `src-tauri/src/trace/` 和 fixture，去掉 `mod trace;` 和 `chrono` 依赖。不涉及数据和外部状态。

## 7. 效果展示

无（没有界面变化）。

## 8. 其他说明

- 冒烟运行只在本机 Windows 上跑过，没有在 Linux、macOS 的真实数据上验证；三个平台的单元测试以 CI 为准。
- `cargo audit` 本机没有安装，没有运行。
- 建议重点看：`claude_code.rs` 的记录分类与轮次切分（`Parser::line`、`user_record`），以及 `trace-schema.md` 里的跨文件去重规则，后者是 N2 的输入。

## 9. 提交前自检

- [x] PR 只包含本任务的改动，无关的修改已拆出或撤回
- [x] 项目的 Lint、类型检查和测试命令已在最终提交上运行，结果写在第 5 节
- [x] 验收条件逐条有证据（L0、L1：改动目标已验证）
- [x] 需要更新的文档（正式规格、README、CHANGELOG、接口说明等）已随本 PR 更新，或已确认不需要
- [x] 第 6 节已写明影响范围和回退方法
- [x] diff 里没有密钥、凭证、令牌、个人数据或本机路径

🤖 Generated with [Claude Code](https://claude.com/claude-code)
