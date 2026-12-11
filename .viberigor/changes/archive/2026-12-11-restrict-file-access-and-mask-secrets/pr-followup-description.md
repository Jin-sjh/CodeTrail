标题：fix: 修复 Windows 上 tauri dev 启动失败（I-004），补入 R3 收尾文档与产品需求 v2

## 1. 需求文档与关联任务

- 接续 #3：#3 合并时分支停在 `37a0ad3`，此后推到 `feat/r3-file-access-scope` 的提交没有进入 main，由本 PR 补入。
- I-004：Windows 上 `npm run tauri dev` 启动失败（记录在 `.viberigor/issues.md`）。
- R3 收尾：经验沉淀与归档目录 `.viberigor/changes/archive/2026-12-11-restrict-file-access-and-mask-secrets/`。
- 产品需求 v2（个人 AI 数据基础设施 MVP）：只新增需求文档，尚未进入工程流程。

## 2. 功能描述

- 修复后，在 Windows 上运行 `npm run tauri dev` 能正常打开应用窗口。之前 Vite 会报 `EBUSY` 退出。
- 其余是 R3 的流程文档：经验记录、需求目录归档、执行记录、4 条写进项目规则的预防经验。这些文件不影响应用的行为。

## 3. 修改范围

| 文件 | 改动 |
|---|---|
| `vite.config.ts` | `server.watch.ignored: ['**/src-tauri/**']`（唯一的代码改动） |
| `.viberigor/rules/project.md`、`.viberigor/manifest.json` | 新增 4 条预防规则，重新登记规则文件的哈希 |
| `.viberigor/changes/…` → `.viberigor/changes/archive/2026-12-11-…/` | R3 需求目录整体移入归档，新增 `knowledge.md` 与本描述 |
| `.viberigor/issues.md` | I-002 至 I-005 标为暂缓；I-004 标为已修复 |
| `.viberigor/artifacts/project/requirements/product-requirements-v2.md` | 新增产品需求 v2（不影响代码） |
| `.viberigor/state/workflow-state.md`、`.viberigor/artifacts/project/context/baseline.md` | 执行记录与基线：关闭执行段 6，新增执行段 7（I-004），更正 #3 的合并状态 |

## 4. 实现方案

Vite 默认监听整个项目根目录，其中也包括 `src-tauri/target`。Windows 上，cargo 编译时会锁定生成的 `code_trail.dll`，Vite 一扫到这个文件就报 `EBUSY` 并退出，`tauri dev` 也随之失败。修复方法是在 `server.watch.ignored` 里忽略 `**/src-tauri/**`，写法同 [Tauri 官方 Vite 指南](https://v2.tauri.app/start/frontend/vite/)。

Rust 代码的变更由 `tauri dev` 自己负责重新编译，不依赖 Vite 的监听，所以忽略这个目录不影响前端热更新，也不影响 Rust 的重新编译。

## 5. 测试与验证

- Windows 本机，提交 `cea4e9a`：
  - `npm run lint`：0 个问题。
  - `npm test`：19 passed。
  - `npm run build`：通过。
- 实际启动：运行 `npm run tauri dev`，Vite 就绪、cargo 编译完成后进入 `Running target\debug\code-trail.exe`。`tasklist` 能看到 `code-trail.exe` 在运行，几分钟内没有 `EBUSY`，也没有 panic。修复前同一命令会报 `EBUSY` 退出。
- 本 PR 没有改 Rust 代码，`cargo test` 结果与 #3 相同（76 passed）。
- 本问题是开发服务器配置，没有自动化回归测试。
- CI：待本 PR 触发后补充。

## 6. 影响与风险

- 影响范围：只影响开发模式下的文件监听，打包构建不读取 `server.watch`。
- 风险：如果以后有前端代码从 `src-tauri/` 里导入文件，修改这些文件将不会触发热更新。目前没有这种导入。
- 回退：还原 `vite.config.ts` 里的这 5 行即可。

## 7. 效果展示

不涉及界面变化。

## 8. 其他说明

- cargo 编译时会报 `output filename collision ... code_trail.pdb` 警告，原因是库和可执行程序同名，与本问题无关，本 PR 不处理。
- 每次运行 `tauri dev` 都会改写 `src-tauri/Cargo.toml` 的换行符，内容不变，已还原，没有提交。
- R3 的桌面窗口手动验证还没有做。现在可以用 `npm run tauri dev` 在 Windows 上进行。

## 9. 提交前自检

- [x] PR 只包含 I-004 修复、R3 的收尾文档和产品需求 v2 文档，没有其他改动
- [x] Lint、测试、构建已在 `cea4e9a` 上运行，结果写在第 5 节；此后的提交只改文档
- [x] 第 6 节已写明影响范围和回退方法
- [x] diff 里没有密钥、凭证、令牌、个人数据或本机路径

🤖 Generated with [Claude Code](https://claude.com/claude-code)
