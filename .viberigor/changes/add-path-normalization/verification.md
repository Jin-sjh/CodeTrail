# Verification

## 任务验证

| 任务 | 状态 | 证据 |
|---|---|---|
| 1.1 `store::path` 的规则与测试 | 完成 | `cargo test … store::path`：18 通过；先红后绿（实现前 18 个全部失败）；改坏复核：去掉盘符大写、去掉小写折叠、去掉 `..` 弹出，各自让对应测试失败，恢复后与改前逐字节相同 |
| 1.2 CP1 复核 | 完成 | 见下 |
| 2.1 新库的结构（版本 4） | 完成 | `cargo test … store::schema::v4_tests`：7 通过；改坏复核：去掉 `idx_sessions_project_key`（2 个测试失败）、视图忽略手动指定（1 个失败）；全量库 394 通过 |

### 2.1 的实现注意

- 结构在 `SCHEMA_V4` 里用 `ALTER TABLE ADD COLUMN` 加列，新库与迁移出的库走同一段 SQL，结构相同（已由既有的“迁移出的库与新建的库结构相同”测试覆盖）。
- `project_access` 在 `SCHEMA_V4` 里重建为按键（`project_key`）主键。**2.1 的迁移只做结构，`project_key` 暂时等于原始的 `project_path`**；按规范化重算键与合并授权在任务 2.2。在 2.2 完成之前，库不能用于发布。
- 为让现有代码路径继续工作，所有直接插入 `project_access` 的地方改为同时写 `project_key` 与 `project_path`（值相同，占位）；2.4 起授权逻辑改为按键。
- 内容快照只比较原有列（`project_key`、`path_key` 不计入），否则迁移前后的内容比较会因新增列而失败；内容是否改变仍由原有列判断。
- 降级：`DOWNGRADE_V4_TO_V3`，测试 `downgrade_v4_to_v3_removes_the_new_structure` 覆盖。
- 测试辅助 `downgrade_to_v1` 和若干直接降级的测试先执行 `DOWNGRADE_V4_TO_V3`，再执行原来的降级。

### 1.1 的实现注意

- clippy 初版在 `path.rs` 报两处 `stripping a prefix manually`，改为 `strip_prefix` 后清零（非测试 7 / 23 与基线相同）。

### CP1 复核

- 全量 `cargo test --manifest-path src-tauri/Cargo.toml`：库 387 通过 / 3 忽略（基线 369，新增 18），主程序 39，`mcp_panic` 2，`mcp_pipe` 12，0 失败。
- `npm test`：27 通过（与基线一致）。
- clippy（统计方式与 N7 相同：排除汇总行）：非测试目标 7 条、全部目标 23 条，与 N7 基线 7 / 23 相同。

## 规则的已知限制（CP1 确认范围）

- 符号链接不解析：指向同一目录的两个路径是两个项目。
- 键的大小写折叠按路径形式（盘符或 UNC），不按平台：Unix 上以 `C:` 开头的路径也会被折叠（不常见，记录在案）。
- 相对路径保持相对，不与绝对路径合并；`.` 与纯相对路径被解析为空时得到“没有路径”。
- 规则只看字符串，不访问文件系统，所以已删除的路径与存在的路径得到同样的结果。
