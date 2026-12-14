# 规则文件更新草稿（N7，等用户审阅，审阅前不改 `rules/`）

规则文件是项目级的，按约定先给用户看再改；改完后对每个受管文件运行 `node .claude/skills/vr-onboard/scripts/manifest.mjs record <文件>`，再 `verify`。

数字依据（2026-12-14 本机）：`cargo test --manifest-path src-tauri/Cargo.toml` 库 369、主程序 39、`mcp_panic` 2、`mcp_pipe` 12，共 422 通过，3 个默认跳过；基线是 298。clippy 非测试 7、测试 23 不变。

## 1. `.viberigor/rules/project.md`

**1.1 第 44 行（测试规模与构成）**：把“后端有 298 个 Rust 单元测试（…）”改为：

> 后端有 422 个 Rust 测试：库和主程序里的 408 个单元测试（`src-tauri/src/main.rs` 的 `mod tests`、`mod feature_tests`、`mod access_tests`、`mod project_access_tests`，`src-tauri/src/security.rs` 的路径范围与密钥遮蔽测试，`src-tauri/src/trace/` 的 Trace 模型与 Claude Code 解析测试，`src-tauri/src/store/` 的本地 Trace 库测试，以及 `src-tauri/src/mcp/` 的协议、工具、源码白名单测试；其中 3 个只在 Windows 上编译），和 14 个集成测试（`src-tauri/tests/mcp_pipe.rs` 经真实的 `codetrail-mcp` 二进制走管道，`mcp_panic.rs` 验证 panic 钩子）；另有 3 个默认跳过的冒烟测试……（后半句不变）

**1.2 第 106 行（验证表）**：“（298 个测试，另有 3 个默认跳过）”改为“（422 个测试，另有 3 个默认跳过）”；“2026-12-14 在本机通过（298 passed，3 ignored；……）”改为“（422 passed，3 ignored；……）”，括号里其余说明不变。

**1.3 第 131 行后新增一条（MCP 程序的约束，N7）**：

> - MCP 程序（`codetrail-mcp`，N7）：只读的 stdio 服务，源码在 `src-tauri/src/mcp/` 和 `src-tauri/src/bin/`，只经 `store::access` 读库，每次工具调用重新只读打开（`access::open_readonly`）、响应写出前关闭连接。`mcp/guard.rs` 的测试扫描这两处源码，不允许出现 `store::grants`、`store::search`、直接执行 SQL、打开库、`#[path`、宏定义、`std::fs`、起进程等写法；匹配前先把源码规整成一行，所以换行和多余空格躲不过，但它仍是文本匹配，新增依赖或模块时要想想有没有绕过的写法。每个响应不超过 8 000 个字符：凡是来自库的字段都要截断，新增字段必须配一个“超长值”的测试（N7 评审发现过工具名、会话标识、项目路径、来源文件路径四处漏掉）。不得为 MCP 扩大文件访问的允许范围。接入说明在 `docs/mcp-setup.md`。

**1.4 “审查”一节末尾新增一段**：

> N7 的 MCP 程序也是这样：任务里的测试、改坏复核和规格一致性检查都过了，独立审查（只读，虚构数据，经真实二进制对话）发现两处：响应长度上限被超长的字段绕过、源码白名单守卫能被多行 `use`、`as` 别名、`prepare_cached` 等写法绕过。给审查方的要求里写明“尝试绕过源码白名单守卫”，并且让它在仓库外复制守卫去实测。端到端测试里还抓到一个已有问题：入库遮蔽对紧跟全角标点的密钥不生效（I-008）。

## 2. `.viberigor/rules/scopes/tauri-backend.md`

**2.1 第 27 行**：“后端有 298 个 Rust 测试（…）”改为“后端有 422 个 Rust 测试（…，再加 `mcp/` 下协议、工具、白名单的 `tests`，以及 `src-tauri/tests/` 下经真实二进制的 `mcp_pipe.rs`、`mcp_panic.rs`；…）”，其余不变；并在这句后面加：“`src-tauri` 现在是库（`code_trail_lib`）加两个二进制（桌面应用 `code-trail`、MCP 程序 `codetrail-mcp`），`default-run` 指向桌面应用；改动库的公开模块后两个二进制都要编译通过（`cargo check` 会一起检查）。”

**2.2 第 13 行**：“（采集、重建、命令，以及以后的 MCP 服务）”里的“以后的”删掉。MCP 服务不调用 `recover_swap`（它只读、不恢复，库旁有 `.bak` 时明确报错、失败关闭），这句要改成：“所有会写库的入口（采集、重建、命令）都先调用 `ingest::recover_swap`……；只读的 MCP 服务不恢复，库旁有 `.bak` 时直接报错。”

## 3. 不改的

`frontend.md`、`.claude/rules/*`（入口文件，只指向上面两个）、`CLAUDE.md`。
