# Proposal

## Why

前端没有测试、没有 Lint，仓库没有 CI，后续 R3（安全）、R4（多平台）、R5（适配层）都要改核心链路，改动没有保护，也没法在三个平台上验证。先建立这层保护。

## Classification

- **Type**: other（工程化：测试、Lint、CI，不改变产品行为）
- **Level**: L2（C2：新增测试框架、Lint、CI 工作流，涉及前端、配置、流水线三处；R2：新增开发依赖和 CI 配置，不动业务代码，可整体回退）

## What Changes

- 新增前端测试框架（Vitest + jsdom + Testing Library，具体选型在 `design.md` 确认），`package.json` 增加 `npm test` 脚本。
- 为现有前端补第一批测试：对 `invoke` 打桩，覆盖仪表盘（统计汇总、趋势空状态、无工具时的表现）、侧边栏与页面切换（`App.tsx`）。测试只用桩数据，不读真实用户数据。
- 新增 Lint（ESLint + typescript-eslint + react-hooks 规则），增加 `npm run lint` 脚本；先让现有代码通过，不借此大规模改业务代码。
- 新增 GitHub Actions 工作流 `.github/workflows/ci.yml`：在 Windows、macOS、Ubuntu 上执行 `npm ci`、`npm run lint`、`npm test`、`npm run build`、`cargo check`、`cargo test`；Ubuntu 上安装 Tauri 所需的系统库。
- 处理 `npm audit`：当前报告 7 个漏洞（2 个 moderate，5 个 high，涉及 `vite`、`postcss`、`source-map-js` 等，均为构建与开发工具链）。逐条判断：能无破坏升级的升级，不能的写入基线并说明接受理由。
- 更新 `.viberigor/rules/project.md`、`workflow/engineering.md` 的验证命令表与“没有前端测试/Lint/CI”的描述，更新测试基线 `baseline.md`，重新登记哈希。
- 不包含：Rust 后端测试的扩充（已有 24 个）；构建产物 chunk 超过 500 kB 的警告（单独任务）；端到端（Tauri 窗口）测试；推送与开 PR（需你另行同意）。

## Existing Behavior To Preserve

- 应用行为完全不变：不修改 `src/` 业务代码与 `src-tauri/` 业务代码（为通过 Lint 必须的最小修正除外，逐条记录）。
- `npm run build`、`cargo check`、`cargo test`（24 个）保持通过。
- 依赖升级若涉及 `vite`，构建输出与开发服务（`127.0.0.1:1420`）行为不变，`tauri.conf.json` 的开发与构建命令不变。

## Acceptance Criteria

1. `npm test` 在本机通过，且至少包含仪表盘、侧边栏与页面切换的测试；其中仪表盘测试能证明趋势卡片显示空状态、统计总数等于后端桩数据之和。
2. 把仪表盘“会话总数”的计算故意改错后，对应测试会失败（变更测试有效性的实际证据，记入验证记录）。
3. `npm run lint` 在本机退出码为 0。
4. `.github/workflows/ci.yml` 在本地用 YAML 校验通过，并列出 Windows、macOS、Ubuntu 三个平台上的上述六条命令；首次在 GitHub 上实际运行的结果由你推送后确认（推送需你同意，未推送前这一条记为“未验证”）。
5. `npm audit` 的每条漏洞有结论：已升级修复，或写入 `baseline.md` 并说明接受理由；升级后 `npm run build` 与 `npm test` 通过。
6. `npm run build`、`cargo check`、`cargo test`（24 passed）仍然通过。
7. 项目规则、工程流程与基线文档的相关描述已更新，`manifest.mjs verify` 全部 ok。

## Capabilities

### New Capabilities
无。本变更不改变任何产品行为，在 `change.yaml` 中设 `skip_specs: true`。

### Modified Capabilities
无。

## Source

- **Document**: `source/optimization-requirements-v1.md`（R7）
- **Date or version**: 2026-12-08，提交 `48f4146`
- **Added by clarification**: 你已同意新增前端测试框架、Lint 和 GitHub Actions CI；目标平台为 Windows、macOS、Linux。本提案补充的假设（待你确认）：
  1. CI 在每次向 `main` 推送和每个 PR 上运行；
  2. Lint 的警告不让 CI 失败，错误才失败；
  3. 首批测试只做仪表盘与应用壳，`Tools.tsx`（1181 行）的测试留到 R3、R5 改动它时随改动补上。

## Impact

- 新增文件：`vitest` 与 ESLint 的配置、`src/**/*.test.tsx`、`.github/workflows/ci.yml`。
- `package.json`、`package-lock.json`：新增开发依赖（vitest、jsdom、@testing-library/react 与 jest-dom、eslint、typescript-eslint、eslint-plugin-react-hooks），可能升级 `vite` 等以修复漏洞。
- 文档：`.viberigor/rules/project.md`、`workflow/engineering.md`、`artifacts/project/context/baseline.md`。
- 不影响运行时代码与最终安装包。
