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

本变更 `skip_specs: true`，没有规格变更。

## 回归验证

失败项逐个对照测试基线，标明是新增还是历史遗留。

| 类别 | 命令 | 结果 | 新增失败 | 历史遗留 |
|---|---|---|---|---|

## 审查

| 意见 | 来源 | 处理 |
|---|---|---|

## QA

待填。

## 验收条件

| 验收条件 | 证据 | 结论 |
|---|---|---|

## 未覆盖的范围

待填。

## 交付

变更说明：待填。

| 步骤 | 状态 | 链接或说明 |
|---|---|---|
| 正式规格已同步 | 不适用（skip_specs） | |
| PR | | |
| 合并 | | |
| 发布 | | |
| 发布后验证 | | |

本任务记下的范围外问题：`Tools.tsx:280` 的 `useEffect` 缺少依赖 `handleSaveFile`（react-hooks/exhaustive-deps 警告），尚未记入 `issues.md`，待阶段 6 向用户确认
