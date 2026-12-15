# 规则草稿：tauri-backend 目录规则（N5 路径规范化，待用户审阅）

状态：草稿，未写入 `.viberigor/rules/scopes/tauri-backend.md`。按项目规则，改动规则文件前需要用户审阅。

建议补充（每条都由 N5 的一个具体缺陷或设计决定得出）：

1. **写库的显示值与键分开**：凡是写 `project_key` / `path_key` 或授权表的键列，值必须来自 `store::path::canonical(...).key`，不能用显示路径代替。N5 的 2.6 里 `write_grants` 曾把显示路径写进键列，每次重建都会把键改成显示值；测试用“键列等于规范化键”捕获。
2. **按键比较，不按显示路径比较**：授权、对账、过滤、串联查询都比较键。显示路径可能在两次采集之间变化（源文件的写法变了），不能作为判断依据。
3. **管理命令的锁顺序**：读写授权与手动指定的命令经 `with_trace_db`：先取 `swap_lock`，锁内 `recover_swap`，再打开库。恢复必须在锁内，否则并发的重建会被看见半换的库。
4. **版本号**：库结构变化要升版本号（已有规则），N5 的版本 3 到 4 的迁移与降级函数须成对测试（`DOWNGRADE_V4_TO_V3` 用于测试与回退）。
5. **MCP 的只读打开不迁移**：版本不一致返回 `UnsupportedVersion`，不当作“全部未授权”，库文件字节不变（测试 `a_version_3_database_is_refused_without_being_changed`）。
6. **工具的参数原样回传**：`read_session` 的 `source_path` 是工具结果里原样给出的值，比较时用原样，不做规范化（与设计 D7 的偏离，待用户确认）。

依据位置：`src-tauri/src/store/path.rs`、`store/grants.rs`、`store/ingest.rs`（`read_grants_from`、`write_grants_to`、`reconcile_grants_inner`）、`store/access.rs`（`touch_rows`）、`main.rs`（`with_trace_db`）。
