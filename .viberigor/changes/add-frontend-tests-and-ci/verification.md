# 验证记录：add-frontend-tests-and-ci

任务起点提交：cf321c0

## 任务验证

每个任务完成时追加一行。只有这里有通过记录的任务才能在 `tasks.md` 里打勾。

| 任务 | 运行的命令或检查 | 结果 | 备注 |
|---|---|---|---|
| 1.1 | `npm audit`（升级前）→ `npm audit fix`（不加 `--force`）→ `npm audit`；`npm run build`；启动 vite 并请求 `http://127.0.0.1:1420/` | 升级前 7 条（vite、postcss、source-map-js、postcss-selector-parser、browserslist、nanoid、baseline-browser-mapping，2 moderate / 5 high）；`audit fix` 后 `found 0 vulnerabilities`；build exit 0；dev 返回 HTTP 200 | vite 升到 6.4.6、postcss 到 8.5.34、source-map-js 到 1.3.0，均在原半兼容范围内；无剩余漏洞，没有需要“接受”的条目 |
| 2.1 | `npm install -D vitest@^3 jsdom @testing-library/*`；临时冒烟测试 `npm test`；`npm run build` | 冒烟测试 1 passed（Vitest 3.2.7，jest-dom 匹配器可用）；build exit 0；之后已删除冒烟测试 | `@testing-library/jest-dom@8` 要求 Vitest 5（peer 冲突，ERESOLVE），改用 `^6.9.1`；jsdom 为 ^31.0.1 |
| 2.2 | `npx vitest run src/pages/Dashboard.test.tsx`；变更测试有效性：把 `Dashboard.tsx` 的会话总数求和改成 `sum + 0` 后重跑，再 `git checkout` 恢复后重跑 | 7 passed；改坏后“统计卡片的总数等于各工具之和”失败（`expected '0' to be '7'`），其余 6 个仍通过；恢复后 7 passed，`git status` 里 `Dashboard.tsx` 无改动 | 这是为现有行为补的特征测试，首次运行就应通过，所以以改坏复核代替“先看到失败”。首次运行因 jsdom 缺 `ResizeObserver` 失败（9 个未捕获异常），在 `src/test/setup.ts` 加空实现桩解决，没有改业务代码。满足验收条件 1、2 |
| 2.3 | `npm test`；`npm run build` | 2 个测试文件 11 passed（Dashboard 7 + App 4）；build exit 0（`tsc -b` 已包含测试文件的类型检查） | 与 2.2 一样是特征测试；`Tools` 整体桩成占位。侧边栏通过 App 测试覆盖；断言用 `getByRole('heading')` 区分仪表盘标题与侧边栏同名按钮 |
| 3.1 | `npm run lint`（首次 22 errors + 1 warning；修正后）；`npm test`；`npm run build`；`git diff -- src` | lint exit 0（0 errors，1 warning）；11 passed；build exit 0 | 首次的 15 条错误来自 `.claude/skills/.../manifest.mjs`（非项目源码），改为在 `eslint.config.js` 忽略 `.claude`、`.viberigor`。`src/` 里 7 条 `no-unused-vars` 错误只删除死代码，共 5 行：`Dashboard.tsx` 未用的 lucide `PieChart` 导入；`Tools.tsx` 未用的 `Copy` 导入、从未被读取的状态 `conversationFiles`、`selectedLog`（含各自的 setter，也从未调用）、未使用的局部变量 `isAI`。没有改任何逻辑。保留的 1 条 warning：`Tools.tsx:280` 的 `useEffect` 缺少依赖 `handleSaveFile`（`react-hooks/exhaustive-deps`），改它会改变副作用触发时机，不属于本任务，作为范围外问题留待处理。**与设计的偏离**：ESLint 用 ^10.16.0 而非 ^9，因为 9.x 安装时提示 “no longer supported”，typescript-eslint 8.75 与 react-hooks 7.1 的 peer 范围都包含 10，已在 design.md 决策 6 更正 |
| 4.1 | 用 PyYAML 加载 `.github/workflows/ci.yml`；在本机按工作流顺序运行同样的命令：`npm ci`、`npm run lint`、`npm test`、`npm run build`、`cargo check`、`cargo test` | YAML 可解析，矩阵为 windows/macos/ubuntu，`fail-fast: false`，触发为 push(main)+pull_request，六条命令顺序齐全；本机（Windows）六条全部 exit 0（lint 0 errors 1 warning；11 个前端测试；`cargo test` 24 passed） | **GitHub 上的实际运行未验证（待推送）**。另有两处未能核实：① 本机没有 `gh`，无法查询 action 的最新主版本，用了 `actions/checkout@v4`、`setup-node@v4`、`rust-cache@v2`、`dtolnay/rust-toolchain@stable`（都是长期有效的主版本，可能有更新的主版本）；② Ubuntu 的系统包清单来自第三方指南，搜索结果里没有出现 Tauri 官方前置依赖页，首次在 Ubuntu 上运行失败时以官方文档为准修正。`npm run build` 放在 cargo 之前，因为 `frontendDist` 指向 `../dist`，编译期需要它存在。`npm ci` 提示 recharts 2.x 已不再维护，属于后续升级议题 |
| 5.1 | `manifest.mjs verify`（改前、改后）；`grep` 检索“没有前端/没有测试/没有 Lint/没有 CI”现状描述 | 改前、改后 `verify` 全部 ok；`project.md`、`engineering.md`、`scopes/frontend.md`、`scopes/tauri-backend.md`、`baseline.md` 已更新并重新登记哈希；三份规则文档中已无上述过期描述 | `scopes/tauri-backend.md` 里“项目目前没有 Rust 测试”是前置阶段遗留的过期描述，顺手更正为 24 个测试。baseline 补记 lint、前端测试、CI（标明未在 GitHub 运行）和漏洞结论 |
| 6.1 | `npm ci`、`npm run lint`、`npm test`、`npm run build`、`cargo check --manifest-path src-tauri/Cargo.toml`、`cargo test --manifest-path src-tauri/Cargo.toml` | 六条均 exit 0：`npm ci` 装 352 个包；lint 0 errors 1 warning；11 passed；build 通过；`cargo check` 通过；`cargo test` 24 passed（lib 目标 0 个，bin 目标 24 个） | Windows 本机。其余两个平台与 GitHub 上的运行未验证 |

## 规格一致性

本变更 `skip_specs: true`，没有规格变更，规格一致性检查不适用。`tasks.md` 的 7 个任务全部为 `[x]`，每个在上表都有对应的通过记录（手工核对）。

## 回归验证

失败项逐个对照测试基线，标明是新增还是历史遗留。本节的运行在审查修复和 Vitest 5 升级之后，提交前的 HEAD 为 e1e2304 加上本次修复的改动。

| 类别 | 命令 | 结果 | 新增失败 | 历史遗留 |
|---|---|---|---|---|
| 静态检查 | `npm run lint`；`tsc -b`（含在 `npm run build`） | lint exit 0（0 errors，1 warning）；类型检查通过 | 无 | 1 条 `exhaustive-deps` 警告（`Tools.tsx:280`），原先就存在 |
| 单元 | `npm test`（Vitest 5.1.2）；`cargo test --manifest-path src-tauri/Cargo.toml` | 前端 2 个文件 11 passed；Rust 24 passed | 无 | 无 |
| 集成 | 无 | 不适用：项目没有集成测试 | — | — |
| 兼容性回归 | `npm run build`；`cargo check`；`npm run dev` 启动并请求 `http://127.0.0.1:1420/`（任务 1.1 时，vite 6.4.6） | build exit 0；`cargo check` exit 0；dev 返回 200 | 无 | chunk 超过 500 kB 的警告（基线已记） |
| 端到端 | 无 | 不适用：未运行 `npm run tauri dev`，本变更不改运行时代码，只删除 5 行死代码 | — | — |
| 性能与安全 | `npm audit` | 0 个漏洞（Vitest 3 时曾有 3 条，已升级修复，见审查表） | 无 | 无 |

测试有效性（变异检查，见审查表）：把条件改反后测试都会失败，再恢复。

## 审查

范围 `cf321c0..e1e2304`，只读审查；检查前工作区干净，HEAD 为 e1e2304。按五个维度逐项过了一遍。

| 意见 | 来源 | 处理 |
|---|---|---|
| **Critical**：Vitest 3.2.7 带入 3 条漏洞（`tinypool` 原型污染可致 RCE、`@vitest/mocker` 路径穿越，2 条 critical），`npm audit` 不再为 0，违背验收条件 5 | 阶段 5 运行 `npm audit` | 已修复：升到 Vitest 5.1.2（核实 peer 为 `vite ^6.4 \|\| ^7 \|\| ^8`，与 Vite 6.4.6 兼容）；lint、11 个测试、build 通过，`npm audit` 为 0；`design.md` 决策 1 与 `baseline.md` 已更正 |
| 必改：CI 工作流没有 `permissions`，默认令牌可能带写权限，本流水线只需要读 | 审查（安全） | 已修复：`ci.yml` 顶层加 `permissions: contents: read` |
| 必改：`tsconfig.tsbuildinfo` 是被跟踪的构建缓存，我在 2.1 和 2.3 的提交里用 `git add -A` 带进了无关改动 | 审查（范围） | 已修复：恢复为起点版本。后续每次 `npm run build` 都会重新改写它，作为范围外问题记录：该文件应当被 `.gitignore` 忽略并从版本控制中移除（规则要求先不动） |
| Nit：测试名“同时向后端请求”并不检查是否并发 | 审查（测试） | 已修复：改为“向后端请求工具状态和统计两个命令” |
| Nit：`tseslint.config` 已被 typescript-eslint 标记为过时，推荐用 ESLint 的 `defineConfig` | 审查（可读性） | 已修复：改用 `eslint/config` 的 `defineConfig`，lint 结果不变 |
| FYI：`vitest.config.ts` 没有复制 `vite.config.ts` 的 `@` 路径别名 | 审查（架构） | 不处理：`src/` 都用相对路径导入。以后有代码用 `@` 别名时需补上 |
| FYI：`ResizeObserver` 桩是全局空实现，图表不会真正渲染，图表本身没有被测试 | 审查（测试） | 不处理：设计已写明，只断言页面文字 |
| 变异检查：App 里把 `activeTab === 'tools'` 改成 `!==` | 阶段 5 实验 | 4 个 App 测试失败，其余通过；已恢复 |
| 变异检查：仪表盘“已发现工具”的过滤条件取反 | 阶段 5 实验 | “已发现工具显示为…”失败，其余通过；已恢复 |
| 变异检查：把空状态文案改成“演示数据” | 阶段 5 实验 | “活动趋势显示空状态…”失败，其余通过；已恢复 |
| 变异检查：会话总数求和改成 `sum + 0` | 任务 2.2 | 对应测试失败；已恢复 |
| 无其他发现：未引入密钥，测试只用桩数据，不读真实用户数据；`src/` 里除测试外只删除 5 行死代码，无逻辑改动 | 审查（正确性、安全） | — |

## QA

本变更不改运行时代码，没有做真实浏览器或 Tauri 窗口验证。代替的做法：`npm run build` 通过、`npm run dev` 启动并返回 HTTP 200（任务 1.1），以及 11 个 DOM 层测试。

## 验收条件

| 验收条件 | 证据 | 结论 |
|---|---|---|
| 1. `npm test` 通过，含仪表盘和侧边栏切换测试；仪表盘测试证明趋势空状态、总数等于桩数据之和 | `npm test`：2 个文件 11 passed；“统计卡片的总数等于各工具之和”“活动趋势显示空状态…” | 通过 |
| 2. 把会话总数计算改错，测试失败 | 任务 2.2 的变异记录：`expected '0' to be '7'` | 通过 |
| 3. `npm run lint` 退出码 0 | 0 errors，1 warning | 通过 |
| 4. `ci.yml` 本地 YAML 校验通过，列出三平台与六条命令；GitHub 上的结果待推送确认 | PyYAML 加载通过，矩阵与六条命令齐全；`permissions: contents: read` | 通过：PR #1 的 CI 运行（提交 783f278）三个平台全部 success，见 https://github.com/Jin-sjh/CodeTrail/actions/runs/48016694269 |
| 5. `npm audit` 每条漏洞有结论 | 当前 `found 0 vulnerabilities`；过程见任务 1.1 与审查表 | 通过 |
| 6. `npm run build`、`cargo check`、`cargo test`（24 passed）仍通过 | 本节回归验证 | 通过 |
| 7. 规则、流程、基线已更新，`manifest.mjs verify` 全部 ok | 任务 5.1；`verify`：All managed files match the manifest | 通过 |

## 未覆盖的范围

- 已验证：CI 在 GitHub 上三个平台（windows-latest、macos-latest、ubuntu-latest）全部通过（提交 783f278，https://github.com/Jin-sjh/CodeTrail/actions/runs/48016694269）。Ubuntu 系统包清单与 action 主版本因此都实际可用。
- CI 运行之后又新增的提交（记录 CI 结果的文档改动）没有再跑 CI。
- macOS、Linux 本机的 `cargo check`、`cargo test`、前端测试：只在 Windows 本机验证。
- `Tools.tsx`（1181 行）没有测试；图表内容没有被断言。
- 未运行 `npm run tauri dev` 的桌面应用实测。

## 交付

变更说明（项目没有 CHANGELOG，写在这里）：

- 改了什么：新增前端测试（Vitest，11 个）、ESLint、三平台 GitHub Actions 工作流；`npm audit` 漏洞清零（vite 升到 6.4.6，Vitest 升到 5）；删除 5 行未使用的前端代码。
- 对使用的影响：无。运行时代码、最终安装包和界面行为都没有变化。
- 升级时要注意：开发者现在有 `npm test` 和 `npm run lint`，提交前应运行；CI 首次在 GitHub 上运行的结果待确认。

| 步骤 | 状态 | 链接或说明 |
|---|---|---|
| 正式规格已同步 | 不适用 | `skip_specs: true`，没有规格变更 |
| PR | 已开（用户） | https://github.com/Jin-sjh/CodeTrail/pull/1 ；分支 `chore/frontend-tests-and-ci` |
| 合并 | 未做 | 依赖 PR |
| 发布 | 不适用 | 开发工具链变更，不发布 |
| 发布后验证 | 不适用 | CI 三平台通过，见上；这不是发布 |

本任务记下的范围外问题：I-001（`Tools.tsx` Ctrl/Cmd+S 可能保存过期内容，高）、I-002（`tsconfig.tsbuildinfo` 被跟踪，低）、I-003（`@types/react` 与 react 19 不一致，低，来自 R6）。用户 2026-12-08 决定全部暂缓，状态保持 `待提交`，下次交付时再问；I-001 建议作为单独的修复任务。
