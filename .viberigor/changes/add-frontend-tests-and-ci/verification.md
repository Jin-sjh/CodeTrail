# 验证记录：add-frontend-tests-and-ci

任务起点提交：cf321c0

## 任务验证

每个任务完成时追加一行。只有这里有通过记录的任务才能在 `tasks.md` 里打勾。

| 任务 | 运行的命令或检查 | 结果 | 备注 |
|---|---|---|---|
| 1.1 | `npm audit`（升级前）→ `npm audit fix`（不加 `--force`）→ `npm audit`；`npm run build`；启动 vite 并请求 `http://127.0.0.1:1420/` | 升级前 7 条（vite、postcss、source-map-js、postcss-selector-parser、browserslist、nanoid、baseline-browser-mapping，2 moderate / 5 high）；`audit fix` 后 `found 0 vulnerabilities`；build exit 0；dev 返回 HTTP 200 | vite 升到 6.4.6、postcss 到 8.5.34、source-map-js 到 1.3.0，均在原半兼容范围内；无剩余漏洞，没有需要“接受”的条目 |
| 2.1 | `npm install -D vitest@^3 jsdom @testing-library/*`；临时冒烟测试 `npm test`；`npm run build` | 冒烟测试 1 passed（Vitest 3.2.7，jest-dom 匹配器可用）；build exit 0；之后已删除冒烟测试 | `@testing-library/jest-dom@8` 要求 Vitest 5（peer 冲突，ERESOLVE），改用 `^6.9.1`；jsdom 为 ^31.0.1 |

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

本任务记下的范围外问题：无
