---
modules: [src-tauri/src/security.rs, src-tauri/src/main.rs, src/pages/Tools.tsx, 文件命令, 项目扫描]
tags: [path-scope, canonicalize, symlink, junction, unc, windows, secret-masking, access-scope, toctou, tauri-state, git-bash, independent-review]
problem_type: 缺陷
---

# 经验记录：restrict-file-access-and-mask-secrets

## 现象

1. 测试与设计假设不符：Windows 上 `std::fs::canonicalize` 会按字面折叠**不存在**路径里的 `..`（`root/new/../../escape.txt` 直接解析成范围外路径），而不是像设计预期那样因“未存在部分含 `..`”被拒绝。
2. 本机（Windows，未开开发者模式）不能创建文件符号链接，4 个符号链接用例走了“跳过”分支，等于没测。
3. 独立审查发现越权：`scan_project_data` 把扫描目录里的链接也当成项目。`~/Downloads/proj -> ~` 会因为 HOME 下有 `.cursor` 被识别为项目，`register` 解析后把整个 HOME 登记成允许根目录，之后可以读写 `~/.ssh`。本人自测、规格一致性检查都没发现，审查方在本机用目录联接复现。
4. 范围校验先访问文件系统再拒绝：UNC 路径 `\\server\share\x` 的用例耗时约 2.8 秒，与先发起网络连接一致。
5. 遮蔽把 JSON 字符串里的 `token=abc` 连同右引号一起替换，显示成非法 JSON；URL 里的密码、YAML 块标量（`password: |`）、PGP 私钥块漏遮蔽。
6. `npm run tauri dev` 在 Windows 上起不来：Vite 的文件监听扫到 `src-tauri/target` 里被锁定的 `.dll` 报 `EBUSY` 退出（I-004）。真实窗口验证因此没做。
7. Git Bash 里一条命令内用 `$(...)` 触发 `fork: Permission denied`，后半截没执行；heredoc 和内嵌 Python 字符串里的反斜杠被逐层吃掉，写 `r"\\server\share"` 这类 Windows 路径字面量反复出错。

## 根因

1. Windows 的 `canonicalize` 走 `GetFinalPathNameByHandle` 之前会先做字面规范化；结果仍是拒绝，只是错误文案不同（已用测试确认两种文案都出现于各自平台）。
2. Windows 创建符号链接需要特权或开发者模式；目录联接（junction）不需要，`canonicalize` 同样会解析它。
3. 设计只考虑了“用户传入的路径”会经过 `resolve_in_scope`，没把“登记根目录”本身当成攻击面：登记接受了任何能解析的路径，扫描又用跟随链接的 `is_dir()` 判断候选目录。
4. `resolve` 在比较根目录之前就对传入路径调用 `canonicalize` 和 `symlink_metadata`。
5. 不带引号的值只在 `,`、`}`、`]`、注释处结束，没考虑键值对本身嵌在另一个字符串里；其余几种是识别规则没覆盖。
6. `vite.config.ts` 的 `server` 没有忽略 `src-tauri/` 的监听（历史配置，未对照官方模板核实）。
7. Git Bash 在受限环境下创建子 shell 失败；Bash 工具与 heredoc、Python 字符串各自处理一次转义。

## 失败的尝试

- 第 1 条：先按设计写死“`..` 未存在部分必须报 `路径不合法`”，Windows 上失败；改为接受“不合法”或“不在范围内”两种拒绝。
- 第 6 条：先单独 `cargo build` 再启动 `tauri dev`，仍然 `EBUSY`（cargo 还会重新链接，且报 `code_trail.pdb` 文件名冲突）。
- 第 7 条：用 `sed -i` 和内嵌 Python 改含反斜杠的行，两次都写坏；最后改用 Edit 工具直接替换才正确。

## 有效的方案

- 路径范围：`security::resolve` 对最深的已存在祖先做 `canonicalize`，接回未存在部分，未存在部分含 `..` 或根组件即拒绝；断开的符号链接一律拒绝（否则写入会穿过它落到范围外）；按 `Path::starts_with` 组件比较；解析前先拒绝以 `\\` 或 `//` 开头的路径。
- 根目录登记：`AccessScope::register` 拒绝文件系统根、HOME 及其上级；`register_within` 只在解析后仍位于扫描目录之内时登记。
- 测试：命令体拆成不依赖 Tauri 的核心函数（`read_file_core` 等），测试直接传临时根目录；Windows 上目录链接用例退回到 `mklink /J` 联接，使越界目录链接在本机真实运行。
- 测试与实现同时写出时，用“改坏复核”代替“先看到失败”：把关键判断改成恒真或恒假，确认对应测试失败，再恢复。
- 独立审查：给一个子 agent 只提供代码范围和需求文档、不提供本人结论，并允许它在仓库外的临时 crate 里复现；越权问题就是这样找到的。
- 遮蔽：不带引号的值遇到引号即停；新增 URL 密码、YAML 块标量、PGP 私钥块；已遮蔽内容再遮蔽保持不变。

## 验证证据

- `cargo test` 76 passed（原 24 + `security.rs` 44 + `access_tests` 8），`npm test` 19 passed，lint、build、`npm audit` 通过；PR #3 的 CI 在 Windows、macOS、Ubuntu 全部 success（运行 48679011623，提交 `37a0ad3`）。
- 越权修复：去掉 `register_within` 的范围判断，`link_in_search_dir_pointing_outside_is_not_registered` 失败；去掉 HOME 判断，`registering_home_or_its_ancestors_or_a_root_is_refused` 失败；恢复后通过。
- UNC：修复后整套 Rust 测试 0.2 秒，修复前单个 UNC 用例约 2.8 秒。
- 遮蔽回归：5 个 `review_tests` 修复前 4 个失败（UNC 用例修复前已因 I/O 后拒绝而通过，靠耗时变化佐证）。
- 未验证：真实桌面窗口操作（I-004）；CI 上 3 个文件符号链接用例是否真实执行（公开接口看不到测试输出）。

## 预防

以下前四条适用于整个项目，2026-12-11 经用户审核已写进 `.viberigor/rules/project.md`（第 1 条在“安全与授权”，第 2、4 条在“验证”，第 3 条在“审查”）：

1. **登记或扩大允许范围的入口本身是攻击面**：任何把目录加进 `AccessScope` 的代码（项目扫描、R5b 的自定义 agent 根目录）都要走 `register` / `register_within`，并有“链接指向范围外”“HOME 或根目录”两类测试。
2. **在 Windows 上，符号链接测试会静默跳过**：写路径安全测试时，目录链接用 junction 退路保证本机真实运行；文件链接的结论以 CI 为准，并在验证记录里写明哪些用例本机跳过。
3. **安全相关改动在阶段 5 做一次独立审查**：只给代码范围和需求文档，不给本人的结论，并允许审查方在仓库外复现；自测和规格一致性检查都没发现本次的越权问题。
4. **在 Git Bash 里避免 `$(...)` 和多层转义**：一条命令里不用命令替换；修改含反斜杠的代码（Windows 路径字面量）用 Edit 工具，不用 `sed`、heredoc 或内嵌 Python 字符串。

只与本任务相关、不进规则的：遮蔽规则是尽力而为，后续扩充时先加反例测试（不误伤）再加正例；`canonicalize` 在各平台对未存在路径的行为不同，断言错误时接受“拒绝”的多种文案。
