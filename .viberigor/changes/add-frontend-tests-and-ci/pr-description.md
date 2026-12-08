## 1. 需求文档与关联任务

- 需求文档：[proposal.md](.viberigor/changes/add-frontend-tests-and-ci/proposal.md)；原始需求 [source/optimization-requirements-v1.md](.viberigor/changes/add-frontend-tests-and-ci/source/optimization-requirements-v1.md)（R7）
- 关联 Issue：无（范围外问题 I-001、I-002、I-003 记在 `.viberigor/issues.md`，尚未提交到问题跟踪系统）

## 2. 功能描述

给项目补上工程保护：前端测试、Lint、三平台 CI，并清掉依赖漏洞。同一批提交里还包含此前完成的 R1（去掉仪表盘的随机模拟趋势）和 R6（清理未使用依赖、更正 README），以及前置阶段的文档与后端特征测试。不改变产品行为。

## 3. 修改范围

- `package.json`、`package-lock.json`：新增 vitest、jsdom、Testing Library、ESLint 等开发依赖和 `test`、`lint` 脚本；`npm audit fix` 升级 vite 等；删除未使用的 `zustand`、`@tanstack/react-router`，声明 `react`、`react-dom`。
- `vitest.config.ts`、`src/test/setup.ts`、`src/pages/Dashboard.test.tsx`、`src/App.test.tsx`：11 个前端测试，只用桩数据。
- `eslint.config.js`：ESLint 10 flat config。
- `.github/workflows/ci.yml`：Windows、macOS、Ubuntu 上跑 lint、测试、构建、`cargo check`、`cargo test`。
- `src/pages/Dashboard.tsx`、`src/pages/Tools.tsx`：只删除未使用的导入、状态和变量（5 行），无逻辑改动；R1 另外移除了仪表盘的随机趋势曲线，改为空状态。
- `src-tauri/Cargo.toml`：删除未使用的 `home`、`chrono`；`src-tauri/src/main.rs` 新增 9 个特征测试（前置阶段）。
- `README.md`、`.viberigor/`：规则、流程、基线、前置阶段文档、需求与验证记录。

有意未改动的部分：

- `Tools.tsx` 快捷键保存可能写入过期内容（I-001），本 PR 不修，已记录。
- `tsconfig.tsbuildinfo` 被版本控制（I-002）、`@types/react` 与 react 19 不一致（I-003）：不在本任务范围。

## 4. 实现方案

测试用 Vitest 5 + jsdom，只在 `src/utils/tauri.ts` 这一处对后端调用打桩；Recharts 在 jsdom 下不渲染，所以只断言页面文字。Lint 用 ESLint 10，`exhaustive-deps` 设为警告。CI 用三平台矩阵，`fail-fast: false`，权限为只读。详见 [design.md](.viberigor/changes/add-frontend-tests-and-ci/design.md)。实施中两处偏离设计：ESLint 由 9 改为 10；Vitest 由 3 改为 5（Vitest 3 带来 2 个 critical 漏洞，5 支持 Vite 6.4）。

## 5. 测试与验证

详见 [verification.md](.viberigor/changes/add-frontend-tests-and-ci/verification.md)。

- 测试方式：`npm ci`、`npm run lint`、`npm test`、`npm run build`、`cargo check`、`cargo test`，Windows 本机。另做三次变异检查，把条件改反后对应测试失败，恢复后通过。
- 测试结果：lint 0 errors / 1 warning；前端 11 passed；build 通过；`cargo test` 24 passed；`npm audit` 0 个漏洞。
- 回归验证结果：无新增失败；历史遗留为 1 条 lint 警告（`Tools.tsx:280`）和 chunk 超过 500 kB 的构建警告。集成、端到端未运行：项目没有集成测试，未做桌面应用实测。
- CI 报告：Windows、macOS、Ubuntu 三个平台全部通过，见 https://github.com/Jin-sjh/CodeTrail/actions/runs/48016694269

## 6. 影响与风险

- 运行时代码和安装包没有变化；新增的都是开发依赖。
- 风险：首次在 Ubuntu 上跑 CI 可能因系统包清单不全失败（清单来自第三方指南，未对照 Tauri 官方页面）；action 主版本（checkout@v4 等）未核实最新值。
- 回退：每个任务单独提交，`git revert` 对应提交即可；依赖升级单独一次提交。

## 7. 效果展示

无（不改界面行为；仪表盘趋势卡片显示空状态文字）。

## 8. 其他说明

- 请重点看：`ci.yml` 的 Ubuntu 系统包和三平台首次运行结果。
- 第 9 节中“Lint、类型检查和测试命令已在最终提交上运行”只在 Windows 本机做过，其余平台待 CI。

## 9. 提交前自检

- [ ] PR 只包含本任务的改动，无关的修改已拆出或撤回（本分支还含 R1、R6 与前置阶段的提交，见第 2 节）
- [x] 项目的 Lint、类型检查和测试命令已在最终提交上运行，结果写在第 5 节（仅 Windows 本机）
- [x] 验收条件逐条有证据（第 4 条 CI 的 GitHub 运行待验证）
- [x] 需要更新的文档（正式规格、README、CHANGELOG、接口说明等）已随本 PR 更新，或已确认不需要
- [x] 第 6 节已写明影响范围和回退方法
- [x] diff 里没有密钥、凭证、令牌、个人数据或本机路径（对未推送的 diff 检索过，没有发现）
