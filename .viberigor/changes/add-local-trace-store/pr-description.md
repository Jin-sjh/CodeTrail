## 1. 需求文档与关联任务

- 需求文档：[proposal.md](.viberigor/changes/add-local-trace-store/proposal.md)；原始需求 [source/product-requirements-v2.md](.viberigor/changes/add-local-trace-store/source/product-requirements-v2.md) 的 N2
- 关联 Issue：无

## 2. 功能描述

把 Claude Code 的会话记录采集到本机的 SQLite 库里（v2 N2）。这样来源工具清理掉的会话，库里还留着一份，以后的检索、串联和 MCP 查询也都从这个库读。

- 应用启动时在后台采集一次，按文件增量，没有变化的文件跳过。
- 续接、分叉会把历史复制到多个文件。这些副本都入库，但每个轮次和动作只有一份“有效”，下游只读有效的那份。
- 来源文件被删除后，库里的内容保留，标记为“来源已不存在”。
- 密钥在写库之前遮蔽，库里不存明文。
- 新增设置页：显示最近一次采集结果，提供“立即采集”和“删除并重建库”（先弹确认）两个按钮。

## 3. 修改范围

- `src-tauri/src/store/`（新增）：
  - `schema.rs`：建库、版本号、WAL 等打开参数。
  - `ingest.rs`：增量采集、有效份重算、来源已不存在的标记、删除并重建、换库中断的恢复。
  - `mask.rs`：入库遮蔽。
  - `mod.rs`：采集状态与并发守卫、采集结果。
- `src-tauri/src/main.rs`：三个命令 `ingest_now`、`rebuild_trace_store`、`get_ingest_status`，以及启动时的后台采集。
- `src-tauri/src/security.rs`：把 `mask_secrets` 的主体抽成 `mask_text`，原函数改为调用它，行为不变。
- `src-tauri/src/trace/claude_code.rs`：新增 `discover_session_files_with_errors`，额外返回列文件时的出错次数。
- `src-tauri/tauri.conf.json`：`devUrl` 改为 `http://127.0.0.1:1420`，与 Vite 实际监听的地址一致。原来的 `localhost` 在同端口有其他开发服务器时会加载到别的页面。这是范围外的修复，单独提交。
- `src-tauri/tests/fixtures/claude_code/store/`：5 个虚构的跨文件场景 fixture。
- `src/pages/Settings.tsx`、`Settings.test.tsx`（新增），`src/App.tsx`、`src/types.ts`：设置页。
- `.viberigor/`：
  - 正式规格 `specs/trace-store/spec.md`（新增）。
  - 架构文档：`trace-schema.md` 加“本地库”一节，`domain-model.md`、`architecture.md` 同步。
  - 规则：写入范围、冒烟测试例外、测试数，经用户审核。
  - 执行记录与需求目录。

有意未改动的部分：

- 两个应用实例同时运行时，采集互斥不跨进程（I-006）。修复要加新依赖，留到后续。
- 启动采集意外中止时，设置页看不到失败（I-007）。目前没有已知的触发路径，留到后续。
- 现有的统计、仪表盘、工具页没有接到库上，留给后续需求。

## 4. 实现方案

详见 [design.md](.viberigor/changes/add-local-trace-store/design.md)。要点：

- **位置与版本**（D2、D3）：库在 `app_local_data_dir()/trace.db`，WAL 模式，用 `PRAGMA user_version` 记版本。遇到比应用新的库时不打开、不改动。
- **增量**（D5）：以文件为单位。大小、修改时间、解析器版本、遮蔽版本都没变就跳过；变了就在一个事务里替换这个文件原来的会话。读不了的文件记为失败，原有内容保留，下次重试。
- **跨文件**（D6）：每个文件的内容都入库，每次采集结束后对全库按身份重算唯一有效的一份。选法依次比较：
  1. 不是复制来的优先；
  2. 会话开始得早的优先；
  3. 开始时间相同时，文件创建得早的优先；
  4. 来源路径小的优先。

  结果与处理顺序无关。写入时就决定存哪份的方案没有采用：有效的那份消失后不会补回，而且结果依赖处理顺序。
- **来源已不存在**（D7）：会话根目录读不了，或列文件时出错，都不做标记。
- **入库遮蔽**（D9）：沿用 `security` 的规则，参数里敏感键名对应的值整个替换，参数仍是有效 JSON。规则带版本号，变化后现存的文件会重新采集。
- **采集状态**（D10）：用一个原子标记加守卫保证同一时间只采集一次，panic 时也会复位。设置页靠轮询看状态，不用事件。
- **删除并重建**（D12）：先采集到 `trace.db.rebuild`，完整成功后再改名换下原库；任何一步失败都保留原库。

## 5. 测试与验证

详见 [verification.md](.viberigor/changes/add-local-trace-store/verification.md)。

- 测试方式：
  - `cargo test --manifest-path src-tauri/Cargo.toml`，新增测试都只用临时目录和虚构 fixture。
  - `npm test`、`npm run lint`、`npm run build`、`cargo clippy --all-targets`、`npm audit`。
  - 用户批准的真实数据冒烟测试：`#[ignore]`，设 `CODETRAIL_SMOKE=1` 才运行，只输出数字，不进 CI。
  - 在 `npm run tauri dev` 的窗口里手动验证。
- 测试结果：
  - 最终提交上 `cargo test` 195 通过、2 忽略（两个冒烟测试），`npm test` 27 通过，lint 与 build 通过。
  - 冒烟运行：482 个文件，失败 0；两次之间没有变化的 479 个文件，新增行为 0；跨文件重复的身份 4344 个；库 156 MiB；第一次 68.5 秒，第二次 9.2 秒（debug 构建）。
  - 用户在窗口里手动验证设置页通过。
- 回归验证结果：
  - 原有 141 个 Rust 测试都通过，无新增失败。
  - clippy 主目标仍是基线的 7 个警告，新代码没有警告。
  - 没有新增或升级依赖，`npm audit` 0 个漏洞。
  - `cargo fmt --check` 不通过，是仓库原有代码的问题，CI 和规则都没有要求，所以不处理。
- CI 报告：开 PR 后补

## 6. 影响与风险

- 新写入的文件只有应用本地数据目录下的 `trace.db` 及其 `-wal`、`-shm`，重建时还会短暂出现 `trace.db.rebuild`、`trace.db.bak`。不写任何 AI 工具的文件，原有命令的契约没有改变。
- 第一次启动会采集全部会话，本机约 1 分钟，库的大小在百 MB 量级。
- 遮蔽是尽力而为，不是安全边界。
- 回退：还原本 PR，再删除 `%LOCALAPPDATA%\com.codetrail.app\` 下的 `trace.db*`。库里的内容都来自来源文件；但来源已被清理的历史会随库一起消失。

## 7. 效果展示

无（设置页由 Vitest 测试覆盖，并经用户手动验证）

## 8. 其他说明

- 阶段 5 做了一次独立审查，主要意见及处理：
  - 重要：重建时有文件读不了仍会换库。已修复，现在不完整的采集不换库。
  - 次要：换库中断后的恢复、中途出错跳过重算、重算改写整表、设置页出错后按钮不可用。已修复。
  - 另两条留到后续，即 I-006、I-007。
- 请重点看 `store/ingest.rs` 的 `rebuild`、`restore_interrupted_swap`、`recompute_canonical`。

## 9. 提交前自检

- [ ] PR 只包含本任务的改动，无关的修改已拆出或撤回
- [x] 项目的 Lint、类型检查和测试命令已在最终提交上运行，结果写在第 5 节
- [x] 验收条件逐条有证据
- [x] 需要更新的文档（正式规格、README、CHANGELOG、接口说明等）已随本 PR 更新，或已确认不需要
- [x] 第 6 节已写明影响范围和回退方法
- [x] diff 里没有密钥、凭证、令牌、个人数据或本机路径

第一项没有勾：`devUrl` 的修复不属于 N2，但这是手动验证时发现的问题，单独提交在本 PR 里。

🤖 Generated with [Claude Code](https://claude.com/claude-code)
