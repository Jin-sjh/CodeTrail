# Tasks

检查点（L3）：CP1 = 1.x（规范化规则），CP2 = 2.x（库版本 4、键与迁移），CP3 = 3.x（手动指定、串联查询、MCP 参数）。每个检查点完成后停下，等用户确认再继续，并各留一个提交作为恢复点。

通用约定（沿用 N7）：
- Rust 测试命令都带 `--manifest-path src-tauri/Cargo.toml`，下面简写为 `cargo test …`。
- 库建在 `std::env::temp_dir()` 下的唯一子目录（沿用 `TempDir`），测试结束删除；数据是虚构的，不读用户真实数据。
- 每个改变行为的任务先写会失败的测试，再实现；实现前就通过的测试做改坏复核，恢复后与改前逐字节比较。
- 授权边界的测试，每条“看不到”都配一条“授权后看得到”的对照。
- 每个任务结束跑一次全量 `cargo test …`，结果记进 `verification.md`，任务打勾，单独提交。
- 含反斜杠的字面量只用编辑工具写；多处文档改动用带“恰好匹配一次”断言的脚本。

## 1. 规范化规则（CP1）

- [x] 1.1 `store::path` 的规则与测试
  - Files: `src-tauri/src/store/path.rs`（新）、`src-tauri/src/store/mod.rs`（`pub(crate) mod path;`）
  - Steps:
    - 先写失败的测试：去首尾空白；空串与只含空白得到 `None`；`\` 统一；合并连续分隔符；去 `.` 段；`..` 词法解析且不跨盘符或根；尾部分隔符去掉（`/`、`C:/` 保留）；盘符大写；相对路径保持相对；UNC `\\server\share\x` 得到 `//server/share/x`；`key` 对盘符路径和 UNC 路径全小写，其他路径与 `display` 相同；`c:/work/demo` 与 `C:\Work\Demo\` 得到同一个键。
    - 再实现。规则不访问文件系统、不读当前目录（测试在不同当前目录下运行结果相同）。
  - Verify: `cargo test … store::path`；改坏复核：去掉盘符大写、去掉小写折叠、把 `..` 改为不处理各一次，对应测试失败；全量 `cargo test …`。
  - Depends on: 无

- [x] 1.2 CP1 复核
  - Files: `.viberigor/changes/add-path-normalization/verification.md`（按模板新建）
  - Steps: 记录 1.1 的测试数和全量测试结果；列出规则的已知限制（符号链接不合并、Unix 上的 `C:` 目录被折叠、相对路径不与绝对路径合并）。
  - Verify: 全量 `cargo test …` 通过数等于基线加 1.1 新增的测试数。
  - Depends on: 1.1

## 2. 库版本 4：键、迁移与授权（CP2）

- [x] 2.1 新库的结构
  - Files: `src-tauri/src/store/schema.rs`（`DB_VERSION = 4`，`SCHEMA_V4`，视图 `session_projects`，表 `session_project_assignments`）
  - Steps:
    - 先写失败的测试：新建的库版本为 4；`sessions.project_key`、`file_touches.path_key`、`project_access.project_key/project_path` 存在；`session_projects` 视图存在；`session_project_assignments` 的主键正确。
    - 实现：新库一次建到 4。
  - Verify: `cargo test … store::schema`；改坏复核：去掉一个索引，对应测试失败。
  - Depends on: 1.2

- [x] 2.2 版本 3 到 4 的迁移（设计 D3）
  - Files: `src-tauri/src/store/schema.rs`（`migrate_v3_to_v4`）
  - Steps:
    - 先写失败的测试（夹具用 `SCHEMA_V3` 手写建库）：
      - 两个写法不同的项目路径（`C:\Work\Demo`、`c:/work/demo`）合并为一个键，授权取并集；
      - 无项目路径的会话键为空；
      - 迁移中途失败（用钩子在改写后、写版本前返回错误）库仍是版本 3、内容不变；
      - 迁移后再次打开不再迁移（版本复查）；
      - 两个连接同时打开旧库只迁移一次。
    - 实现：映射在事务外算；事务里加列、更新、合并授权、建视图、写版本 4；不做文件备份。
  - Verify: `cargo test … store::schema`；改坏复核：去掉授权合并（只保留第一行）、把映射挪进事务后让它读不到的情况，对应测试失败；全量 `cargo test …`。
  - Depends on: 2.1

- [x] 2.3 写入时规范化（设计 D8）
  - Files: `src-tauri/src/store/ingest.rs`（`write_session` 约 557 行，文件触达写入约 627 行）
  - Steps:
    - 先写失败的测试：两个来源的会话项目路径写法不同，入库后 `project_key` 相同，`project_path` 是规范形式；文件触达的两种写法 `path_key` 相同；增量采集的重复会话按键去重。
    - 实现：写入前 `canonical`。
  - Verify: `cargo test … store::ingest`；改坏复核：去掉规范化调用，对应测试失败；全量 `cargo test …`。
  - Depends on: 2.2

- [x] 2.4 授权按键（设计 D6，`grants.rs`）
  - Files: `src-tauri/src/store/grants.rs`
  - Steps:
    - 先写失败的测试：
      - 手动指定到无会话的项目后可以授权（检查经视图，不只查 `sessions`）；
      - 用另一种写法撤销授权（`c:\foo` 撤销 `C:/foo`）立即生效；
      - 列出项目按键连接，两种写法只出现一行；
      - 设置、撤销、列出都先规范化。
    - 实现。
  - Verify: `cargo test … store::grants`；改坏复核：撤销改回原值比较，对应测试失败；全量 `cargo test …`。
  - Depends on: 2.3

- [x] 2.5 检索与读取的授权条件改键（设计 D6，`search.rs`、`access.rs`）
  - Files: `src-tauri/src/store/search.rs`（`AUTHORIZED_ONLY` 约 171 行，`project_path` 过滤约 308 行，`file_path` 过滤约 326 行，冒烟测试约 987 行）、`src-tauri/src/store/access.rs`
  - Steps:
    - 先写失败的测试：授权后经任一写法都能看到；未授权的（经任一写法）都看不到；`search`、`list`、`read_turns`、`read_session`、`file_history` 的结果一致；`file_path` 过滤按键。
    - 实现：`AUTHORIZED_ONLY` 改为经视图按键；过滤改键；冒烟测试的授权改为经 `grants` 按键。
  - Verify: `cargo test … store::search store::access`；改坏复核：把 `AUTHORIZED_ONLY` 改回原值，对应测试失败（授权后的写法变体看不到）；全量 `cargo test …`。
  - Depends on: 2.4

- [x] 2.6 重建的复制与对账按键（设计 D6，`ingest.rs`）
  - Files: `src-tauri/src/store/ingest.rs`（约 178–203 行的对账，授权复制）
  - Steps:
    - 先写失败的测试：重建前后授权集合（按键）相同；显示路径在重建时变化（源文件被删或符号链接变化等，用虚构数据模拟“显示值不同、键相同”）不导致授权被删；对账只用键。
    - 实现：对账与复制只比较键。
  - Verify: `cargo test … store::ingest`；改坏复核：对账改回显示值比较，对应测试失败；全量 `cargo test …`。
  - Depends on: 2.5

- [ ] 2.7 CP2 复核
  - Files: `.viberigor/changes/add-path-normalization/verification.md`
  - Steps: 记录 2.1–2.6 的测试数与全量结果；迁移夹具库前后对照（版本、授权数、会话数、动作数不变，路径规范化）；`clippy` 警告数与基线比较。
  - Verify: 全量 `cargo test …` 通过；clippy 不新增警告。
  - Depends on: 2.6

## 3. 手动指定、串联查询、MCP 参数（CP3）

- [ ] 3.1 手动指定（设计 D4）
  - Files: `src-tauri/src/store/grants.rs` 或新的 `store/assign.rs`、`src-tauri/src/store/schema.rs`（视图已在 2.1）
  - Steps:
    - 先写失败的测试：指定后 `session_projects` 视图按指定的键；`sessions.project_path` 不变；清除后回到解析器的值；没有解析器值的会话清除后回到未归属；目标为空返回错误且不留记录；重新采集不覆盖指定。
    - 实现：指定与清除的存储函数。
  - Verify: `cargo test …`（对应模块）；改坏复核：让视图忽略指定，对应测试失败；全量 `cargo test …`。
  - Depends on: 2.7

- [ ] 3.2 指定命令与重建互斥（设计 D4、D6）
  - Files: `src-tauri/src/main.rs`（新命令 `assign_session_project` 及其核心函数）、`src-tauri/src/store/ingest.rs`（重建复制指定表）
  - Steps:
    - 先写失败的测试：命令先 `recover_swap` 再取 `swap_lock`；重建期间写入的指定不丢失（用钩子在换库前后断言锁被持有，沿用 N6 的 `try_lock` 做法）；重建后指定保留，键按新规则算。
    - 实现。
  - Verify: `cargo test …`；改坏复核：去掉取锁，对应测试失败；全量 `cargo test …`。
  - Depends on: 3.1

- [ ] 3.3 三种串联查询（设计 D5）
  - Files: `src-tauri/src/store/access.rs`
  - Steps:
    - 先写失败的测试：
      - `project_sessions` 跨来源按开始时间从新到旧；
      - `file_trail` 跨来源，同一文件两种写法得到同一批，且不含未授权项目的记录（计数也不含）；
      - `project_activity_between` 只含时间范围内的动作；
      - 三者对未授权项目的查询结果为空，并且与“授权后看得到”成对照。
    - 实现。`file_history` 内部改为调用 `file_trail` 并限定项目键。
  - Verify: `cargo test … store::access`；改坏复核：让 `file_trail` 不过滤授权，对应测试失败；全量 `cargo test …`。
  - Depends on: 3.2

- [ ] 3.4 MCP 参数规范化与版本 3 的只读打开（设计 D7）
  - Files: `src-tauri/src/store/access.rs`（`open_readonly` 对版本 3 返回 `UnsupportedVersion`）、`src-tauri/src/mcp/tools.rs`（参数经 `access`，代码基本不变）
  - Steps:
    - 先写失败的测试：版本 3 的库经 MCP 只读打开返回 `UnsupportedVersion`，不迁移、库文件不变；`project_activity`、`file_history`（项目与文件）、`read_session`（`source_path`）、`search` 的项目过滤对两种写法返回同一批；错误信息与此前相同，不含路径。
    - 实现。
  - Verify: `cargo test … mcp`、`cargo test --test mcp_pipe`；改坏复核：让参数不规范化，对应测试失败；全量 `cargo test …`。
  - Depends on: 3.3

- [ ] 3.5 CP3 复核与文档
  - Files: `docs/mcp-setup.md`（`file_history` 路径说明）、`.viberigor/artifacts/project/architecture/architecture.md`、`domain-model.md`、`.viberigor/rules/scopes/tauri-backend.md`（草稿，不直接改，留给阶段 6 的用户审阅）、`.viberigor/changes/add-path-normalization/verification.md`
  - Steps: 更新文档；全量 `cargo test …`、`cargo clippy --all-targets …`、`npm run lint`、`npm test`、`npm run build`；真实会话冒烟（`CODETRAIL_SMOKE=1`，需用户同意，只输出数字）单独请示；独立安全审查（阶段 5）准备审查范围。
  - Verify: 全部命令结果写进 `verification.md`；与提案验收条件逐条对照。
  - Depends on: 3.4
