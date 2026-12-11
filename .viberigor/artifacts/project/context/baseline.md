# 测试基线

记录日期：2026-12-05　基于提交：3e823df（运行检查时的 HEAD，工作区干净）　环境：Windows 11 Pro 10.0.26300，Git Bash 环境，Node v24.21.0，npm 12.2.3，Rust/Cargo 未安装

## 检查结果

项目没有的检查写“不适用”，有但没能运行的写明原因。

| 类别 | 命令 | 结果 | 备注 |
|---|---|---|---|
| 依赖安装 | `npm install` | 通过（exit 0），新增 189 个包，`package-lock.json` 未变化 | 输出 8 个 npm audit 漏洞（2 moderate、5 high、1 critical），未处理，见下 |
| 构建 | `npm run build`（即 `tsc -b && vite build`） | 通过（exit 0），`vite build` 用时 4.89 秒，产出 `dist/` | 有一条 chunk 超过 500 kB 的警告（`index-*.js` 675.67 kB，gzip 188.73 kB）。这是警告，不是失败 |
| 类型检查 | `tsc -b`（包含在构建中） | 通过（随构建一起执行，无报错） | 没有单独运行 `tsc --noEmit`，结论以构建输出为准 |
| Rust 检查 | `cargo check --manifest-path src-tauri/Cargo.toml` | 通过（exit 0），用时 3 分 52 秒 | 有 2 条 manifest 警告：`chrono`、`home` 为未使用的依赖（`Cargo.toml:22`、`:24`）。它们不影响编译，清理需要单独的任务。之前的失败原因是本机缺 MSVC 链接器，现已解决 |
| Rust 单元测试 | `cargo test --manifest-path src-tauri/Cargo.toml` | 通过（exit 0）：141 passed，0 failed，1 ignored（2026-12-11） | 2026-12-11 N1+N3 新增 65 个：`trace/model.rs` 6 个、`trace/time.rs` 6 个、`trace/claude_code.rs` 53 个；另有 1 个读本机真实会话的冒烟测试 `smoke_real_sessions` 默认跳过（`#[ignore]`，设 `CODETRAIL_SMOKE=1` 才运行，只输出数字，不进 CI），计入 ignored。此前的 76 个：原有 15 个 `#[test]` 加 2026-12-08 新增的 9 个特征测试（`feature_tests`）；R3 新增 52 个：`security.rs` 的路径范围与登记 21 个、密钥遮蔽 18 个、审查修复回归 5 个，`main.rs` 的 `access_tests` 8 个。本机 Windows 没有符号链接权限，3 个文件符号链接用例走“跳过”分支（计入 passed） |
| Lint | `npm run lint`（ESLint 10） | 通过（exit 0）：0 errors，0 warnings | 2026-12-08 引入（R7）。原有的 1 条警告（`Tools.tsx` 快捷键 `useEffect` 缺少依赖 `handleSaveFile`）背后是缺陷 I-001，已在同日修复，警告随之消失 |
| 前端单元测试 | `npm test`（Vitest 5） | 通过：3 个文件，19 passed（2026-12-10） | 2026-12-08 引入（R7）：`Dashboard.test.tsx` 7 个、`App.test.tsx` 4 个；`Tools.test.tsx` 8 个（I-001 时 3 个，R3 改为保存二次确认并新增密钥遮蔽用例）。只用桩数据 |
| 集成测试 | 无 | 不适用 | — |
| 端到端测试 | 无 | 不适用 | 人工验证用 `npm run tauri dev`；2026-12-11 修复 I-004 后在 Windows 本机能启动窗口（此前 Vite 监听 `src-tauri/target` 报 `EBUSY` 退出） |
| CI | `.github/workflows/ci.yml` | 通过：PR #5（N1+N3）的提交 123307c 与合并后 main 的 c27016b 三平台全部 success（运行 48785287855、48785311719，2026-12-11）；此前 PR #3（R3）合并后 main 的合并提交 087837a 三平台全部 success（运行 48679338841）；合并前 PR 上也全部 success（提交 37a0ad3，运行 https://github.com/Jin-sjh/CodeTrail/actions/runs/48679011623）；此前 PR #1 上也通过（提交 783f278） | Windows、macOS、Ubuntu 三平台，各跑 `npm ci`、lint、test、build、`cargo check`、`cargo test`。本机（Windows）按同样顺序跑过，全部通过。action 主版本与 Ubuntu 系统包清单未对照官方源核实 |
| 桌面应用运行 | `npm run tauri dev` / `npm run tauri build` | 未运行 | 依赖 Rust 工具链。Tauri 运行时依赖在前端构建之后才能验证 |

### 依赖安全（静态检查，未修复）

最初记录 8 个漏洞；2026-12-08 删除未使用依赖后为 7 个。同日 R7 任务 1.1 运行 `npm audit fix`（不加 `--force`），`vite` 升到 6.4.6、`postcss` 到 8.5.34、`source-map-js` 到 1.3.0，复查为 `found 0 vulnerabilities`。之后引入 Vitest 3 时 `npm audit` 又报出 3 条（`tinypool`、`@vitest/mocker`，其中 2 条 critical，仅修复版为 Vitest 5），阶段 5 审查中升级到 Vitest 5.1.2（支持 Vite ^6.4），复查为 0 个漏洞。

另外，`esbuild@0.25.12` 的 postinstall 脚本被 npm 阻止（"install-scripts blocked"）。构建仍然通过，但说明依赖安装时有脚本被跳过，后续如果 esbuild 行为异常需要检查这一点。

## 已知失败

以后的运行里再出现这些失败，属于历史遗留，不算新增。

| 用例或检查 | 现象 | 原因（已知的话） | 处理计划 |
|---|---|---|---|
| 无 | — | — | — |

目前没有任何已知的失败用例。Rust 检查和测试都已在本机通过。

## 覆盖缺口

1. **Rust 后端**：`trace/` 模块（Trace 模型与 Claude Code 解析）只被测试调用，由 fixture 与冒烟运行覆盖，尚未接入任何命令。`main.rs` 的 13 个命令中，SQLite 查询（`get_stats`、`get_activity_logs`、`get_cursor_conversation_detail`）、项目扫描（`scan_project_data`）、文件读写在 R3 后有范围检查、遮蔽与登记的测试（经核心函数，带 `State` 的命令外壳本身没有测试）；SQLite 查询与项目扫描仍几乎没有覆盖。现有的 15 个 `#[test]` 多数只检查结构体字段或本地 `Vec` 操作。
2. **前端**：仪表盘、应用壳和 `Tools.tsx` 的文件保存与密钥遮蔽有测试（19 个）；`Tools.tsx`（1200 行左右）的目录浏览、日志、对话详情流程仍没有测试。仪表盘的模拟趋势已在 R1 删除。
3. **前后端契约**：`src/types.ts` 与 Rust 结构体的字段一致性是人工核对的（见 `architecture.md`），没有自动检查。
4. **工具显示名**：`Cursor`、`CodeBuddy`、`Claude Code` 这三个字符串在前后端多处硬编码，没有测试保证它们一致。
5. **路径拼写**：`memery` 与 `memory` 的不一致（见 `overview.md` 未验证事项 5）没有测试覆盖。

### 特征测试的决定

按规则，特征测试要先在现有代码上确认通过，再作为基线。本次做法如下（2026-12-08）：

- 在 `src-tauri/src/main.rs` 末尾新增 `#[cfg(test)] mod feature_tests`，共 9 个测试，没有修改任何业务代码。
- 测试只用临时目录（`std::env::temp_dir()` 下的 `codetrail-feature-*`）作为输入，不读取用户真实的 `~/.cursor`、`~/.codebuddy`、`~/.claude`。测试结束后删除临时目录。
- 覆盖的行为：
  - `scan_project_for_tool`：无标记的目录返回 None；Cursor、CodeBuddy、Claude Code 三类项目的条目分类（`item_type`）与预览行数。
  - `save_file_content` 与 `read_file_content` 的 UTF-8 往返。
  - `read_file_content` 对超过 10MB 文件的拒绝，以及对不存在文件的错误信息。
  - `list_dir_contents` 的文件与目录列表；对不存在路径返回空列表（现状特征，错误被忽略，不代表推荐的设计）。
- 运行结果：`cargo test --manifest-path src-tauri/Cargo.toml` exit 0，24 passed（原 15 个 + 新增 9 个）。

仍未覆盖的部分：SQLite 查询（`get_stats`、`get_activity_logs`、`get_cursor_conversation_detail`）读取的是 `$HOME` 下的固定路径，没有可注入的路径参数，要测试需要先把路径改成可注入，这属于业务代码改动，不在阶段 3 范围内。前端测试框架未引入，因为会新增依赖，需要用户同意。
