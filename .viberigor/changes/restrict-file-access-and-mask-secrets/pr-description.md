## 1. 需求文档与关联任务

- 需求文档：[proposal.md](.viberigor/changes/restrict-file-access-and-mask-secrets/proposal.md)；原始需求 `source/optimization-requirements-v1.md` 的 R3
- 关联 Issue：无

## 2. 功能描述

此前 `read_file_content`、`save_file_content`、`list_dir_contents`、`open_path` 接受前端传入的任意路径，读取配置文件时其中的密钥会原样展示。本 PR 给这四个命令加上路径允许范围，读取时默认遮蔽疑似密钥，并在每次保存前弹出确认。

## 3. 修改范围

- `src-tauri/src/security.rs`（新增）：路径解析与范围判断（`resolve_in_scope`），项目根目录登记（`AccessScope`），密钥遮蔽（`mask_secrets`），以及对应的 44 个测试。
- `src-tauri/src/main.rs`：四个命令拆为带范围检查的核心函数加薄命令封装。`read_file_content` 新增 `reveal` 参数，返回 `FileContent { content, masked_count }`。`save_file_content` 拒绝含遮蔽标记的内容。`scan_project_data` 登记扫描到的项目。原有 5 个测试迁移为调用核心函数，断言不变；新增 8 个命令层测试。
- `src/pages/Tools.tsx`、`src/types.ts`：适配新契约，加入遮蔽提示条与“显示密钥”按钮，遮蔽状态下禁用“编辑”，加入保存确认弹层（保存按钮与 Ctrl/Cmd+S 共用）。
- `src/pages/Tools.test.tsx`：改为 8 个用例，覆盖保存确认、取消、I-001 回归和遮蔽。
- `.viberigor/`：需求目录（提案、设计、规格变更、任务、验证记录），新建的正式规格，规则、基线与问题清单的更新。

有意未改动的部分：

- `open_path` 仍调用 macOS 的 `open`；各平台的数据目录核实属于 R4。
- 活动日志与 Cursor 对话详情的内容没有遮蔽（提案已排除）。
- I-004（Windows 上 `npm run tauri dev` 因 Vite 监听到被锁定的 Rust 构建产物而启动失败）、I-005（读取失败后仍可编辑，保存会覆盖文件）已记入 `.viberigor/issues.md`，不在本 PR 修复。

## 4. 实现方案

详见 [design.md](.viberigor/changes/restrict-file-access-and-mask-secrets/design.md)。

- 路径检查：先展开 `~`，在解析前拒绝 UNC 路径，再对最深的已存在祖先做 `canonicalize`（解析 `..` 与符号链接）并接回未存在的部分，最后按路径组件比较是否在允许根目录内。断开的符号链接一律拒绝。
- 项目登记：只登记解析后仍在扫描目录之内的项目，并拒绝 HOME、HOME 的上级目录和文件系统根目录（审查发现扫描目录里的链接可能把整个 HOME 登记进来）。
- 遮蔽：手写逐行扫描，不新增依赖。
  - 键名规则只对配置类文件生效，只看键名的最后一个片段，单独的 `key` 不算。
  - 形态规则对所有文件生效，覆盖已知令牌前缀、Bearer、JWT、私钥块（含 PGP）和 URL 中的密码；YAML 块标量也会处理。
  - 遮蔽标记不含原值的任何字符。
- 遮蔽与编辑冲突的处理有两层：前端在遮蔽状态下禁止编辑，后端拒绝保存含遮蔽标记的内容。
- 未采用的方案：只做字符串前缀检查（可被 `..` 和符号链接绕过）；保留返回原文的旧命令（不安全的入口会一直存在）；用 `window.confirm` 做确认（各平台表现不一致，也难测试）。

## 5. 测试与验证

详见 [verification.md](.viberigor/changes/restrict-file-access-and-mask-secrets/verification.md)。

- 测试方式：先写测试再实现；对关键分支做改坏复核，确认测试会失败；另请一个独立审查对 diff 做只读审查，审查意见逐条核实后修复并补回归测试。
- 测试结果（Windows 本机，提交 `f236b81`，之后只改了文档）：
  - `cargo test`：76 passed（原有 24 个加新增 52 个）。
  - `cargo check`：0 个警告。
  - `npm run lint`：0 个问题。
  - `npm test`：3 个文件，19 passed。
  - `npm run build`：通过。
  - `npm audit`：0 vulnerabilities。
- 回归验证结果：没有新增失败。原有 24 个 Rust 测试、仪表盘与应用壳的测试全部通过。端到端未运行成功（I-004），没有在真实桌面窗口里手动验证。本机没有创建文件符号链接的权限，有 3 个文件符号链接用例走了跳过分支。
- CI 报告：https://github.com/Jin-sjh/CodeTrail/actions/runs/48679011623 ，提交 `37a0ad3`，Windows、macOS、Ubuntu 三个平台全部 success（各自跑 `npm ci`、lint、test、build、`cargo check`、`cargo test`）。

## 6. 影响与风险

- 对外契约：`read_file_content` 的返回结构变了，唯一调用方是工具页，已在本 PR 同步修改。四个文件命令对范围外路径改为返回错误。
- 使用影响：
  - 每次保存多一步确认。
  - 含密钥的文件要先点“显示密钥”才能编辑。
  - 从活动日志或对话详情点开的范围外文件会被拒绝。
  - 应用重启后，要等项目扫描完成才能访问项目目录。
- 风险：
  - 校验与使用之间存在竞态，本地单用户应用接受这一点。
  - 已登记项目的整个目录树都可读写。
  - 遮蔽是尽力而为：值里带逗号会被截断，命令行参数数组里的密钥、`session`/`cookie` 键都识别不到。
- 依赖、配置、数据迁移：无。
- 回退：本 PR 的提交依次 `git revert` 即可，没有数据迁移，回退后恢复为不受限的读写、也没有遮蔽。

## 7. 效果展示

无。没能在真实窗口里运行（I-004），所以没有截图；界面行为由前端 DOM 测试覆盖。

## 8. 其他说明

- 请重点审查 `security.rs` 的 `resolve`、`resolve_in_scope`、`AccessScope::register_within`，以及 `Tools.tsx` 里快捷键 effect 的依赖（I-001 曾在这里出过过期闭包问题）。
- 合并前请在本机走一遍：打开含密钥的配置、点“显示密钥”、编辑并保存、取消保存、访问范围外路径。
- 第 9 节第二项在 Windows 本机运行，并由 CI 在三个平台复跑通过。

## 9. 提交前自检

- [x] PR 只包含本任务的改动，无关的修改已拆出或撤回
- [x] 项目的 Lint、类型检查和测试命令已在最终提交上运行，结果写在第 5 节（Windows 本机；最终提交相对 `f236b81` 只改了文档）
- [x] 验收条件逐条有证据
- [x] 需要更新的文档（正式规格、README、CHANGELOG、接口说明等）已随本 PR 更新，或已确认不需要
- [x] 第 6 节已写明影响范围和回退方法
- [x] diff 里没有密钥、凭证、令牌、个人数据或本机路径（测试里的令牌与私钥块都是虚构的示例）

🤖 Generated with [Claude Code](https://claude.com/claude-code)
