# 验证记录：MCP Server（N7，add-mcp-server）

任务起点提交：5f50e34（阶段 4 开始前；阶段 1 到 3 的文档提交在 76fb8fb 到 5f50e34，上一个任务 N6 的最后一个代码相关提交在 aed46c5）

## 任务验证

每个任务完成时追加一行。只有这里有通过记录的任务才能在 `tasks.md` 里打勾。

| 任务 | 运行的命令或检查 | 结果 | 备注 |
|---|---|---|---|
| 1.1 | `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets`、`cargo test --manifest-path src-tauri/Cargo.toml`、`npm test` | clippy：主目标 7 个警告、测试目标 23 个（其中 7 个与主目标重复）；`cargo test`：298 通过、0 失败、3 忽略（三个冒烟，需 `CODETRAIL_SMOKE=1`）；`npm test`：4 个测试文件、27 个测试通过 | 与 N6 收尾时一致（298 / 3 / 27 / 7 与 23）。clippy 警告的位置都在 `main.rs`（`map_or`、`sort_by_key`、测试里的 `clone`、`vec!`）和 `security.rs`（`map_or`、测试里的 `clone`、恒真断言）；位置清单存在会话的临时目录里，1.2 拆库后用来对照 |
| 1.2 | `cargo build`；`cargo test`；`cargo clippy --all-targets`；`cargo check`；`npm run tauri build -- --no-bundle`；`npm run lint`、`npm test`、`npm run build` | 两个二进制都产出（`code-trail`、`codetrail-mcp`）；`cargo test` 总数 298 通过、0 失败、3 忽略（库里 259 个、主程序 39 个，一个不少，另有二进制和文档测试 0 个）；clippy 非测试 2（库）加 5（主程序）共 7 个，测试 8 加 15 共 23 个，与基线相同，位置是同一批（`main.rs` 行号前移 4 行）；`cargo check` 通过；`tauri build --no-bundle` 退出码 0，生成 `code-trail.exe`，`codetrail-mcp.exe` 同时产出；lint 通过，27 个前端测试通过，`npm run build` 通过 | 设计里预判的两点都出现了：`recover_swap` 是 `main.rs` 用到的唯一一个私有项，升为 `pub` 后编译通过；同名的库和二进制产生输出文件名冲突警告，给 `[lib]` 加了 `name = "code_trail_lib"`，警告消失。`use` 里的 `trace` 在主程序里没用到，已去掉。未覆盖：Tauri 对第二个二进制的打包行为（目标只有 macOS 的 dmg，本机和 CI 都不做打包），留给用户在 macOS 上验证。纯重构，既有测试即验证，没有新测试 |
| 1.3 | `cargo test … mcp::guard`（先放桩、再实现）；改坏复核；全量 `cargo test`；`cargo clippy --all-targets` | 放桩（`violations` 恒返回空）时 7 个测试里 3 个在断言上失败（`forbidden_store_items_are_reported`、`forbidden_sqlite_use_is_reported`、`the_tree_scan_finds_violations_in_subdirectories`），实现后 7 个全部通过；全量 305 通过（库 266、主程序 39）、0 失败、3 忽略；clippy 非测试 7、测试 23，与基线相同（实现里一处 `map_or(true, …)` 引出的新警告已改用 `is_none_or`） | 改坏复核五次都被抓到：白名单放宽成允许 `grants`（2 个测试失败）、扫描不进子目录（1 个）、`rusqlite` 全放行（1 个）、禁用调用清单清空（1 个）、`src/bin/` 里放一个违规文件（真实树的扫描测试失败）；每次之后文件都与改前一致。第一次改坏因数组长度不对没有编译通过，不算数，换成有效的改坏后重做。白名单覆盖：`grants`、`search`、`schema`、`ingest`、`store::*`、`store as`、`rusqlite::Connection::open`、`open_with_flags`、`execute`、`execute_batch`、`prepare`、`query_row`、`pragma_update`、`include!`；允许 `store::access` 等四项和 `Connection` 类型名 |
