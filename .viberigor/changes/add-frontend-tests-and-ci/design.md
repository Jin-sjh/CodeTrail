# Design

## Context

- 前端是 React 19（锁文件 19.2.7）+ TypeScript strict + Vite 6.4.3（`vite.config.ts`）+ Tailwind 3，没有测试、Lint 和 CI。`src/` 下只有 `App.tsx`、`pages/Dashboard.tsx`（约 280 行）、`pages/Tools.tsx`（1181 行）、`components/Sidebar.tsx`、`utils/tauri.ts`（只重导出 `invoke`）、`types.ts`。
- 前端对后端的唯一调用入口是 `src/utils/tauri.ts`，所以测试只需对这一个模块打桩，不用启动 Tauri。
- 后端已有 24 个 Rust 测试，`cargo check`/`cargo test` 在本机通过（`baseline.md`）。仓库无 `.github/`，远端是 `origin`（GitHub）。
- `npm audit` 当前 7 个漏洞：`vite <=6.4.3`（5 条）、`postcss-selector-parser`、`source-map-js`；`npm view` 显示 `vite@6.4.4–6.4.6` 已发布，落在现有 `^6.0.0` 范围内。
- 本机 npm 12 阻止 `esbuild` 的 postinstall 脚本（`allowScripts`），前一阶段构建仍然通过。
- `archive/` 里还没有 `knowledge.md`，没有可引用的历史经验。

## Goals / Non-Goals

**Goals:**
- 前端有可运行的测试、Lint，并能在 CI 里随提交自动执行。
- CI 在 Windows、macOS、Ubuntu 上覆盖前端与 Rust 两侧的检查。
- 漏洞逐条有结论。
- 不改运行时代码和最终安装包。

**Non-Goals:**
- 不测 `Tools.tsx`、不做 Tauri 窗口级端到端测试、不做覆盖率门槛。
- 不扩充 Rust 测试，不处理 chunk 超过 500 kB 的警告。
- 不借 Lint 重构业务代码；不新增 Prettier 等格式化工具。

## Impact Analysis

- **Direct changes**：
  - 新增 `vitest.config.ts`（或并入 `vite.config.ts` 的 `test` 段，见决策 2）、`src/test/setup.ts`、`eslint.config.js`、`src/**/*.test.tsx`、`.github/workflows/ci.yml`。
  - 修改 `package.json`（脚本与 devDependencies）、`package-lock.json`、`tsconfig.json`（把测试的全局类型纳入，见决策 2）。
  - 文档：`.viberigor/rules/project.md`、`workflow/engineering.md`、`rules/scopes/frontend.md`（验证节增加 lint、test）、`artifacts/project/context/baseline.md`，并重新登记哈希。
- **Upstream / downstream and interfaces**：不改 `invoke` 契约、`types.ts`、Rust 命令。测试里桩的返回值使用 `types.ts` 的类型，契约变化会让测试在类型检查处失败，这是有意的。
- **Existing data and state**：不读写用户数据；测试用桩数据。CI 不需要密钥。

## Decisions

1. **测试框架用 Vitest 5**（实施时由 Vitest 3 改为 5）。理由：Vitest 与现有 Vite 同一套配置和转换，不需要额外打包。原方案选 Vitest 3，是担心 Vitest 5 与 Vite 6 不兼容；阶段 5 复查发现 Vitest 3 的 `tinypool`、`@vitest/mocker` 有 3 条漏洞（含 2 条 critical，只有 Vitest 5 能修复），同时核实 Vitest 5.1.2 的 peer 范围为 `vite ^6.4 || ^7 || ^8`，与现有 Vite 6.4.6 兼容，所以改用 5。备选：Jest（需要额外的 TS/ESM 转换配置，与 Vite 重复）。
2. **配置写在独立的 `vitest.config.ts`，环境用 jsdom，`globals: false`**（测试里显式 `import { describe, it, expect }`）。理由：不污染 `vite.config.ts` 的构建配置，也不需要给 `tsconfig` 增加全局类型；`jest-dom` 的匹配器通过 `src/test/setup.ts` 里 `import '@testing-library/jest-dom/vitest'` 引入。`tsconfig.json` 的 `include` 仍是 `src`，测试文件会被 `tsc -b` 检查，因此测试代码也要满足 strict。备选：happy-dom（更快但对 Recharts 的 SVG 与尺寸计算兼容性更差，选 jsdom 以降低误报）。
3. **对 `../utils/tauri` 整个模块打桩**（`vi.mock`），不模拟 Tauri 内部 IPC。理由：规则已规定页面只通过这个模块调用后端，打桩点唯一，也最贴近契约。桩返回值按 `ToolInfo[]`、`ToolStats[]` 类型书写。
4. **Recharts 的 `ResponsiveContainer` 在 jsdom 下没有尺寸**，图表不会渲染。仪表盘测试只断言卡片、总数、趋势空状态文字、工具列表这些 DOM 文本，不断言图表内部。如果 Recharts 在 jsdom 中抛错，就在 setup 里给 `ResizeObserver` 提供最小桩，不修改业务代码。
5. **测试范围**：`Dashboard`（加载中、有数据的汇总、趋势空状态、无工具时）与 `App`（默认显示仪表盘、点侧边栏切换到工具页和设置页占位、`Tools` 在这里整体桩掉）。`Sidebar` 通过 `App` 覆盖，不单独写。理由：这是最小而有价值的保护，`Tools.tsx` 留到被改动时补。
6. **Lint 用 ESLint 10 flat config + typescript-eslint 8 + eslint-plugin-react-hooks**（实施时由 ESLint 9 改为 10）。理由：安装 ESLint 9.x 时 npm 提示该版本已不受支持；typescript-eslint 8.75 与 react-hooks 7.1 的 peer 范围都包含 10，可直接使用。规则取 `recommended`，`react-hooks/exhaustive-deps` 设为 warn。先在现有代码上运行，**错误**才可能需要改代码，改动限于 Lint 报告的缺陷（如未使用变量），逐条记入验证记录；不能一眼判定为安全的，改成 warn 并记入范围外问题，而不是改业务逻辑。备选：Biome（单工具，但与团队常见生态不同，且规则集差异大）。
7. **CI 工作流**：触发 `push` 到 `main` 与 `pull_request`；矩阵 `windows-latest`、`macos-latest`、`ubuntu-latest`；每个平台依次执行 `npm ci`、`npm run lint`、`npm test`、`npm run build`、`cargo check --manifest-path src-tauri/Cargo.toml`、`cargo test --manifest-path src-tauri/Cargo.toml`。Node 版本固定为 24（与本机一致），Rust 用 stable，`Swatinem/rust-cache` 缓存。Ubuntu 增加 Tauri 2 所需的系统包（`libwebkit2gtk-4.1-dev` 等，实施时对照 Tauri 官方前置依赖文档核对）。`fail-fast: false`，让一个平台失败不遮住另外两个。理由：覆盖 R4 的三个平台。Action 版本固定到主版本号并在实施时核对当前可用版本。
8. **`npm ci` 与 esbuild 的 postinstall**：本机 npm 12 阻止脚本，构建仍通过（esbuild 用平台二进制包）。CI 里不批准脚本；如果某平台因此失败，再处理并记录，不预先放宽。
9. **漏洞处理**：先 `npm audit fix`（仅会升级到半兼容范围内，预期 `vite` 到 6.4.6、`postcss` 相关到修复版），之后重新 `npm audit`；仍有剩余的逐条判断。这些依赖都是开发和构建工具，不进入安装包，运行时影响小；`vite` 的开发服务器类漏洞只在 `npm run dev` 时暴露，且监听 `127.0.0.1`。不使用 `--force`（会引入主版本升级）。
10. **阈值假设（沿用提案）**：Lint 警告不让 CI 失败，只有错误失败；CI 不设覆盖率门槛。

## Compatibility

- 应用代码、`invoke` 契约、Tauri 配置不变。
- 依赖只新增 devDependencies；`vite` 的升级限制在 6.x 范围内，升级后用 `npm run build` 与 `npm run dev`（启动到可访问）验证。
- `tsc -b` 现在会检查测试文件；`tsconfig.json` 的 `include` 不变，测试按 strict 编写，必要时用显式类型而不是 `any`。
- `package.json` 的 `build` 脚本不变，新增 `lint`、`test` 两个脚本。

## Regression Scope

- `npm run build`（含类型检查）、`npm run dev` 能启动。
- `cargo check`、`cargo test`（24 passed）。
- 升级依赖后构建输出体积与警告与升级前对比（chunk 警告仍存在属于已知）。
- `.claude/rules` 与受管文件哈希（`manifest.mjs verify`）。

## Rollback

- 全部在一个分支上的若干次提交内，没有数据或外部系统改动；回退用 `git revert` 对应提交即可。依赖升级单独一次提交，出问题可只回退它。CI 工作流在推送前不会运行。

## Risks / Trade-offs

- [Recharts 在 jsdom 下不渲染或抛错] → 只断言 DOM 文本，必要时桩 `ResizeObserver`；不改业务代码。
- [首个 Lint 运行报出大量历史问题] → 先看数量；能安全修的修，其余降级为 warn 并记入范围外问题，不借机重构。
- [Ubuntu 上缺系统库导致 `cargo check` 失败] → 依 Tauri 官方前置依赖列表安装；首次在 GitHub 的运行结果由你推送后确认。
- [npm 12 阻止 postinstall，CI 中 esbuild 行为不同] → 见决策 8，失败再处理。
- [测试工具链的依赖出现新漏洞] → 开发依赖随 `npm audit` 复查；阶段 5 已因此把 Vitest 3 升到 5。
- [本机无法运行 GitHub Actions] → 本地做 YAML 语法校验并逐条在本机运行同样的命令，Windows 以外平台的真实结果标为“未验证”。

## Open Questions

- Ubuntu 需要安装的系统包清单的最终写法，在实施时对照 Tauri 官方文档确定，不影响任务拆分。
