# Tasks

## 1. 依赖漏洞

- [x] 1.1 运行 `npm audit fix` 修复 6.x 范围内的漏洞，并逐条记录剩余项的结论
  - Files: `package.json`、`package-lock.json`、`.viberigor/changes/add-frontend-tests-and-ci/verification.md`
  - Steps: 先记录升级前的 `npm audit` 条目；执行 `npm audit fix`（不加 `--force`）；再次 `npm audit`，对每条剩余漏洞写“升级/接受”及理由
  - Verify: `npm audit` 的输出与结论逐条对应；`npm run build` 退出码 0；`npm run dev` 能启动并响应 `http://127.0.0.1:1420`
  - No test needed: 只升级构建工具依赖，不改行为；验证靠构建、开发服务和审计输出

## 2. 测试框架与首批测试

- [x] 2.1 安装 Vitest 3、jsdom、Testing Library，并建立配置与脚本
  - Files: `package.json`、`package-lock.json`、`vitest.config.ts`、`src/test/setup.ts`
  - Steps: 安装 devDependencies（`vitest@^3`、`jsdom`、`@testing-library/react`、`@testing-library/jest-dom`、`@testing-library/user-event`）；写 `vitest.config.ts`（jsdom、`globals: false`、`setupFiles`）；`setup.ts` 引入 `@testing-library/jest-dom/vitest`；加脚本 `"test": "vitest run"`；写一个只断言 `1 + 1 = 2` 的冒烟测试验证框架可运行后删除
  - Verify: `npm test` 退出码 0 且发现冒烟测试；`npm run build` 退出码 0
  - Depends on: 1.1
  - No test needed: 工具链搭建，冒烟测试即验证
- [x] 2.2 仪表盘测试
  - Files: `src/pages/Dashboard.test.tsx`
  - Steps: 先写会失败的测试再确认失败原因是断言而不是加载错误；对 `../utils/tauri` 的 `invoke` 打桩，按 `get_tools_status`、`get_stats` 返回 `ToolInfo[]`、`ToolStats[]`；用例：加载中显示“加载中”；返回数据后“会话总数”“操作记录”“记忆条目”等于各工具之和；“已发现工具”显示 `已发现数 / 总数`；趋势卡片显示“暂无按日期统计的活动数据”且页面不含“演示数据”；没有工具时不报错
  - Verify: `npm test -- src/pages/Dashboard.test.tsx` 全部通过；故意把 `Dashboard.tsx` 里会话总数的求和改成 `0`，对应测试失败，再恢复，并把这次失败与恢复后的通过记入 `verification.md`
  - Depends on: 2.1
- [x] 2.3 应用壳测试
  - Files: `src/App.test.tsx`
  - Steps: 对 `./utils/tauri` 打桩，并把 `./pages/Tools` 整体桩成占位组件；用例：默认显示仪表盘；点击侧边栏“工具管理”显示工具页占位；点击“设置”显示“开发中”占位；再点“仪表盘”回到仪表盘
  - Verify: `npm test -- src/App.test.tsx` 全部通过；`npm test` 全部通过
  - Depends on: 2.1
  - 先读 `src/App.tsx` 与 `src/components/Sidebar.tsx` 确认实际的文案与可访问名称，以其为准写断言

## 3. Lint

- [x] 3.1 引入 ESLint 并让现有代码通过
  - Files: `package.json`、`package-lock.json`、`eslint.config.js`，以及 Lint 报出缺陷的 `src/**` 文件（仅最小修正）
  - Steps: 安装 `eslint@^9`、`@eslint/js`、`typescript-eslint@^8`、`eslint-plugin-react-hooks`、`globals`；写 flat config（`recommended`，`react-hooks/exhaustive-deps` 为 warn；忽略 `dist`、`src-tauri`、`node_modules`）；加脚本 `"lint": "eslint ."`；运行并处理：缺陷类错误做最小修正并逐条记入 `verification.md`，拿不准的降为 warn 并记入范围外问题
  - Verify: `npm run lint` 退出码 0；`npm run build` 与 `npm test` 仍通过；`git diff --stat -- src` 里除测试文件外的改动逐条在 `verification.md` 有记录
  - Depends on: 2.2、2.3（测试文件也要通过 Lint）
  - No test needed: Lint 修正若涉及行为，由 2.2、2.3 的测试和构建覆盖；本任务不新增行为

## 4. CI

- [x] 4.1 添加 GitHub Actions 工作流
  - Files: `.github/workflows/ci.yml`
  - Steps: 触发 `push`（`main`）与 `pull_request`；矩阵 `windows-latest`、`macos-latest`、`ubuntu-latest`，`fail-fast: false`；步骤：checkout、setup-node（24，缓存 npm）、Rust stable、`Swatinem/rust-cache`、Ubuntu 专用系统包（对照 Tauri 官方前置依赖文档）、`npm ci`、`npm run lint`、`npm test`、`npm run build`、`cargo check --manifest-path src-tauri/Cargo.toml`、`cargo test --manifest-path src-tauri/Cargo.toml`；各 action 用实施时核对过的当前主版本
  - Verify: 本地用 YAML 解析器加载文件无语法错误，并断言三平台与六条命令都在；在本机运行同样的六条命令全部通过；GitHub 上的实际运行结果标为“未验证（待推送）”
  - Depends on: 3.1
  - No test needed: 配置文件，无可单测的行为

## 5. 文档与基线

- [x] 5.1 更新规则、流程与基线并重新登记哈希
  - Files: `.viberigor/rules/project.md`、`.viberigor/workflow/engineering.md`、`.viberigor/rules/scopes/frontend.md`、`.viberigor/artifacts/project/context/baseline.md`、`.viberigor/manifest.json`
  - Steps: 先 `manifest.mjs verify` 核对哈希；把“没有前端测试/Lint/CI”改为实际状态，命令表加 `npm run lint`、`npm test`；`frontend.md` 的验证节加这两个命令；`baseline.md` 加前端测试与 Lint 的结果、`npm audit` 结论、CI 未在 GitHub 上验证；`manifest.mjs record` 改过的文件
  - Verify: `node .claude/skills/vr-onboard/scripts/manifest.mjs verify` 全部 ok；文档中不再出现“没有前端测试”“没有 Lint”“没有 CI”的现状描述
  - Depends on: 4.1
  - No test needed: 文档

## 6. 集成检查

- [x] 6.1 全量命令与测试有效性复核
  - Files: `.viberigor/changes/add-frontend-tests-and-ci/verification.md`
  - Steps: 依次运行 `npm ci`、`npm run lint`、`npm test`、`npm run build`、`cargo check --manifest-path src-tauri/Cargo.toml`、`cargo test --manifest-path src-tauri/Cargo.toml`，记录命令、退出码和测试数；确认 `cargo test` 仍是 24 passed
  - Verify: 六条命令退出码全为 0；`cargo test` 输出 `24 passed`
  - Depends on: 5.1
  - No test needed: 集成验证，不新增代码
