# Tasks

检查点（L3）：CP1 = 1.x，CP2 = 2.x，CP3 = 3.x。每个检查点完成后停下，等用户确认再继续，并各留一个提交作为恢复点。

通用约定：
- Rust 测试命令都带 `--manifest-path src-tauri/Cargo.toml`，下面简写为 `cargo test …`。
- 库一律建在 `std::env::temp_dir()` 下的唯一子目录里（沿用 `ingest.rs` 测试里的 `TempDir`），测试结束删除；会话数据是测试运行时写出的虚构 JSONL（沿用 N5b 的测试辅助），不用真实数据。
- 每个改变行为的任务都先写会失败的测试（先放桩，让它在断言上失败），再实现。实现前就通过的测试，做改坏复核：把对应判断改成恒真或恒假，确认测试失败，再恢复，记进 `verification.md`。
- 授权边界的测试，每条“看不到”都配一条“授权后看得到”的对照（同一查询、同一数据，只差授权）。
- 每个任务结束跑一次全量 `cargo test …`，结果记进 `verification.md`，任务打勾，单独提交。
- 含反斜杠的字面量只用编辑工具写；多处文档改动用带“恰好匹配一次”断言的脚本（项目规则）。
- 新增的 `access.rs`、`grants.rs` 在 N7、命令接入前加 `#![cfg_attr(not(test), allow(dead_code))]`（接入后移除），保证 clippy 不新增警告。

## 1. 第 3 版、授权读写（CP1）

- [ ] 1.1 记录回归起点
  - Files: `.viberigor/changes/add-project-access-control/verification.md`（按模板新建）
  - Steps: 改动前运行 `cargo clippy …`、`cargo test …`、`npm test`，把警告数和测试数记进 `verification.md`。
  - Verify: 有三项基线数字，与 N5b 收尾时一致（243 通过 / 3 忽略、27 个前端测试、clippy 警告位置同基线），不一致时写明原因。
  - No test needed: 只记录基线。
  - Depends on: 无

- [ ] 1.2 第 3 版的新库与降级
  - Files: `src-tauri/src/store/schema.rs`、`src-tauri/src/store/ingest.rs`（测试辅助）
  - Steps:
    - 先写会失败的测试，再改代码。
    - `DB_VERSION = 3`；新增 `SCHEMA_V3`（design D1 的建表语句，此后不再改动）和 `DOWNGRADE_V3_TO_V2`；新库依次执行 `SCHEMA_V1`、`SCHEMA_V2`、`SCHEMA_V3`，一个事务，版本写 3。
    - 第 1、2 版的库暂时仍走原有分支后返回“库升级失败”，由 1.3 接上。
    - 测试辅助 `downgrade_to_v1(conn)`：按顺序执行 V3→V2、V2→V1 两段；替换所有直接用 `DOWNGRADE_V2_TO_V1` 造第 1 版库的测试。写死版本 2 的断言改用 `DB_VERSION`。
  - Verify: `cargo test … store::schema` 覆盖：新库 `user_version` 是 3，`project_access` 存在且为空，表约束拒绝空串和 NULL；`DOWNGRADE_V3_TO_V2` 之后 `sqlite_master` 与只执行 V1、V2 的库完全相同；两段降级之后与只执行 `SCHEMA_V1` 的库相同；版本为 `DB_VERSION + 1` 的库仍被拒绝；全量 `cargo test …` 通过。
  - Depends on: 1.1

- [ ] 1.3 迁移链、立即事务、并发打开
  - Files: `src-tauri/src/store/schema.rs`
  - Steps:
    - 先写会失败的测试：把降级辅助造出的第 1 版、第 2 版库（含会话、检索单元和索引）作为输入。
    - `migrate_v2_to_v3`：一个立即事务里执行 `SCHEMA_V3` 并写版本 3，失败回滚返回 `MigrationFailed`（带数据库报出的对象名）；`open` 对第 1 版先 `migrate_v1_to_v2` 再 `migrate_v2_to_v3`，对第 2 版（含 `repair_interim_v2`）后接 `migrate_v2_to_v3`。
    - `migrate_v1_to_v2`、`repair_interim_v2` 也改用立即事务，并在事务里重新读版本号，已不是起点版本就直接成功返回。
  - Verify: `cargo test … store::schema` 覆盖：第 2 版库迁移后内容表、检索单元、索引数据不变且所有项目未授权，结构与新库相同；第 1 版库一路迁到第 3 版；迁移中途出错（在 `project_access` 预先建一张同名表）时库停在第 2 版、内容不变，错误信息含该表名；两个线程同时打开同一个旧库都成功、迁移只发生一次；N5b 的迁移、修复、回滚测试不变；全量通过。
  - Depends on: 1.2

- [ ] 1.4 授权读写与全部项目列表（`grants`）
  - Files: `src-tauri/src/store/grants.rs`（新增）、`src-tauri/src/store/mod.rs`（`pub mod grants;`、`InvalidProject`、`UnknownProject` 两个错误，中文显示）
  - Steps:
    - 先写会失败的测试。
    - `set_project_access`（立即事务；授权时空串报 `InvalidProject`、不认识的路径报 `UnknownProject`、重复授权不改 `granted_at_ms`；撤销幂等）、`list_projects`（design D3：会话数、最近活动、已授权但无会话的项目、排序）、`read_grants`、`write_grants`；`ProjectInfo` 派生 `Serialize`、`Deserialize`。
  - Verify: `cargo test … store::grants` 覆盖 spec `project-access` 的：项目默认不授权、开启、重复开启、撤销（含对未授权的撤销）、不认识的项目、空路径（后两者不留记录）、路径写法不同（`/p/Alpha` 与 `/p/alpha`）、关闭再打开库后保持、列表内容与排序、没有项目路径的会话不出现、会话已清理的已授权项目仍在；全量通过。
  - Depends on: 1.3

- [ ] 1.5 只读的授权入口：`is_project_allowed`、`list_authorized_projects`
  - Files: `src-tauri/src/store/access.rs`（新增）、`src-tauri/src/store/mod.rs`（`pub mod access;`、`NotAuthorized` 错误）
  - Steps: 先写测试；实现两个函数；`list_authorized_projects` 只列已授权项目（含无会话的），字段 `project_path`、`session_count`、`last_active_ms`。
  - Verify: `cargo test … store::access` 覆盖 spec 的“列出已授权的项目”两个场景（三个项目只授权一个；没有授权返回空），且结果里不出现未授权项目的路径；全量通过。
  - Depends on: 1.4

**CP1：** 停下确认结构、迁移与降级测试、`grants` 与 `access` 的函数签名。

## 2. 重建与授权查询层（CP2）

- [ ] 2.1 授权查询层 `access::search` / `access::list`
  - Files: `src-tauri/src/store/search.rs`、`src-tauri/src/store/access.rs`
  - Steps:
    - 先写会失败的测试（先放返回不带授权结果的桩，让“看不到”的断言失败）。
    - `run` 加私有枚举参数 `Scope { All, Authorized }`；`Authorized` 时加条件 `s.project_path <> '' AND s.project_path IN (SELECT project_path FROM project_access)`；`search`、`list`、`run` 收窄为 `pub(in crate::store)`，类型保持 `pub`。
    - `access::search`、`access::list`：读事务内先检查项目过滤（未授权与不存在同一个 `NotAuthorized`），再查询；授权表读不出时原样报错。
  - Verify: `cargo test … store::access` 和 `store::search` 覆盖 spec 的全部“授权后的查询”场景：只返回已授权项目（关键词检索和结构化查询，含片段）、授权后看得到的对照、按未授权项目过滤报错、不存在的项目同一个错误、已授权无命中为空、没有项目路径的会话不出现、撤销立即生效、所有项目授权且无未归属会话时与不带授权的查询结果/顺序/分页完全一致、差别恰好是未归属会话、按文件过滤、翻页夹着未授权内容不重不漏、路径写法变体按未授权、授权表缺失时报错、复制来的轮次、无项目路径的子 agent 会话；“密钥”场景（搜密钥原文无结果、结果里找不到原文）；N5b 的 `search`、`list` 全部测试不变；改坏复核：去掉 SQL 里的授权条件、去掉项目过滤检查各一次，对应测试必须失败；全量通过。
  - Depends on: 1.5

- [ ] 2.2 重建带过授权并对账
  - Files: `src-tauri/src/store/ingest.rs`、`src-tauri/src/store/mod.rs`（`IngestState` 加换库锁）
  - Steps:
    - 先写会失败的测试。
    - 按 design D5：采集成功后取换库锁 → 读原库授权，写进新库并核对行数 → 换库 → 从 `.bak` 再读一次，删掉新库里不在 `.bak` 的授权 → 删 `.bak` → 放锁；原库不存在或缺表视为无授权；读写出错整次失败、原库不变；对账读不出备份时清空新库授权，重建仍成功。
  - Verify: `cargo test … store::ingest` 覆盖 spec `trace-store` 的：重建保留授权（含来源已清理项目的授权行）、授权带不过去时重建失败且原库与授权不变、重建期间被撤销的授权（在读授权与换库之间用钩子撤销）新库里为未授权、对账读不出备份时全部未授权且重建成功、原库是第 2 版时重建成功且无授权；N2、N5b 的重建与中断恢复测试不变；改坏复核：去掉带授权一步、去掉对账一步各一次，对应测试必须失败；全量通过。
  - Depends on: 1.4

**CP2：** 停下确认授权边界的测试（每条“看不到”配“看得到”）、重建失败与对账的各情形。

## 3. 命令、冒烟、文档（CP3）

- [ ] 3.1 两个 Tauri 命令与前端类型
  - Files: `src-tauri/src/main.rs`、`src/types.ts`
  - Steps:
    - 先写测试。核心函数 `list_trace_projects_core(db, lock)`、`set_project_mcp_access_core(db, lock, path, allowed)`：先取换库锁，再 `schema::open`，调用 `grants`；错误中文，库忙说“数据库正忙，请稍后再试”。
    - 命令包装并在 `generate_handler!` 注册，不占采集标记；`src/types.ts` 加 `TraceProject`，字段与 `ProjectInfo` 逐个对应。
  - Verify: `cargo test … main` 覆盖 spec 的命令场景：列出与设置、不认识的项目返回中文错误、采集进行时设置授权成功、持有换库锁时命令等待而不是在空档里建库（测试里持锁，另一线程调用，放锁后才完成）；字段名与 `types.ts` 逐个核对；`npm run lint`、`npm test`、`npm run build` 通过（`tsconfig.tsbuildinfo` 恢复）；全量通过。
  - Depends on: 2.2

- [ ] 3.2 冒烟加一步
  - Files: `src-tauri/src/store/search_index.rs` 或现有冒烟所在文件（`smoke_search_real_sessions`）
  - Steps: 先向用户确认修改这个冒烟（design D7）；在临时库里授权全部项目，对固定通用查询词分别跑授权查询层和不带授权的查询，输出耗时，只输出数字；仍 `#[ignore]`、`CODETRAIL_SMOKE=1`。用 release 构建运行。
  - Verify: 运行输出两组耗时并记进 `verification.md`；授权层不比不带授权的慢一个数量级以上，否则回设计；默认 `cargo test` 仍跳过它。
  - Depends on: 2.1

- [ ] 3.3 文档
  - Files: `.viberigor/artifacts/project/architecture/trace-schema.md`、`domain-model.md`、`architecture.md`（实际路径以仓库为准）
  - Steps: 按 design D8 更新：授权表与第 3 版、降级顺序与 SQL、授权查询层约定、“`access` 是 N7 唯一入口”、N7 的连接约束、相关度旁路、复制轮次与子 agent 会话归属、残留 `project_access` 表的恢复办法；项目规则里的命令数、测试数留到阶段 6 经用户审阅后更新。
  - Verify: 文档里的降级 SQL 与代码常量逐行一致（脚本比对）；文档里的名称与代码一致。
  - No test needed: 只改文档。
  - Depends on: 3.1

**CP3：** 停下确认命令、冒烟数字、文档，通过后进入阶段 5（回归与独立安全审查）。
