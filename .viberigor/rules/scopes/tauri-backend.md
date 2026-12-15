# Tauri 后端目录规则（`src-tauri/**`）

适用路径：`src-tauri/**`。全局规则见 [project.md](../project.md)。

依据：`src-tauri/src/main.rs`、`src-tauri/Cargo.toml`、`src-tauri/tauri.conf.json`。

## 命令与契约

- 对前端暴露的接口是 `#[tauri::command]` 函数，全部在 `main.rs` 的 `tauri::generate_handler![...]` 里注册。新增命令必须同时注册，漏注册前端调用会在运行时失败。
- 命令返回 `Result<T, String>`，错误信息是面向用户的中文文案（如 `无法读取文件内容: ...`），与现有命令一致。
- 返回给前端的结构体派生 `Serialize, Deserialize`，字段用 `snake_case`，并与前端 `src/types.ts` 的同名类型逐字段对应。改字段时两边在同一个任务里改完，同时读 [前端规则](frontend.md)。
- 接受路径的命令先调用 `security::resolve_in_scope(path, &current_roots(&scope))`（含 `~` 展开、规范化与范围判断），不再各自展开 `~/`；命令体放在不依赖 Tauri 的核心函数里（如 `read_file_core`），测试直接传入临时根目录。
- 凡是替换数据文件的流程（如重建换库的两次改名），先列出相邻步骤之间的每个中断状态，逐个写恢复测试。所有会写库的入口（采集、重建、命令）都先调用 `ingest::recover_swap`：直接 `schema::open` 在库文件不在时会建出空库，备份里的授权随之丢失。新增打开库的入口时，核对这一点。只读的 MCP 服务不恢复，库旁有 `.bak` 时直接报错（失败关闭）。

## 平台与构建

- `open_path` 调用系统的 `open` 命令，这是 macOS 的行为；`tauri.conf.json` 的打包目标只有 `dmg`。改动平台相关行为前先问用户目标平台。
- `src-tauri/src/main.rs.bak` 是被跟踪的历史遗留文件，不修改、不删除，也不要把它当作代码依据。
- `src-tauri/target/`、`src-tauri/gen/` 是构建产物，已被 `.gitignore` 忽略。

## 安全

文件系统相关命令的路径范围与密钥遮蔽约定见 [全局规则的安全一节](../project.md)。允许的根目录来自 `fixed_roots()` 加 `security::AccessScope` 里登记的目录；新增或修改文件命令时必须走 `resolve_in_scope`，改动允许范围前先在设计里写明并经用户确认。

## 库、路径与恢复（N5）

- 写库的键列与显示列分开：`project_key`、`path_key` 与授权表的键列只能来自 `store::path::canonical(...).key`，不能用显示路径代替。N5 的 `write_grants` 曾把显示路径写进键列，每次重建都会改掉键；由“键列等于规范化键”的测试捕获。
- 按键比较，不按显示路径比较：授权、对账、过滤、串联查询都比较键。显示路径会在两次采集之间变化。
- 管理命令的锁顺序：读写授权与手动指定的命令经 `with_trace_db`，先取 `swap_lock`，锁内 `recover_swap`，再打开库。恢复必须在锁内，否则并发的重建会看到半换的库。
- 重建的版本检查放在恢复之后，被拒绝的重建要删除临时库。
- 库结构变化时，迁移（如第 3 版到第 4 版）要有成对的降级函数（测试用），且迁移在一个事务里完成，失败时版本不变。
- MCP 的只读打开不迁移：版本不一致时返回 `UnsupportedVersion`，不当作“全部未授权”，库文件字节不变。
- 工具参数原样回传的值不做规范化比较（如 `read_session` 的 `source_path`，它是工具上一条结果给出的来源路径）。这是 N5 的一个明确偏离，记录在归档的 N5 设计与验证记录里（`.viberigor/changes/archive/2026-12-15-add-path-normalization/`），不要当作新的通用做法。

## 验证

改动后运行 `cargo check --manifest-path src-tauri/Cargo.toml`；涉及命令契约时再用 `npm run tauri dev` 从前端实际触发。后端有 422 个 Rust 测试（`main.rs` 的 `mod tests`、`mod feature_tests`、`mod access_tests`、`mod project_access_tests`，`security.rs` 的 `tests` 与 `mask_tests`，`trace/` 下三个文件各自的 `tests`，`store/` 下各文件的 `tests`，`mcp/` 下协议、工具、白名单的 `tests`，`src-tauri/tests/` 下经真实二进制的 `mcp_pipe.rs`、`mcp_panic.rs`；文件符号链接用例在没有权限的 Windows 上会跳过，独占锁、库被打开时重建、重建时文件被锁的 3 个用例只在 Windows 上编译），改动后也运行 `cargo test --manifest-path src-tauri/Cargo.toml`；`src-tauri` 现在是库（`code_trail_lib`）加两个二进制（桌面应用 `code-trail`、MCP 程序 `codetrail-mcp`），`default-run` 指向桌面应用；改动库的公开模块后两个二进制都要编译通过（`cargo check` 会一起检查）；新增测试只用临时目录或 `src-tauri/tests/fixtures/` 下手写的虚构数据，不读取用户真实数据。例外只有三个经用户同意的冒烟测试：N1+N3 的 `trace::claude_code::tests::smoke_real_sessions`、N2 的 `store::ingest::tests::smoke_ingest_real_sessions` 和 N5b 的 `store::search::tests::smoke_search_real_sessions`（后两个把会话目录采集进临时库，跑完即删；后者在 N6 起还把临时库里的项目全部授权，对比授权层与不带授权的查询耗时，同样只输出数字）。三者都标 `#[ignore]`，设 `CODETRAIL_SMOKE=1` 才读取本机会话目录，只输出数字，不进 CI。新增类似测试要先经用户同意。

存储、索引类改动的真实数据冒烟，除了首次采集和没有变化的再采集，还要测“一个文件变了之后再采集”的耗时，并用 release 构建（`cargo test --release`）计时。数字不对劲时先拆开各步计时，确认瓶颈再改设计。N5b 的第一次冒烟测出变化过的文件每个单元多花约 16 ms，原因是没变的内容被重新写索引，不是阶段 2 以为的逐行删除。

库表结构的某个版本号只要在任何提交里出现过，再改它的结构时就要升版本号，或者让 `schema::open` 识别并修复旧结构；不要以“还没发布”为由原地改。N5b 原地改了第 2 版，中间提交写出的库之后每次采集都会失败，是独立审查发现的。
