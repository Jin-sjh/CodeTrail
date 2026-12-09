# Tasks

检查点（L3）：CP1 = 1.x，CP2 = 2.x，CP3 = 3.x，CP4 = 4.x，CP5 = 5.x。每个检查点完成后停下，等用户确认再继续，并各留一个提交作为恢复点。

## 1. 路径范围校验（CP1）

- [x] 1.1 新增 `security.rs` 的路径解析与范围判断
  - Files: `src-tauri/src/security.rs`（新增）、`src-tauri/src/main.rs`（只加 `mod security;`）
  - Steps: 先写会失败的测试；实现 `expand_home`（`~/`、`~\`）、`resolve`（最深已存在祖先 canonicalize，接回未存在部分，剩余含 `..`/根组件则拒绝）、`resolve_in_scope(path, roots) -> Result<PathBuf, String>`（根目录同样 resolve，用 `Path::starts_with` 按组件比较）；错误文案按设计决策 4
  - Verify: `cargo test --manifest-path src-tauri/Cargo.toml security::` 通过，用例覆盖：范围内文件、范围外、`..` 穿越、同名前缀目录（`cursor-evil`）、范围内新文件、范围内不存在目录、根目录本身不存在、越界符号链接（Windows 无权限创建时跳过并在验证记录写明）；`cargo check` 无新警告
  - Depends on: 无

- [x] 1.2 登记项目根目录的 `AccessScope`
  - Files: `src-tauri/src/security.rs`
  - Steps: 先写测试；实现 `AccessScope`（`Mutex<Vec<PathBuf>>`）的 `register`（规范化、去重）与 `roots(extra_fixed)`；固定根由命令层传入，本任务只提供合并与登记
  - Verify: `cargo test security::scope` 通过：登记后项目目录在范围内，未登记不在，重复登记不增长
  - Depends on: 1.1

## 2. 密钥遮蔽（CP2）

- [x] 2.1 配置类文件判定与键名规则
  - Files: `src-tauri/src/security.rs`
  - Steps: 先写测试；实现 `is_config_file(path)`、键名切片（非字母数字与驼峰边界）、最后片段是否属于敏感词集合、行内 `键:值`/`键=值`/`"键":"值"` 的值定位与替换，布尔/null/空串不遮蔽
  - Verify: `cargo test security::mask_key` 通过：JSON、TOML、`.env`、YAML 的 fixture 被遮蔽且键名保留；`tokenCount`、`max_tokens`、`keybindings` 不被遮蔽；非配置文件的 `const apiKey = process.env.X` 不被遮蔽
  - Depends on: 1.1

- [x] 2.2 形态规则与私钥块，合成 `mask_secrets`
  - Files: `src-tauri/src/security.rs`
  - Steps: 先写测试；实现已知前缀令牌（`sk-` ≥20、`ghp_` 等、`xox*-`、`AKIA`+16、`AIza`+35）、`Bearer` ≥16、三段式 JWT、PEM 私钥块；合成 `mask_secrets(content, path) -> (String, usize)`；标记常量 `MASK`，不含原值任何字符
  - Verify: `cargo test security::mask` 通过：每种形态一条正例、普通文本与短字符串的反例；遮蔽后的字符串里搜不到原密钥；`mask_secrets` 对无密钥内容返回原文与 0
  - Depends on: 2.1

## 3. 命令接入（CP3）

- [ ] 3.1 拆出核心函数并迁移现有测试
  - Files: `src-tauri/src/main.rs`
  - Steps: 先把现有两处直接调用命令的测试改为调用即将出现的核心函数（失败）；拆出 `read_file_core(path, roots, reveal)`、`save_file_core(path, content, roots)`、`list_dir_core(path, roots)`，保持原有逻辑（10 MB 限制、空目录返回空列表）；命令函数暂时不变
  - Verify: `cargo test` 24 个原有测试全部通过（迁移后的两处断言内容不变）
  - Depends on: 1.2

- [ ] 3.2 命令接入范围检查、遮蔽与登记
  - Files: `src-tauri/src/main.rs`
  - Steps: 先写测试；`FileContent { content, masked_count }`；`read_file_content(path, reveal)` 校验范围后读取，`reveal` 缺省 false 时遮蔽，10 MB 判断在遮蔽之前；`save_file_content` 校验范围并拒绝含 `MASK` 的内容；`list_dir_contents`、`open_path` 校验范围，`open_path` 把规范化路径传给 `open`；`scan_project_data` 返回前登记 `project_path`；`.manage(AccessScope::default())`；固定根按设计决策 2 拼出
  - Verify: `cargo test` 全部通过且新增用例覆盖：四个命令的范围外错误、读取遮蔽与 `reveal`、保存拒绝标记、范围内合法读写、登记后项目目录可访问；`cargo check` 无警告
  - Depends on: 3.1、2.2

## 4. 前端（CP4）

- [ ] 4.1 契约适配与遮蔽 UI
  - Files: `src/types.ts`、`src/pages/Tools.tsx`、`src/pages/Tools.test.tsx`
  - Steps: 先改测试：`read_file_content` 桩返回 `{ content, masked_count }`，新增用例“有遮蔽时显示提示与处数、编辑按钮禁用”“点显示密钥后以 `reveal: true` 重新读取并可编辑”“无遮蔽时行为不变”；再改 `types.ts` 与 `handleViewFile`（读取并保存 `masked_count`、是否已显示密钥的状态），加提示条与“显示密钥”按钮，并让“编辑”按钮在遮蔽状态下禁用
  - Verify: `npm test -- src/pages/Tools.test.tsx` 通过；`npm run lint` 退出码 0 且无新警告
  - Depends on: 3.2

- [ ] 4.2 保存二次确认弹层
  - Files: `src/pages/Tools.tsx`、`src/pages/Tools.test.tsx`
  - Steps: 先改测试：保存按钮与 Ctrl+S 都先出现含文件路径的弹层，点“确认保存”才调用 `save_file_content`（原 I-001 回归用例的期望仍为最新内容 `origabc`），点“取消”不调用；实现 `requestSave` 与弹层，保留 `handleSaveFile` 的 `useCallback`、依赖与 effect 的先后顺序（见 I-001）；后端拒绝保存时用现有的“保存失败”提示显示错误
  - Verify: `npm test` 全部通过；`npm run lint` 0 错误 0 警告；`npm run build` 退出码 0
  - Depends on: 4.1

## 5. 文档与全量验证（CP5）

- [ ] 5.1 文档同步与全量验证
  - Files: `.viberigor/rules/project.md`、`.viberigor/rules/scopes/tauri-backend.md`、`.viberigor/rules/scopes/frontend.md`、`.viberigor/artifacts/project/context/baseline.md`、`.viberigor/changes/restrict-file-access-and-mask-secrets/verification.md`
  - Steps: 把“任意路径无限制”的描述改为新的允许范围与遮蔽约定；更新测试数量；重新登记受管文件哈希；跑全量验证并记入 `verification.md`
  - Verify: `cargo check`、`cargo test`、`npm run lint`、`npm test`、`npm run build`、`npm audit` 全部通过；`node .claude/skills/vr-onboard/scripts/manifest.mjs verify` 全部 ok；手动在 `npm run tauri dev` 里验证展开工具、看遮蔽、显示密钥、保存确认、范围外路径报错——无法运行时在验证记录里写“未验证”
  - Depends on: 4.2
  - No test needed: 文档与验证任务

## 集成检查

- [ ] 用 fixture 临时目录跑一遍“读遮蔽内容 → 显示密钥 → 编辑 → 保存”的后端流程，确认保存后的文件里没有遮蔽标记且原密钥未丢失（后端测试）
