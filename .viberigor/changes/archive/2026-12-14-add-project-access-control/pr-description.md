## 1. 需求文档与关联任务

- 需求文档：[proposal.md](.viberigor/changes/add-project-access-control/proposal.md)；原始需求为 v2 需求文档的 N6 一节
- 关联 Issue：无

## 2. 功能描述

给本地 Trace 库加“项目授权”：每个项目有一个“允许 MCP 查询”的开关，默认关闭。MCP 这类外部查询只能通过只读的授权查询层读库，只看得到已授权项目的轮次和动作；没有项目路径的会话永远不出现。授权保存在库里，撤销下一次调用立即生效，删除并重建库时带过去。

两个 Tauri 命令（列出项目及授权状态、设置授权）已就绪，界面留给 N8，MCP 服务留给 N7。

## 3. 修改范围

- `src-tauri/src/store/schema.rs`：版本 3，新增 `project_access` 表；第 1、2 版库依次原地迁移，每步一个立即事务并复查版本，两个连接同时打开旧库只迁移一次；降级 SQL 与顺序
- `src-tauri/src/store/grants.rs`（新）：管理用，设置与撤销授权、列出全部项目、重建用的读写授权
- `src-tauri/src/store/access.rs`（新）：只读的授权查询层，`is_project_allowed`、`list_authorized_projects`、`search`、`list`，是 N7 读库的唯一入口；授权层不提供相关度排序
- `src-tauri/src/store/search.rs`：查询加授权范围；`search`、`list` 收窄为 `store` 内部可见；冒烟测试加授权层耗时对比一步
- `src-tauri/src/store/ingest.rs`：重建带授权、换库后对账、换库锁；`recover_swap` 在采集、重建、命令打开库之前恢复被中断的重建
- `src-tauri/src/store/mod.rs`：新模块、新错误、换库锁
- `src-tauri/src/main.rs`、`src/types.ts`：`list_trace_projects`、`set_project_mcp_access` 两个命令及其测试、前端类型
- `.viberigor/specs/`：新建 `project-access`，修改 `trace-store`（版本 3、重建带授权、中断恢复）
- `.viberigor/artifacts/project/architecture/`：表结构、领域术语、架构文档

有意未改动的部分：

- 内容表、有效份视图、检索对象、现有命令和前端界面不变
- 路径规范化（N5）：授权键暂按原始路径字符串比较，写法不同算不同项目（偏向关闭）
- MCP 服务和只读连接的打开方式（N7）、授权界面（N8）
- 独立安全审查提出的 F4（强制只读连接）、F5（前端 CSP 与开启授权的确认）、F6（路径是字符串而非目录所有权），已记入 `verification.md`，分别留给 N7、N8、N5

## 4. 实现方案

详见 [design.md](.viberigor/changes/add-project-access-control/design.md)。要点：

- 授权表“存在即授权”，没有行就是关闭；授权查询的 SQL 里另有一道授权条件，上层检查漏了也不会返回未授权内容；授权表读不出来时报错，不退化成不带授权的查询
- 管理（`grants`）与只读（`access`）拆成两个模块，`search`、`list` 编译期对 `store` 外不可见
- 重建把原库的授权带进新库，换库后再从备份对账（只删不加，读不出备份则清空），中间持有换库锁；被中断的重建在下次打开时恢复
- 授权层不用 bm25 相关度排序：全库词频会让未授权内容改变已授权结果的顺序（独立审查复现过）
- 考虑过但没采用：给授权表加外键（会话清理后授权会丢）；在 N7 一侧做授权过滤（边界落在不可信的一侧）

## 5. 测试与验证

详见 [verification.md](.viberigor/changes/add-project-access-control/verification.md)。

- 测试方式：`cargo test --manifest-path src-tauri/Cargo.toml`、`cargo clippy --all-targets`、`cargo check`、`npm run lint`、`npm test`、`npm run build`；每个任务做了改坏复核（故意改坏实现，确认对应测试失败）；独立安全审查（只读，仓库副本里用虚构数据尝试越权）
- 测试结果：后端 298 通过、0 失败、3 忽略（冒烟测试，需 `CODETRAIL_SMOKE=1`）；前端 27 通过；lint、build 通过
- 回归验证结果：clippy 警告 7 / 23，与基线相同；N2、N5b 既有测试全部仍通过；无新增失败。冒烟（release，临时库）里授权层与不带授权的耗时差异在噪声内
- CI 报告：PR [#8](https://github.com/Jin-sjh/CodeTrail/pull/8) 合并后的 main（83167be）上 ubuntu、windows、macos 三平台通过；PR 最后一个提交上 macos 一直排队未运行

## 6. 影响与风险

- 库表结构升到第 3 版，旧库第一次打开时原地迁移，升级后所有项目都是未授权；旧版本应用打不开第 3 版的库，回退前按 `trace-schema.md` 里的降级 SQL 先降级（授权记录随之丢失）
- 对外接口：新增两个 Tauri 命令；现有命令、前端行为不变
- 没有改动文件访问范围，没有写来源文件
- 已知限制：授权键按原始路径字符串，N5 之前写法不同的路径算不同项目

## 7. 效果展示

无（没有界面）。

## 8. 其他说明

- 重点看：`ingest.rs` 的重建换库、对账与 `recover_swap`，`access.rs` 的授权条件与读事务
- 第 9 节中 CI 相关项待 PR 开出后补

## 9. 提交前自检

- [x] PR 只包含本任务的改动，无关的修改已拆出或撤回
- [x] 项目的 Lint、类型检查和测试命令已在最终提交上运行，结果写在第 5 节
- [x] 验收条件逐条有证据（L0、L1：改动目标已验证）
- [x] 需要更新的文档（正式规格、README、CHANGELOG、接口说明等）已随本 PR 更新，或已确认不需要
- [x] 第 6 节已写明影响范围和回退方法
- [x] diff 里没有密钥、凭证、令牌、个人数据或本机路径
