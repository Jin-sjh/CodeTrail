---
modules: [前端测试, ESLint, CI, 依赖管理, src/pages/Dashboard.tsx, src/pages/Tools.tsx]
tags: [vitest, eslint, github-actions, npm-audit, jsdom, recharts, react-hooks, tsbuildinfo]
problem_type: 工具
---

# 经验记录：add-frontend-tests-and-ci

## 现象

引入前端测试和 Lint 的过程中遇到了几类问题：

1. 安装 `@testing-library/jest-dom@latest`（8.x）时与 `vitest@3` 报 peer 依赖冲突（ERESOLVE）。
2. 仪表盘测试首次运行报 9 个未捕获异常 `ResizeObserver is not defined`：Recharts 的 `ResponsiveContainer` 在 jsdom 下需要它。
3. 阶段 5 运行 `npm audit`，发现刚选定的 Vitest 3.2.7 带来 3 条漏洞（`tinypool` 原型污染可致 RCE、`@vitest/mocker` 路径穿越，其中 2 条 critical），只有 Vitest 5 能修复。
4. 安装 ESLint 9.x 时 npm 提示该版本已不受支持。
5. 被版本控制的构建缓存 `tsconfig.tsbuildinfo` 每次 `npm run build` 都会改动，两次提交用 `git add -A` 把它带进去了。
6. 首个 Lint 运行报出的 `react-hooks/exhaustive-deps` 警告（`Tools.tsx:280`）背后是一个很可能真实存在的缺陷：快捷键保存可能写入过期内容（范围外问题 I-001）。
7. 工作流只在 `push` 到 `main` 和 `pull_request` 触发，推送功能分支不会运行 CI，要开 PR 才有结果。

## 根因

1. `@testing-library/jest-dom@8` 把 `vitest@>=5` 声明为可选 peer；与 Vitest 3 不兼容。
2. jsdom 没有实现 `ResizeObserver`，而 Recharts 在挂载时直接使用它。
3. 设计阶段只核对了“Vitest 5 是否兼容 Vite 6”这一点的猜测，没有对选定的版本运行 `npm audit`；实际核对后 Vitest 5.1.2 的 peer 范围包含 `vite ^6.4`。
4. ESLint 9 已进入不再维护阶段，而 typescript-eslint 8.75 与 react-hooks 7.1 的 peer 范围已包含 ESLint 10。
5. 构建缓存文件被提交进了仓库，且 `.gitignore` 没有规则（范围外问题 I-002）。
6. 快捷键的 `useEffect` 依赖没有包含 `handleSaveFile` 读取的 `fileContent`，监听器会保留旧闭包（来自代码阅读，未实际操作验证）。
7. `ci.yml` 的 `on:` 只列了 `push: branches: [main]` 与 `pull_request`。

## 失败的尝试

- 对 `ResizeObserver` 缺失，一开始没有桩，3 个测试失败、9 个异常；不能靠改业务代码规避，应当在测试 setup 里提供空实现。
- 在一个后台进程里启动 vite 后用 `taskkill /IM node.exe` 全部终止：被拒绝，也不安全（会终止所有 node 进程）。改为用一个 node 脚本自己启动 vite、请求、再只终止自己的子进程。
- 本机没有 `gh`，无法查询 action 的最新版本；改用公开的 GitHub API 查看运行结果，action 版本直接用长期有效的主版本，最终 CI 实测通过。

## 有效的方案

- jest-dom 固定 `^6.9.1`；Vitest 用 5.1.2，ESLint 用 10.16.0。
- 在 `src/test/setup.ts` 提供空的 `ResizeObserver`，并手动 `cleanup()`（`globals: false` 时 Testing Library 不会自动清理）。
- 只对 `src/utils/tauri.ts` 这一个模块打桩；图表不渲染，只断言页面文字。
- 每次新增依赖后都运行 `npm audit`；变异检查证明测试有效。
- 恢复 `tsconfig.tsbuildinfo` 并避免 `git add -A`；用 PR 触发 CI。

## 验证证据

- `npm audit`：Vitest 5 后 `found 0 vulnerabilities`。
- 变异检查：会话总数求和、App 页面条件、已发现工具过滤、趋势空状态文案四处改动都使对应测试失败，恢复后通过。
- CI：PR #1 提交 `783f278` 三个平台全部通过（https://github.com/Jin-sjh/CodeTrail/actions/runs/48016694269）。

## 预防

以下几条适用于整个项目，用户已于 2026-12-08 审核通过，已写入 `.viberigor/rules/project.md` 的“验证”一节（第 3 条原本就在 `scopes/frontend.md`，在 project.md 里引用）：

1. 新增或升级依赖后立即运行 `npm audit`，把结果记进验证记录；不要只凭版本号或 peer 范围判断安全。
2. 用具体路径 `git add <文件>`，不用 `git add -A`，直到 `tsconfig.tsbuildinfo` 处理完（I-002）。
3. 前端测试只对 `src/utils/tauri.ts` 打桩，只用桩数据，不读真实用户数据（已写入 `scopes/frontend.md`）。
4. `react-hooks/exhaustive-deps` 的警告要看是否掩盖真实缺陷再决定忽略；`Tools.tsx:280` 的警告已记为 I-001。
5. 需要看 CI 结果时开 PR；功能分支的单纯推送不会触发当前的工作流。
