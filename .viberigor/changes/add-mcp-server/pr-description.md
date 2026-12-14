## 1. 需求文档与关联任务

- 需求文档：[proposal.md](.viberigor/changes/add-mcp-server/proposal.md)；原始需求为 v2 需求文档的 N7 一节
- 关联 Issue：无

## 2. 功能描述

新增一个独立的命令行程序 `codetrail-mcp`：只读的 stdio MCP 服务，让 Claude Code、Cursor 这类 agent 查询已经采集到本机的历史对话和文件修改记录。它只能看到用户在应用里开启了授权的项目；未授权的项目、不存在的项目、没有项目路径的会话得到同一句“未授权”。程序不联网、不写库、不需要桌面应用在运行。

提供五个工具：`list_projects`、`project_activity`、`file_history`、`read_session`、`search`。每个响应不超过 8 000 个字符，按游标分页。同时支持新旧两代 MCP 协议（手写，没有新增依赖）。

设置页还没有授权开关（N8）；接入方法见 `docs/mcp-setup.md`。

## 3. 修改范围

- `src-tauri/Cargo.toml`、`src-tauri/src/lib.rs`：同一个包拆成库（`code_trail_lib`）加两个二进制，`default-run` 仍指向桌面应用
- `src-tauri/src/main.rs`：只改模块引用
- `src-tauri/src/bin/codetrail-mcp.rs`、`src-tauri/src/mcp/`（新）：协议（`protocol`）、响应长度与游标（`format`）、五个工具（`tools`）、命令行（`run`）、源码白名单测试（`guard`）
- `src-tauri/src/store/access.rs`：只读打开库、文件触达历史、读取会话内容，以及检索类型的重新导出；`store/mod.rs`：新增错误类型；`store/search.rs`：两处可见性收窄为 `store` 内部
- `src-tauri/tests/mcp_pipe.rs`、`mcp_panic.rs`（新）：经真实二进制的端到端测试
- `docs/mcp-setup.md`（新）、`.viberigor/specs/`（新增 `mcp-server`，`project-access` 补三个需求）、架构与领域模型文档

有意未改动的部分：

- 库表结构、采集、检索对象、现有 Tauri 命令和前端界面不变
- 文件访问允许范围（`security.rs`）不变
- 路径规范化（N5）、Cursor 采集（N4）、授权界面（N8）都不在本次范围

## 4. 实现方案

详见 [design.md](.viberigor/changes/add-mcp-server/design.md)。要点：

- 授权边界在 `store::access`：MCP 代码只能经它读库，每次工具调用重新以只读方式打开库（只读标志加 `query_only`，不建库、不迁移、不恢复），响应写出前关闭连接，所以撤销授权和换库对下一次调用立即生效；库旁有 `.bak` 或版本不对时明确报错
- `mcp/guard.rs` 的测试扫描 MCP 源码，不允许引用授权管理模块、不带授权的查询、直接执行 SQL 等；独立评审之后改成先规整源码再匹配
- 响应长度按序列化后的字符数度量，条目放不下就停并给游标，单条超限时逐级缩短字段；游标带请求指纹，来自别的查询的游标被拒
- 考虑过但没采用：引入 MCP SDK（多一个大依赖，协议只需要很小的子集）；拆成工作区（改动面大）；文件历史复用 `list`（分不清读取和写入）

## 5. 测试与验证

详见 [verification.md](.viberigor/changes/add-mcp-server/verification.md)。

- 测试方式：`cargo test --manifest-path src-tauri/Cargo.toml`、`cargo clippy --all-targets`、`npm run lint`、`npm test`、`npm run build`；每个任务做了改坏复核；经真实二进制的管道测试；独立安全审查（全新上下文，只读，虚构数据）
- 测试结果：后端 422 通过（库 369、主程序 39、集成 14）、0 失败、3 忽略；前端 27 通过；lint、build 通过
- 回归验证结果：clippy 警告 7 / 23，与基线相同；原有 298 个测试全部仍通过；没有新增依赖
- 独立安全审查：没有发现越权读取，也没有对主库的写入；发现并修复两处（响应长度上限被超长字段绕过、源码白名单守卫能被特殊写法绕过）
- CI 报告：待推送后补充

## 6. 影响与风险

- 不改库、不改桌面应用的行为；多了一个二进制，桌面应用的安装包是否带上它需要在 macOS 上确认
- 已知限制：文件路径按库里存的原样精确匹配（N5 之前）；命令行写文件不在文件历史里；授权按会话归属，一个会话后来换了目录仍归先到的项目；来源文件路径超过 500 字符且会话标识重复时翻页要自己带 `source_path`
- 已发现但未处理：入库遮蔽对紧跟全角标点的密钥不生效（I-008，已有问题，记在问题清单）；只含 2 个字符以内关键词的查询在大库上的耗时没有实测
- 未验证：与真实 Claude Code、Cursor 的互通；Cursor 的配置格式没有对照官方文档（页面重定向，未跟随）；新代协议的 `ping`、`server/discover` 在真实客户端上的行为

## 7. 效果展示

无（命令行程序，没有界面）。
