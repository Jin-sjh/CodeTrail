# 验证记录：restrict-file-access-and-mask-secrets

任务起点提交：4f8cea7

## 任务验证

每个任务完成时追加一行。只有这里有通过记录的任务才能在 `tasks.md` 里打勾。

| 任务 | 运行的命令或检查 | 结果 | 备注 |
|---|---|---|---|
| 1.1 | `cargo test --manifest-path src-tauri/Cargo.toml security::`；变更测试有效性：把范围判断 `starts_with` 改成恒真后重跑，再恢复 | 14 passed（含 `..` 穿越、同名前缀 `cursor-evil`、范围外、新文件、不存在目录、根目录不存在、越界目录链接、`~` 展开等）；改坏后 5 个失败（范围外、`..`、同名前缀、不存在的 `..`、根目录不存在），恢复后全部通过 | 测试与实现同时写出，没有先看到“空实现下失败”，以改坏复核代替。**本机（Windows 无符号链接权限）有 3 个文件符号链接用例走“跳过”**（越界文件链接、断开的链接、范围内别名），已加目录联接（junction）退路，使“越界目录链接被拒绝”在本机真实运行；3 个跳过的用例留待 CI 验证（GitHub runner 通常可建链接）。测试发现一处与设计假设不同：Windows 的 `canonicalize` 会按字面折叠不存在路径里的 `..`，结果被判为范围外而拒绝（Unix 上则因“未存在部分含 `..`”拒绝），两种都是拒绝，只是错误文案不同，测试接受两种文案 |
| 1.2 | `cargo test`（全量）；`cargo check` | 42 passed（原 24 + 路径 14 + 登记 4）；`cargo check` 0 个警告 | 登记后项目目录在范围内、未登记不在、重复登记不增长、无法解析的路径被忽略、登记一个项目不放开它的兄弟目录。`security` 模块暂用 `#[allow(dead_code)]`，任务 3.2 接入命令后移除 |
| 2.1 | `cargo test security::mask`（键名规则相关）；变更测试有效性：把“单独的 key 不算敏感”改成恒真后重跑，再恢复 | JSON、压缩 JSON、TOML、`.env`、YAML 被遮蔽且键名保留；`tokenCount`、`max_tokens`、`keybindings`、`monkey`、`secretary` 不被遮蔽；布尔、null、空串、`${VAR}` 不遮蔽；源码里的 `apiKey = process.env.X` 不遮蔽；改坏后 2 个用例失败，恢复后通过 | **与规格的一处偏离**：单独的键名 `key`（如快捷键配置 `"key": "ctrl+s"`）不算敏感，`api_key`、`secretKey` 才算；已同步修改 `secret-masking` 规格。测试与实现同时写出，以改坏复核代替“先失败” |
| 2.2 | `cargo test security::mask`（形态与私钥块）；全量 `cargo test`；`cargo check`；变更测试有效性：把形态判断改成恒假后重跑，再恢复 | 8 种已知令牌、Bearer、JWT、PEM 私钥块（含未闭合）被遮蔽；短字符串与普通文本、`ask-me-…` 不误伤；CRLF 行尾保留；遮蔽结果不含原密钥；已遮蔽内容再遮蔽为 0 处；全量 60 passed（原 24 + 路径与登记 18 + 遮蔽 18），`cargo check` 0 警告；改坏后 3 个用例失败，恢复后通过 | `mask_secrets` 无密钥时原样返回、处数 0 |
| 3.1 | 先把 5 个直接调用命令的原有测试（读写往返、超过 10 MB、读不存在文件、列目录、列不存在目录）改为调用核心函数；再拆出 `read_file_core`、`save_file_core`、`list_dir_core`、`open_path_core`；`cargo test`；`cargo check` | 60 passed（原有 24 个断言内容全部不变），`cargo check` 0 警告 | 核心函数已带范围检查（比 tasks.md 写的“保持原有逻辑”多走了一步，因为测试要传入临时根目录）；命令暂用固定根目录，项目根目录登记与遮蔽在 3.2。`list_dir_core` 返回的路径沿用展开后的写法，不暴露规范化路径（Windows 上带 verbatim 前缀）。删除了不再使用的测试辅助函数 `block`。迁移前没有先看到失败：旧测试调用命令函数，迁移后调用的函数才存在，编译失败等同于“先失败” |
| 3.2 | `cargo test`（全量）；`cargo check`；变更测试有效性：① 去掉 `save` 里的占位符检查，② 让项目登记不生效，各重跑后恢复 | 68 passed（原 24 + 路径与登记 18 + 遮蔽 18 + 命令层 8），`cargo check` 0 警告；①使“保存拒绝占位符”失败，②使“登记后项目可读”失败，恢复后全部通过 | 命令层 8 个用例：四个命令对范围外路径与 `..` 都报错且范围外文件未被改动；范围内合法读写、列目录、打开仍可用；默认遮蔽、`reveal` 返回原文；保存拒绝占位符且文件不变；**集成检查**“读遮蔽 → 显示密钥 → 编辑 → 保存”保存后文件里原密钥仍在、没有标记；扫描到的项目登记前不可读、登记后可读；固定根目录是三个工具目录且不含整个 HOME。`security` 的 `#[allow(dead_code)]` 已移除。命令函数本身（带 `State` 参数）没有单独测试，靠核心函数测试加编译通过覆盖，`npm run tauri dev` 里的真实调用留到 CP5 手动验证 |
| 4.1 | 先改 `Tools.test.tsx`（桩返回 `{ content, masked_count }`，新增 4 个遮蔽用例）并运行：8 个全部失败；再改 `types.ts`、`Tools.tsx`；`npx vitest run src/pages/Tools.test.tsx`；变更测试有效性：去掉“编辑”按钮的禁用条件后重跑，再恢复 | 实现前 8 failed，原因是页面仍把返回值当字符串（`str.replace is not a function`）与找不到“编辑”按钮，即预期的契约不匹配；实现后 8 passed；改坏后“有遮蔽时禁用编辑”失败，恢复后通过 | 默认以 `reveal: false` 读取；有遮蔽时显示“已遮蔽 N 处疑似密钥”与“显示密钥”按钮，“编辑”禁用并带提示；点“显示密钥”以 `reveal: true` 重新读取，提示消失、可编辑；无遮蔽时不显示提示 |
| 4.2 | 同上的测试先行（保存按钮、Ctrl+S 都先弹确认，取消不写入，无改动时不弹）；`npm run lint`；`npm test`；`npm run build`；变更测试有效性：让 Ctrl+S 直接调用 `handleSaveFile` 跳过确认后重跑，再恢复 | lint 0 errors 0 warnings；3 个测试文件 19 passed（Tools 8 + Dashboard 7 + App 4）；build 通过；改坏后 I-001 用例失败，恢复后通过 | I-001 回归用例仍断言保存的是最新内容 `origabc`；`handleSaveFile` 的 `useCallback` 与 effect 顺序保留，effect 依赖改为 `requestSave`、`confirmingSave`。弹层用 `role="dialog"`、显示完整路径，Esc 关闭（Esc 没有单独测试）。后端拒绝保存时沿用现有“保存失败”提示。4.1 与 4.2 改的是同一组文件，合成一个提交。构建改动了 `tsconfig.tsbuildinfo`，已还原，没有提交（I-002） |
| 5.1 | 文档同步后 `manifest.mjs record` 三个受管规则文件、`manifest.mjs verify`；全量：`cargo check`、`cargo test`、`npm run lint`、`npm test`、`npm run build`、`npm audit`；手动：`npm run tauri dev`（两次，第二次事先 `cargo build`） | `verify` 全部 ok；`cargo check` 0 警告；`cargo test` 68 passed；lint 0 problems；`npm test` 3 个文件 19 passed；build 通过；`npm audit` found 0 vulnerabilities。**`npm run tauri dev` 两次都没能启动窗口**：Vite 的文件监听碰到被锁定的 `src-tauri/target/.../code_trail.dll` 报 `EBUSY` 后退出，记为范围外问题 I-004 | 更新：`project.md`（测试数量、文件命令的允许范围与遮蔽约定，替换“接受任意路径”的描述）、`scopes/tauri-backend.md`（文件命令必须走 `resolve_in_scope`、测试数量）、`scopes/frontend.md`（`FileContent` 契约、保存必须经过确认弹层）、`baseline.md`（测试数量与覆盖缺口）。**真实桌面窗口里的手动验证：未验证**——除 I-004 外，本会话也没有能操作原生窗口的工具，即使窗口启动也无法点击；需要你在本机（或修好 I-004 后）手动走一遍：展开工具、打开含密钥的配置看到遮蔽、显示密钥、编辑保存、取消保存、范围外路径报错。构建改动的 `tsconfig.tsbuildinfo` 已还原（I-002） |

## 规格一致性

`vr-spec-verify` 的结果（2026-12-10，只读产物与代码，不运行测试）：

| 维度 | 状态 |
|---|---|
| 完整性 | `tasks.md` 9/9 个任务与 1 项集成检查已完成；2 份规格变更共 9 条 ADDED 需求，均在代码中找到实现 |
| 正确性 | 9/9 条需求有对应实现与测试；22 个场景都有测试覆盖。其中“越界符号链接被拒绝”的文件链接用例在本机因权限跳过，目录链接用例在本机真实运行 |
| 一致性 | 设计决策 1–10 均已遵循；决策 5 的文字与实现有一处出入，已修订（见 W2） |

需求与实现的对应：

- file-access-scope：允许范围 → `main.rs` 的 `fixed_roots`、`current_roots`，`security.rs` 的 `AccessScope`；路径规范化 → `security::resolve`、`resolve_in_scope`；不存在的路径 → `resolve` 接回未存在部分，`list_dir_core` 对不存在目录返回空列表；写入确认 → `Tools.tsx` 的 `requestSave`、确认弹层；保留的 10 MB 限制 → `read_file_core`。
- secret-masking：默认遮蔽与识别规则 → `security::mask_secrets`、`mask_by_key`、`mask_by_shape`；手动显示 → `read_file_core` 的 `reveal` 与 `Tools.tsx` 的“显示密钥”；遮蔽下禁止编辑 → `Tools.tsx` 的“编辑”按钮 `disabled`，`save_file_core` 拒绝 `MASK`。

### CRITICAL

无。

### WARNING

- **W1 活动日志与对话详情里的文件链接可能被拒绝（需你确认）**：`Tools.tsx:401`（`handleLogClick` 打开 `log.file_path`）与 `Tools.tsx:846`（对话详情“涉及文件”）会打开工具记录里引用的任意项目文件。这些文件若不在三个工具目录或本次已扫描的项目里，现在会弹出“无法读取文件：路径不在允许范围内”。这符合你定下的“其余一律拒绝”，但提案的“需保留的现有行为”没有提到这两个入口，属于未写明的行为变化。处理：保持拒绝并把它写进提案与规格（推荐，不扩大范围），或者另开需求讨论是否把日志里引用的项目目录也纳入登记。
- **W2 设计决策 5 未写明“单独的 key 不算敏感”**：实现与规格已在任务 2.1 改为键名至少两个片段时 `key` 才敏感，`design.md` 仍只列出 `key`。已修订 `design.md` 决策 5，与规格、实现一致。

### SUGGESTION

- `Tools.tsx:842` 用 `fp.startsWith('/')` 判断对话里的文件是否可打开，Windows 路径永远不可点。这是历史行为，与 R3 无关，属于 R4 多平台的范围。

### 结论

没有 CRITICAL；WARNING 2 条（W2 已修复，W1 待你确认），SUGGESTION 1 条。本检查不代表验收通过，验收证据见下面各节。

## 回归验证

在 Windows 本机、提交 `954d8de`（此后只改了文档）上运行，对照 `baseline.md`。

| 类别 | 命令 | 结果 | 新增失败 | 历史遗留 |
|---|---|---|---|---|
| 静态检查 | `npm run lint`；`npm run build`（含 `tsc -b`）；`cargo check --manifest-path src-tauri/Cargo.toml` | lint 0 problems；类型检查与构建通过；`cargo check` 0 警告 | 无 | 构建的 chunk 超过 500 kB 警告（历史） |
| 单元 | `cargo test --manifest-path src-tauri/Cargo.toml`；`npm test` | 68 passed；3 个文件 19 passed | 无 | 无 |
| 集成 | `cargo test` 中的 `access_tests::masked_read_reveal_edit_save_flow_keeps_the_secret` 等命令层用例 | 通过：读遮蔽 → 显示密钥 → 编辑 → 保存后原密钥仍在、文件无标记 | 无 | 无 |
| 兼容性回归 | 原有 24 个 Rust 测试（其中 5 个迁移为调用核心函数、断言不变）；`Dashboard.test.tsx` 7 个、`App.test.tsx` 4 个 | 全部通过 | 无 | 无 |
| 端到端 | `npm run tauri dev` | **未运行成功**：Vite 监听到被锁定的 Rust 构建产物报 `EBUSY`，窗口未出现 | 无（与本任务无关） | I-004（开发服务器配置，已记入问题清单） |
| 性能与安全 | `npm audit`；范围与遮蔽的安全用例（见单元） | 0 vulnerabilities；越界、`..`、同名前缀、断开链接、目录联接用例通过 | 无 | 无 |

没有运行的部分：CI 尚未在本变更上运行（需要推送并开 PR，阶段 6 经你同意后进行），3 个文件符号链接用例在本机跳过、也要等 CI 验证；遮蔽对大文件的性能没有专门测量（逐行线性扫描，读取前已有 10 MB 上限）。

## 审查

| 意见 | 来源 | 处理 |
|---|---|---|

## QA

<实测的路径和结果。没有浏览器工具时写“未做真实浏览器验证”，并写明用什么代替。>

## 验收条件

对应 `proposal.md` 的验收条件，逐条给出证据。

| 验收条件 | 证据（测试名、命令输出或可观察结果） | 结论 |
|---|---|---|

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
