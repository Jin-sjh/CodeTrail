# CodeTrail 工程规则

## 编码准则

这四条准则针对 AI 编码时最常见的问题：没弄清就动手、做得比要求的多、顺手改了不相干的代码、没验证就说完成。它们偏向稳妥而不是速度，改一个错别字这类小事按常识处理即可。

### 1. 先弄清，再动手

- 把你的假设说出来。拿不准的地方直接问，不要自己选一个默默往下做。
- 需求有多种理解时，把几种理解都列出来，让用户选。
- 发现有更简单的做法，或者觉得要求本身有问题，说出来。
- 看不懂的地方先停下，指出具体哪里不明白。

### 2. 只做需要的

- 只实现被要求的功能，不加没人要的功能、配置项和扩展点。
- 只用一次的代码不抽象。
- 不为不可能发生的情况写错误处理。
- 写完回头看：如果能用明显更少的代码做到同样的事，就改短。判断标准是一位资深工程师会不会觉得它绕。

### 3. 改动要小而准

- 只碰完成任务必须改的地方。旁边的代码、注释和格式即使不合你的习惯也不动。
- 沿用文件里现有的写法。
- 没坏的东西不重构。看到无关的死代码，告诉用户，不要顺手删。
- 自己的改动造成的多余导入、变量和函数要清理干净；改动之前就存在的不清理，除非用户要求。
- 检查方法：每一行改动都能说出它对应需求里的哪一点。

### 4. 用可验证的目标驱动

- 动手前把任务换成能验证的目标：“加校验”换成“先写非法输入的测试，再让它们通过”；“修 Bug”换成“先写能复现的测试，再让它通过”；“重构”换成“改动前后测试都通过”。
- 多步任务先列出每一步和它的验证方式，再逐步执行。
- 验证通过了才算完成。目标写得含糊（“让它能用”）时，先把它问清楚。

这些准则起作用的表现是：改动里不相干的内容变少，因为做复杂了而返工的次数变少，问题在动手前被问出来而不是出错后才暴露。

---

## CodeTrail 全局约束

依据：`package.json`、`tsconfig.json`、`src-tauri/Cargo.toml`、`src-tauri/tauri.conf.json` 和现有源码。

- 技术栈是 Tauri 2（Rust 后端）加 React 18、TypeScript（`strict`）、Vite 6、Tailwind CSS 3。前端与后端只通过 Tauri 命令（`invoke`）通信，契约的细节见两份目录规则。
- 后端有 76 个 Rust 单元测试（`src-tauri/src/main.rs` 的 `mod tests`、`mod feature_tests`、`mod access_tests`，以及 `src-tauri/src/security.rs` 的路径范围与密钥遮蔽测试）；前端有 Vitest 测试（仪表盘、应用壳、工具页的文件读写，`src/**/*.test.tsx`）和 ESLint；GitHub Actions 工作流 `.github/workflows/ci.yml` 在三个平台上跑同样的检查（2026-12-08 在 PR #1 上三平台全部通过）。声称“通过”只能依据下面“验证”一节里实际运行过的命令。
- 仓库里有历史遗留的受版本控制文件：`src-tauri/src/main.rs.bak`、`tsconfig.tsbuildinfo`、根目录的 QA 报告和 `figma-flow-visualization.html`。它们不在任何任务范围内时不动、不删，发现问题告诉用户。
- 提交信息沿用现有历史的写法：`<类型>: <中文描述>`，如 `feat: 增强文件处理与数据可视化`。
- 面向用户的界面文案和项目文档用中文。

## 架构约束

依据：`.viberigor/artifacts/project/architecture/architecture.md`。

- 后端只读访问外部 AI 工具的数据：SQLite 一律用 `SQLITE_OPEN_READ_ONLY` 打开。唯一的写操作是 `save_file_content`，它受路径范围限制、拒绝含遮蔽标记的内容，前端写入前必须经过确认弹层（见“安全与授权”）；新增写入的命令要先在设计里写明路径范围。
- 工具显示名 `Cursor`、`CodeBuddy`、`Claude Code` 是前后端共用的隐式主键（后端 `match`、`tool_name` 字段，前端 `toolMeta` 与过滤条件）。改名要前后端同时改，并补测试。
- 新命令必须同时写进 `main.rs` 的 `generate_handler!`，并在 `src/types.ts` 中声明返回类型。
- 仪表盘的“活动趋势”目前没有真实的按日期数据，只显示空状态；不要再用随机数或估算值伪造趋势，有真实时间序列数据后再接入。
- `open_path` 调用的是 macOS 的 `open`，打包目标也只有 `dmg`。

## 工程流程与恢复入口

- 执行记录：`.viberigor/state/workflow-state.md`，开始工作前先读，核对未完成步骤的实际状态再继续。
- 工程流程：`.viberigor/workflow/engineering.md`
- 项目版 Engine（能力对应哪个 Skill）：`.viberigor/workflow/engine.md`
- 其余文件的索引：`.viberigor/README.md`

在当前工作区执行，沿用现有分支和已有改动，不使用 worktree。

## 规则维护

- 沉淀新规则时，AI 提出内容、适用范围、三层落位与验证方式，经人审核确认后写入。
- 反复违反的 L3 规则评估提升到 L2 或 L1，L2 中能机械判定的评估提升到 L1。提升、迁移及原条目调整均提交审核。
- 一条规范只保留一份权威正文。其他位置以索引或链接引用。
- L2、L3 规则尽量配上验证方式，完成任务时报告实际执行的命令与结果。
- 每季度回顾规则，关注无人违反、已失效、重复或已被工具覆盖的条目。AI 提出保留、修订、提升或删除建议及依据，所有变动均经人审核确认后执行。

## 目录索引

Claude Code 按路径自动加载 L2 规则；其他 Agent 或加载失败时，按下面的要求手工匹配。

| 适用路径 | 规则文件 | 加载方式 |
|---|---|---|
| `src/**` | [前端](scopes/frontend.md) | `.claude/rules/frontend.md`（Claude Code 自动加载，待验证） |
| `src-tauri/**` | [Tauri 后端](scopes/tauri-backend.md) | `.claude/rules/tauri-backend.md`（Claude Code 自动加载，待验证） |

- 分析、设计、修改或审查代码前，按计划涉及的文件路径匹配上表，读取全部命中的规则。
- 父子目录同时命中时都读。新增文件按计划落点匹配，移动文件按源和目标两个路径匹配。
- 任务范围扩大时先补读，再继续。
- 前端与后端之间的 `invoke` 契约变化会同时命中两份规则，两份都读。

## 专题索引

| 任务条件 | 专题 | 对应的 Skill | 读取时机 |
|---|---|---|---|
| 提交、分支、PR、合并、版本与发布 | 无项目专题，按 Skill 执行；工作区内执行，不用 worktree | `vr-git-workflow-and-versioning` | 提交、分支、PR、合并、版本与发布之前 |
| 代码任务的设计 | 无项目专题，按 Skill 执行 | `vr-code-simplification` | 代码任务的设计阶段 |
| 界面、组件、交互、状态或布局 | 无项目专题，按 Skill 执行；项目约定见前端目录规则 | `vr-frontend-ui-engineering` | 界面、组件、交互、状态或布局的设计与修改之前 |
| 新增或修改 Tauri 命令、前后端共享的数据结构 | 无项目专题，按 Skill 执行；项目约定见两份目录规则 | `vr-api-and-interface-design` | 命令、契约和系统边界的设计与修改之前 |

## 验证

| 改了 | 跑 | 检查状态（已接入必经入口／只能手工运行／待接入） |
|---|---|---|
| `src/**`（TypeScript、TSX、CSS） | `npm run lint`、`npm test`、`npm run build`（类型检查加构建） | 已写入 CI（三平台通过）；本机手工运行通过（2026-12-08） |
| `src-tauri/**`（Rust） | `cargo check --manifest-path src-tauri/Cargo.toml` | 只能手工运行；2026-12-08 在本机通过（exit 0） |
| `src-tauri/**`（Rust 行为） | `cargo test --manifest-path src-tauri/Cargo.toml`（76 个测试） | 已写入 CI；2026-12-10 在本机通过（76 passed，其中 3 个文件符号链接用例在无权限的 Windows 上跳过） |
| 前端与后端的 `invoke` 契约 | 以上两条，并在 `npm run tauri dev` 里实际触发对应页面功能 | 只能手工运行 |
| 前端行为 | `npm test`（Vitest，19 个测试） | 已写入 CI；目前覆盖仪表盘、应用壳和 `Tools.tsx` 的文件保存（二次确认、Ctrl+S 与保存按钮）与密钥遮蔽（提示、显示密钥、遮蔽下禁止编辑）；`Tools.tsx` 的其余流程尚无测试，改它时随改动补测试 |

- 说“做完”前报实际跑过的命令和结果；没跑或跑不了要说明原因。
- 新增或升级依赖后立即运行 `npm audit`，把结果记进验证记录；不能只凭版本号或 peer 范围判断安全（R7 中 Vitest 3 就带来了 2 个 critical 漏洞）。
- 提交时用具体路径 `git add <文件>`，不用 `git add -A`：`tsconfig.tsbuildinfo` 是被跟踪的构建缓存，每次构建都会改动，容易被误带进提交（见 `.viberigor/issues.md` 的 I-002）。
- ESLint 的 `react-hooks/exhaustive-deps` 警告先判断是否掩盖了真实缺陷再决定保留；`Tools.tsx` 的快捷键保存警告背后就是真实缺陷 I-001（已修复）。
- 当前 CI 只在推送到 `main` 和 `pull_request` 时触发；要看 CI 结果就开 PR，仅推送功能分支不会运行。
- 前端测试只对 `src/utils/tauri.ts` 打桩、只用桩数据，约定见 [前端目录规则](scopes/frontend.md)。
- Windows 上没有开发者模式时不能创建文件符号链接，相关测试会走“跳过”分支，等于没测。路径安全测试里的目录链接用目录联接（`mklink /J`）作退路，保证本机真实运行；文件链接的结论以 CI 为准，验证记录里写明哪些用例本机跳过（R3）。
- 在 Git Bash 里，一条命令内不用 `$(...)` 命令替换（受限环境下会 `fork: Permission denied`，后半截静默不执行）；修改含反斜杠的代码（如 Windows 路径字面量）用编辑工具，不用 `sed`、heredoc 或内嵌 Python 字符串，反斜杠会被逐层吃掉（R3）。

## 安全与授权

- 本应用读取用户机器上 AI 编程工具的本地数据（对话、活动记录、配置）。这些内容不得写进日志、提交、Issue 或测试夹具。
- 文件命令 `read_file_content`、`save_file_content`、`open_path`、`list_dir_contents` 只能访问允许范围（R3，2026-12-10）：三个工具的数据目录（`~/.cursor`、`~/.codebuddy`、`~/.claude`）、系统数据目录下的 `Cursor` 与 `CodeBuddy CN`，以及本次运行中 `scan_project_data` 登记的项目目录。校验在 `src-tauri/src/security.rs` 的 `resolve_in_scope`：展开 `~` 后解析 `..` 与符号链接，按路径组件比较。范围外一律报错，不静默返回空。新增或修改文件系统相关的命令必须走同一个校验，扩大允许范围前先在设计里写明并经用户确认。
- `read_file_content` 默认遮蔽疑似密钥（`security::mask_secrets`，标记 `•••[已遮蔽]•••`），只有用户点“显示密钥”才传 `reveal: true`。遮蔽是尽力而为，不是安全边界，界面不宣称“已脱敏”。活动日志与 Cursor 对话详情尚未遮蔽。
- 登记或扩大允许范围的入口本身是攻击面。凡是把目录加进 `security::AccessScope` 的代码（项目扫描，以及以后自定义 agent 的根目录），都要走 `register` / `register_within`：拒绝 HOME、HOME 的上级和文件系统根目录，且只登记解析后仍在预期上级目录之内的路径。每个入口都要有“链接指向范围外”和“HOME 或根目录”两类测试。R3 中扫描目录里一个指向 HOME 的链接曾让整个 HOME 进入范围，自测和规格一致性检查都没发现。
- `.env*` 已被 `.gitignore` 忽略，不要提交密钥或令牌。

推送、开 PR、合并、部署、改线上数据：每次都要发起人在当前会话里明确同意。

## 审查

对照需求查正确性，跳过风格；按影响排序；不要为了过审查加抽象。

涉及路径范围、权限、密钥等安全相关的改动，在阶段 5 加一次独立审查：只给审查方代码范围和需求文档，不给本人的结论，并允许它在仓库外复现问题。审查意见逐条核实后再改（R3 的 HOME 越权就是这样发现的）。
