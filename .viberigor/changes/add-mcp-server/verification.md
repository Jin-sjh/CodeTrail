# 验证记录：MCP Server（N7，add-mcp-server）

任务起点提交：5f50e34（阶段 4 开始前；阶段 1 到 3 的文档提交在 76fb8fb 到 5f50e34，上一个任务 N6 的最后一个代码相关提交在 aed46c5）

## 任务验证

每个任务完成时追加一行。只有这里有通过记录的任务才能在 `tasks.md` 里打勾。

| 任务 | 运行的命令或检查 | 结果 | 备注 |
|---|---|---|---|
| 1.1 | `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets`、`cargo test --manifest-path src-tauri/Cargo.toml`、`npm test` | clippy：主目标 7 个警告、测试目标 23 个（其中 7 个与主目标重复）；`cargo test`：298 通过、0 失败、3 忽略（三个冒烟，需 `CODETRAIL_SMOKE=1`）；`npm test`：4 个测试文件、27 个测试通过 | 与 N6 收尾时一致（298 / 3 / 27 / 7 与 23）。clippy 警告的位置都在 `main.rs`（`map_or`、`sort_by_key`、测试里的 `clone`、`vec!`）和 `security.rs`（`map_or`、测试里的 `clone`、恒真断言）；位置清单存在会话的临时目录里，1.2 拆库后用来对照 |
| 1.2 | `cargo build`；`cargo test`；`cargo clippy --all-targets`；`cargo check`；`npm run tauri build -- --no-bundle`；`npm run lint`、`npm test`、`npm run build` | 两个二进制都产出（`code-trail`、`codetrail-mcp`）；`cargo test` 总数 298 通过、0 失败、3 忽略（库里 259 个、主程序 39 个，一个不少，另有二进制和文档测试 0 个）；clippy 非测试 2（库）加 5（主程序）共 7 个，测试 8 加 15 共 23 个，与基线相同，位置是同一批（`main.rs` 行号前移 4 行）；`cargo check` 通过；`tauri build --no-bundle` 退出码 0，生成 `code-trail.exe`，`codetrail-mcp.exe` 同时产出；lint 通过，27 个前端测试通过，`npm run build` 通过 | 设计里预判的两点都出现了：`recover_swap` 是 `main.rs` 用到的唯一一个私有项，升为 `pub` 后编译通过；同名的库和二进制产生输出文件名冲突警告，给 `[lib]` 加了 `name = "code_trail_lib"`，警告消失。`use` 里的 `trace` 在主程序里没用到，已去掉。未覆盖：Tauri 对第二个二进制的打包行为（目标只有 macOS 的 dmg，本机和 CI 都不做打包），留给用户在 macOS 上验证。纯重构，既有测试即验证，没有新测试 |
| 1.3 | `cargo test … mcp::guard`（先放桩、再实现）；改坏复核；全量 `cargo test`；`cargo clippy --all-targets` | 放桩（`violations` 恒返回空）时 7 个测试里 3 个在断言上失败（`forbidden_store_items_are_reported`、`forbidden_sqlite_use_is_reported`、`the_tree_scan_finds_violations_in_subdirectories`），实现后 7 个全部通过；全量 305 通过（库 266、主程序 39）、0 失败、3 忽略；clippy 非测试 7、测试 23，与基线相同（实现里一处 `map_or(true, …)` 引出的新警告已改用 `is_none_or`） | 改坏复核五次都被抓到：白名单放宽成允许 `grants`（2 个测试失败）、扫描不进子目录（1 个）、`rusqlite` 全放行（1 个）、禁用调用清单清空（1 个）、`src/bin/` 里放一个违规文件（真实树的扫描测试失败）；每次之后文件都与改前一致。第一次改坏因数组长度不对没有编译通过，不算数，换成有效的改坏后重做。白名单覆盖：`grants`、`search`、`schema`、`ingest`、`store::*`、`store as`、`rusqlite::Connection::open`、`open_with_flags`、`execute`、`execute_batch`、`prepare`、`query_row`、`pragma_update`、`include!`；允许 `store::access` 等四项和 `Connection` 类型名 |
| 2.1 | `cargo test … store::access`（先放桩、再实现）；改坏复核；全量 `cargo test`；`cargo clippy --all-targets` | 放桩（`open_readonly` 恒返回 `NoDatabase`）时 11 个新测试里 8 个在断言上失败（缺库、不能打开这两个本来就该返回 `NoDatabase`，桩下也通过，靠改坏复核证明）；实现后 `store::access` 28 个全部通过；全量 316 通过（库 277、主程序 39）、0 失败、3 忽略；clippy 非测试 7、测试 23，与基线相同 | 新测试覆盖：缺库不建库、目录当路径（`CANTOPEN`）、库在时有 `.bak`、库不在时有 `.bak`（都不建任何文件）、`.rebuild` 不影响读取、0 字节文件、第 2 版库（文件不变）、正常库、写入被拒、打开标志与 `query_only` 两层各自只读、打开查询后主文件逐字节不变。改坏复核：去掉 `.bak` 判断（2 个失败）、`.rebuild` 也拒绝（1）、去掉版本判断（1）、去掉空文件判断（1）、`CANTOPEN` 不映射（1）、打开标志改读写创建（1）、不设 `query_only`（1）、不查存在且带创建标志（2）。有两个最初的改坏没被抓到：打开标志改读写、不设 `query_only`，因为两层各自都能挡住写入；补了一个分别断言两层的测试后都被抓到。唯一没被抓到的改坏是“只去掉存在性检查”：此时只读打开不存在的文件得到 `CANTOPEN`，同样映射成 `NoDatabase`，行为等价，不算缺口。新增错误：`NoDatabase`、`RebuildPending`、`NotATraceDatabase`、`UnsupportedVersion`、`AmbiguousSession`（后者在 2.3 使用） |
| 2.2 | `cargo test … store::access`（先放桩、再实现）；改坏复核；全量 `cargo test`；`cargo clippy --all-targets` | 放桩（恒返回空）时 10 个新测试里 8 个在断言上失败（路径精确匹配、事务后可读这两个本来就是空结果或不依赖结果，桩下也通过，靠改坏复核证明）；实现后 `store::access` 38 个全部通过；全量 326 通过（库 287、主程序 39）、0 失败、3 忽略；clippy 非测试 7、测试 23，与基线相同 | 夹具：项目 alpha 同一文件五个动作（两个写入、一个读取、一个出错的写入、一个没有动作时间的写入）加一个别的文件，项目 beta（已授权）、gamma（未授权）、没有项目路径的会话、一份非有效份的复制各有一个触达同一路径的动作。覆盖：默认只要成功的写入、从新到旧、动作时间缺失用轮次时间；含读取和出错时带 `access` 与 `is_error`，四种组合顺序都断言；来源信息；只返回所查项目；未授权、不存在、空串同一个 `NotAuthorized`，授权后看得到、撤销后立即不可见；大小写、反斜杠、`./` 前缀、尾部空格、空串都不命中；复制和无项目会话不出现；分页读完等于一次读完；内层查询函数（不做授权检查）对未授权项目返回空，证明 SQL 自带授权条件。改坏复核各一次都被抓到：去掉 SQL 里的授权条件（1 个测试，即内层查询那条）、去掉授权检查（1）、`modified_only` 恒假（2）、`include_failed` 恒真（3）、`AUTHORIZED_ONLY` 里的 `IN` 换成 `NOT IN`（8）、路径不分大小写（1）、不限项目（7）、不过滤有效份（4）、时间只用动作时间（3）、从旧到新（2）、下一页偏移少 1（1）。第一次 `NOT IN` 的写法是我写错的（改在项目条件上，无意义），换成真正改授权条件后抓到。同一个动作对同一路径有多条触达时用 `EXISTS` 保证只出一行、有写取写。`search.rs` 只把 `AUTHORIZED_ONLY` 和 `Page::effective_limit` 改成 `pub(in crate::store)`，没有行为变化 |
| 2.3 | `cargo test … store::access`（先放桩、再实现）；改坏复核；全量 `cargo test`；`cargo clippy --all-targets` | 放桩（恒返回 `NotAuthorized`）时 7 个新测试全部失败；实现后加一个补充测试，`store::access` 46 个全部通过；全量 334 通过（库 295、主程序 39）、0 失败、3 忽略；clippy 非测试 7、测试 23，与基线相同（中途一个没用到的测试辅助函数引出的警告已删掉） | 夹具：已授权项目 alpha 的会话 a1（轮次序号 0、1、2、4，序号 3 是复制、有效份在别的会话；轮次 1 有两个动作，其中一个出错）、未授权项目 beta 的会话、没有项目路径的会话。覆盖：按游标逐页读完等于一次读完且序号单调；元数据序列化后键恰好是白名单六项，`git_branch`、`parent_session_id`、轮次的 `origin_session_id` 的值都不出现；未授权、不存在、没有项目路径返回同一个 `NotAuthorized`，授权后看得到、撤销后立即不可见；会话标识重复（未授权的那个不计数、都已授权才是 `AmbiguousSession`、`source_path` 指向未授权会话是 `NotAuthorized`）；轮次含 50 个动作时只返回 8 个并带省略数 42；用户文本、动作输入输出、文件路径、标题超长时返回的字符数恰好是上限加一、同时带原文长度；副本动作不出现也不计入省略数；绕过会话查找直接读未授权会话的轮次得到空。改坏复核各一次都被抓到：会话查找去掉授权条件（2）、授权检查放在计数之后（1，会话标识重复那条）、读轮次去掉授权条件（1）、复制轮次也返回（1）、复制动作也返回（补测试前没被抓到，补了 `read_session_skips_actions_that_are_not_the_canonical_copy` 后被抓到）、省略数计入副本（同一个新测试）、用户文本、动作输入、标题、文件路径各自去掉 `substr`（各 1）、动作数不限（1）、省略数恒 0（1）、重复标识取第一个（1）、元数据多给 `git_branch`（1）、`next_turn` 不推进（1）。第一次“去掉路径的 `substr`”因绑定参数个数对不上报了 SQL 错误，不算数，换成把上限放大后抓到。`ReadCaps`（字段 1500、短字段 500、每轮 8 个动作）由调用方传入，具体数值在 3.1 定 |
| 3.1 | `cargo test … mcp::format`（先放桩、再实现）；改坏复核；全量 `cargo test`；`cargo clippy --all-targets` | 放桩时 11 个测试里 10 个失败；实现后补 4 个测试，`mcp::format` 15 个全部通过；全量 349 通过（库 310、主程序 39）、0 失败、3 忽略；clippy 非测试 7、测试 23，与基线相同（两处新警告已改掉） | 常量集中在 `mcp/format.rs`：响应 8 000 字符（按序列化后度量）、字段 1 500、路径标题工具名 500、每轮 8 个动作、默认每页 10 条、最多 20、收缩最多 12 级。时间：`chrono` 在现有特性（只开 `std`）下能解析 RFC 3339 和 `YYYY-MM-DD`，没有新增依赖；日期按 UTC 0 点，格式化为毫秒精度的 `Z` 结尾。游标：版本号、校验和、偏移、指纹、可选的来源文件路径，整体十六进制；校验和与指纹的哈希是手写的 FNV-1a，实现固定，指纹的固定值用独立的 Python 实现算出后钉在测试里。预算：`fit_page` 逐条按序列化长度加一个逗号累加，第一条放不下逐级收缩、到最大级数仍放不下也放进去，之后的条目放不下就停（不跳过）。改坏复核各一次都被抓到：按原文长度度量（3）、截断用字节下标（2，含 panic）、游标不校验指纹（1）、不校验版本（1）、允许负偏移（1）、第一条放不下不强放（1）、不收缩（2）、日期不按 UTC（1）。第一轮有 4 个没被抓到，补了 4 个测试后被抓到：校验和（只改偏移的伪造游标）、放不下就跳过（中间一条大条目后跟一条小的）、不计逗号（恰好 100 字符的条目）、前缀截断不看原文长度；“放不下也继续放”的第一次改坏是个空改动，不算数，被后面“跳过”的改坏取代。`since` 晚于 `until` 由工具层判断，这里不管 |
| 3.2 | 读官方规格页；`cargo test … mcp::protocol`（先放桩、再实现）；改坏复核；全量 `cargo test`；`cargo clippy --all-targets` | 放桩时 21 个测试全部失败；实现后补 1 个测试，`mcp::protocol` 22 个全部通过；全量 371 通过（库 332、主程序 39）、0 失败、3 忽略；clippy 非测试 7、测试 23，与基线相同（测试里 4 个按下标的循环引出的警告已改写） | **新代协议字段（2026-12-14 读取 modelcontextprotocol.io/specification/2026-07-28 的 schema、server/discover、basic/lifecycle、stdio、server/tools 五页，页上没有发布日期和草案/正式标记）**：`server/discover` 的结果必填 `resultType`、`supportedVersions`、`capabilities`、`ttlMs`、`cacheScope`，可选 `_meta`、`instructions`；`resultType` 取值 `complete`（另有 `input_required`）；请求 `_meta` 键为 `io.modelcontextprotocol/protocolVersion`、`…/clientCapabilities`、`…/clientInfo`，结果 `_meta` 键为 `io.modelcontextprotocol/serverInfo`（`name`、`version` 必填）；`tools/list` 结果有 `ttlMs`（0 表示立即过期）和 `cacheScope`（`public` 或 `private`）；错误 `-32022`，`data` 为 `{supported: [...], requested: "..."}`；`tools/call` 结果 `resultType`、`content`、可选 `isError`；stdio 上收到可识别的新代错误表示对方是新代服务，不回退握手。**页上没有找到 `ping` 的定义**，新代下的 `ping` 按“空结果加 `resultType` 和服务信息”处理，列入需要用户用真实客户端核对的清单。**本程序的 `server/discover` 结果**：`resultType: complete`、`supportedVersions: ["2026-07-28"]`、`capabilities: {tools: {}}`、`ttlMs: 0`、`cacheScope: private`、`_meta` 里的服务信息、`instructions`（与旧代握手同一句）；`-32022` 的 `supported` 也只含 `2026-07-28`（旧代走 `initialize` 协商）。覆盖：旧代握手与版本协商（含缺失、类型不对）、新代无握手、不支持的新代版本、`server/discover`、两代的 `ping`、通知无响应（含不带 `id` 的 `tools/call`）、未知方法、带 `id` 的 `notifications/*`、解析错误与非法请求（数组、数字、字符串、`null`）、`id` 的各种形态（含 u64 最大值）、没有 `method` 的消息忽略、`method` 非字符串、未握手直接调用、`params`/`arguments` 非对象、未知工具 `-32602`、空行与 `\r\n`、非法 UTF-8、行首 BOM、无换行的最后一行、恰好 1 MiB 与多一个字节、工具内部 panic 变成 `isError`、输出每行是单行 JSON、写失败结束循环；超长行用一个 64 MiB 的读不完的流证明：读完后缓冲区容量不超过上限的两倍加 16 KiB。改坏复核各一次都被抓到：`id: null` 当通知、超长行不丢弃、去掉 `catch_unwind`、协商不回落、带 `id` 的通知被忽略、`method` 非字符串被忽略、`params` 非对象被接受（补了一个测试后才被抓到）、不支持的新代版本当旧代（第一次改坏没编译，改写后抓到）、写失败被忽略、新代不带 `ttlMs`、空行回解析错误、超长行不回应、没有 `method` 也回应、未知工具回 `isError`、浮点 `id` 被接受。两个改坏没被抓到且判定为等价：不检查 BOM（`serde_json` 本来就拒绝行首 BOM）、不去掉行尾 `\r`（`serde_json` 把它当空白）；这两条行为靠 `serde_json`，测试仍在。**未在本任务验证**：panic 钩子不打印 panic 内容（钩子是进程全局的，进程内测试会互相影响），放到 3.5 用真正的二进制测标准错误，并在那里做“钩子打印内容”的改坏复核。已知限制：`id` 超过 u64 的整数会被当作非法 id（`-32600`），没有用 `RawValue` 保真 |
| 3.3 | `cargo test … mcp::tests`（先放桩、再实现）；改坏复核；全量 `cargo test`；`cargo clippy --all-targets` | 放桩时 14 个新测试里 13 个在断言上失败（工具列表一条是定义先写好，桩下也通过）；实现后 14 个全部通过；全量 `cargo test` 库 348、主程序 39 通过、0 失败、3 忽略；clippy 非测试 7、测试 23，与基线相同 | 夹具放在 `src/mcp/tests/`：已授权项目 alpha（claude_code 与 cursor 各一个会话）、未授权项目 beta、已授权但没有会话的项目、没有项目路径的会话。覆盖：工具列表（五个工具、`additionalProperties:false`、只读标注、描述含历史数据提示）、`list_projects` 与分页、`project_activity` 合并来源/时间半开区间/来源/类型过滤、`search`（无相关度参数、只命中已授权项目）、未声明参数与类型错误、别的查询的游标被拒、未授权与不存在的项目错误文本完全相同且不含路径、撤销授权下一次调用即生效、缺库/`.bak`/版本不符返回明确错误、连接在响应返回前已释放（重命名库文件能成功）、调用后库文件逐字节不变。改坏复核被抓到：授权范围改 `Scope::All`（2 处各被抓，共 2 个测试）、`kinds` 默认含动作、不校验未声明参数、连接不关闭、不校验 `limit` 上限、不校验 `since>until`、不校验来源、游标指纹不含参数、忽略 `since`、`next_cursor` 不推进（先暴露出分页测试会死循环，已给两个分页循环加 50 轮上限，此后改坏被两个测试抓到）、错误文本带项目路径（1）、空项目当不限（1）。没被抓到并判定为等价：`list_authorized_projects` 不过滤（查询以 `project_access` 为主表，本就只能出现已授权项目；其授权在 2.x 测试覆盖）、`search` 传相关度（`access::search` 把相关度当作最新优先，行为相同）。**白名单守卫调整**：`guard.rs` 扫描时跳过名为 `tests` 的目录（夹具必须写库），并新增两个测试保证只跳这一种目录、`mod tests;` 前必须有 `#[cfg(test)]`；`access.rs` 重新导出 `Page`、`SearchFilter`、`SearchHit`、`SearchOrder`、`SearchPage`、`UnitKinds`，MCP 代码不必引用 `store::search`；生产代码的白名单（设计 D1）没有放宽。`file_history`、`read_session` 的定义已写全，调用暂返回“这个工具还没有实现”（3.4 接上） |
| 3.4 | `cargo test … mcp::tests`（先放桩、再实现）；改坏复核；全量 `cargo test`；`cargo clippy --all-targets` | 放桩时新增 14 个测试里 12 个失败（两个“未授权错误相同”的测试在桩下也通过，因为桩对所有调用返回同一句话，靠改坏复核证明）；实现后加 3 个补充测试，`mcp::tests` 31 个全部通过；全量 365 通过（库 365、主程序 39，另有两组 0 个）、0 失败、3 忽略；clippy 非测试 7、测试 23，与基线相同 | 夹具新增 `add_big`（项目 big：会话 h1 共 14 个轮次，轮次 0 有 50 个动作，轮次 1 到 12 各 1 400 字符的文本，轮次 13 的文本和动作输入输出全是需要转义的字符；会话标识都是 d1 的两个来源文件）和 `add_edge`（f1：一个动作触达 20 个各 600 字符的文件；g1：轮次序号 0、5、9、10、11，每轮约 2 900 字符；l1：项目路径 2 000 字符）。覆盖：`file_history` 默认只含没出错的写入、从新到旧、每条带来源/会话/来源文件/行号/时间；`modified_only`、`include_failed` 各自生效；没命中时说明“路径按库里存的原样精确匹配”（大小写、`./`、反斜杠都不命中）；未授权、不存在、空串、没有项目路径的标识给同一个错误且不含路径；参数错误点名参数；分页读完不重复，别的查询的游标和跨工具的游标被拒。`read_session` 读完等于全部有效轮次，会话头只有白名单字段（库里的分支名、父会话不出现）；每轮最多 8 个动作，50 个动作时 `actions_omitted` 为 42；14 个长轮次在 20、5、1 三种每页轮次数下读完不重复不遗漏，每次响应都不超过 8 000 字符（`call` 辅助函数对每个响应断言）；转义密集的内容被缩短并标 `truncated`；超长字段带“原文共 N 字符”；标识重复要求 `source_path`，给了就读对应文件；翻页期间同标识的第二个文件出现，带游标的下一页仍读原文件，没有游标的新查询才报歧义；轮次序号不连续时分页不重复；一个轮次太大时短字段也逐级收缩；会话头很大时给页内容留足空间；未授权、不存在、没有项目路径、来源不符的会话给同一个错误。改坏复核被抓到：游标不带 `source_path`（1）、动作数不限（4）、会话头多给字段（1）、字段不收缩（3）、`modified_only` 默认 false（2）、`include_failed` 默认 true（2）、忽略 `source_path` 参数（1）、没命中不给说明（1）、歧义不映射（3）、不校验 `source`（1）。第一轮有 3 个没被抓到，补 3 个测试后被抓到：短字段不收缩（动作触达 20 个长文件名）、下一页起点按已放入条数推而不是按下一个轮次序号（序号不连续）、预留空间不含会话头（2 000 字符的项目路径）。1 个判定为等价：`file_history` 条目不随收缩级数缩短——每个条目最多约 2 000 字符，第一条在最低收缩级数下也放得进，收缩分支不可达，保留只是和其他工具一致。发现并修掉：`AmbiguousSession` 原文案没有 `source_path` 这个参数名，工具层改写成明确要求补 `source_path`。**偏离任务清单**：清单里“含虚构密钥的夹具经五个工具读出都没有明文”在这里测不了——夹具是直接写库的，不经采集脱敏；改到 3.5，用 `ingest_root` 真正采集带虚构密钥的夹具来验证。已知限制：`read_session` 的来源文件路径本身不截断（游标和响应里原样出现），路径异常长（数千字符）时预留空间按 3 倍估算，没有为此再加测试 |
| 3.5 | `cargo test … --test mcp_pipe --test mcp_panic`（先放桩二进制、再实现）；改坏复核；全量 `cargo test`；`cargo clippy --all-targets` | 放桩（二进制 `main` 为空）时 10 个管道测试全部在“10 秒内没有收到响应”上失败；实现后 `mcp_pipe` 12 个、`mcp_panic` 2 个全部通过；全量库 365、主程序 39、`mcp_panic` 2、`mcp_pipe` 12，0 失败、3 忽略；clippy 非测试 7、测试 23，与基线相同，新增的集成测试没有警告 | `codetrail-mcp [--db <路径>]` 在库的 `mcp::run`：不认识的参数、`--db` 缺值或重复写用法到标准错误、退出码 2；输入结束 0；写失败安静退出（1）；日志只写标准错误，只有版本号和“已启动”，不含路径。**夹具偏离清单**：不在 `tests/fixtures/` 放静态文件，会话文件在测试里生成（虚构内容，含虚构密钥、两个项目、一个 12 轮的长会话、不同目录下同名的两个文件），再用 `ingest_root` 和 `set_project_access` 建库；来源只有 Claude Code，因为 Cursor 采集（N4）还没做，所以总场景步骤 3（两个来源改同一个文件）仍无法在 N7 通过。覆盖：旧代握手加 `tools/list`、新代无握手的 `tools/list`、通知之后紧跟 `ping`、非法输入后继续服务且标准输出每行都是协议消息、输入结束 0、未知参数 2；总场景：授权 X 后活动和文件历史带来源/会话/时间、未授权 Y 被拒、撤销 X 后下一次调用立即被拒；含密钥的夹具经五个工具读出无明文（先断言来源文件含密钥、读出含“已遮蔽”）；长会话逐页读完且每页不超 8 000 字符、标识重复要求 `source_path`；缺库返回明确错误、路径下没有创建任何文件或目录、日志不含路径；跑五个工具各 3 次后主库文件逐字节不变；应用持有写连接且改动留在 WAL 里时能读到已提交的授权、没有 `-wal` 时也能读；客户端不再读标准输出时安静退出；库文件在调用之间可被改名（Windows 有打开句柄时改名会失败；别的平台上这个断言总成立，起不到检查作用）；panic 钩子用测试程序自己再启动一次（环境变量）的子进程读标准错误，只有固定文案、没有 panic 内容，工具 panic 变成 `isError`。改坏复核被抓到：标准输出多打一行日志（多个测试）、`--db` 被忽略（改成指向不存在的路径，多个测试）、连接不关闭（1，库文件改名那条）、panic 钩子打印内容（1）、未知参数退出码 1（1）、输入结束退出码非 0（5）、写失败时 panic（1）。**发现的已有问题 I-008**：虚构密钥紧跟全角逗号时入库遮蔽不生效，原文会被搜索和读取返回；已记入 `issues.md`，没有改遮蔽规则，夹具里密钥后面改成空格。`source_path` 会把本机的完整文件路径交给 agent，设计上为了引用，阶段 5 复查。未覆盖：Windows 以外的“连接不关闭”检查、`ping`/`server/discover` 与真实客户端的互通（需用户核对） |
| 3.6 | 对照官方文档；本机跑文档里的命令；脚本比对文档与 `tools/list`；`manifest verify` | 见右列。`cargo build --release --bin codetrail-mcp` 成功（约 14 秒，依赖已缓存）；用该产物走管道发 `initialize`、`tools/list`、对不存在的库调 `list_projects`：返回五个工具，库不存在时给“还没有本地库，请先打开 CodeTrail 完成一次采集”，退出码 0，指定路径下没有创建任何文件或目录；`--bogus` 退出码 2、用法在标准错误、标准输出为空；脚本比对 `docs/mcp-setup.md` 的工具表和 `tools/list`：工具名一致、每个工具的参数都写在文档里、必填项一致、文档没有多写参数；`manifest verify` 通过（没有改受管文件） | **官方文档核对（2026-12-14，读取 code.claude.com/docs/en/mcp，页上没有发布日期）**：`claude mcp add [options] <name> -- <command> [args...]`，`--` 之前是 Claude 的选项（`--transport`、`--env`、`--scope`），之后原样传给服务；`--scope` 为 `local`（默认）、`project`（写 `.mcp.json`）、`user`；`claude mcp list`、`claude mcp get <name>`、`claude mcp remove <name>`；输出：超过 10 000 token 在记录视图里警告，`MAX_MCP_OUTPUT_TOKENS` 可调、默认上限 25 000 token（我们的 8 000 字符远低于）。页上**没有**项目级 `.mcp.json` 的 stdio 示例（只有 HTTP 示例和插件里的 `command`/`args`/`env` 示例），文档里的 stdio `.mcp.json` 是按该键名写的，未对照官方示例；首次使用要批准项目级服务器的说法来自抓取摘要，没有原文。**Cursor 没有核对**：cursor.com 的文档页返回 308 重定向到另一个域名，没有跟随，`~/.cursor/mcp.json`、`.cursor/mcp.json`、`mcpServers`/`command`/`args` 是按通用格式写的，文档里已写明未核实，需要用户用真实 Cursor 确认。**文档里没有实际跑过的一条**：开发者工具里的 `window.__TAURI_INTERNALS__.invoke('set_project_mcp_access', …)`（需要启动桌面应用并操作本机的库，按规则不做），文档里已写明。`architecture.md` 新增“MCP 程序（N7，v2）”一节和一条兼容约束，`domain-model.md` 新增“MCP 工具与游标（N7）”一节，都是新增段落、没有改已有内容（脚本断言每处恰好匹配一次）。规则文件（`project.md`、`tauri-backend.md`）没有改，留到阶段 6 |

## 规格一致性

2026-12-14，对照 `tasks.md`、两份增量规格（`specs/mcp-server`、`specs/project-access`）、`design.md` 和代码。这一步只读文件、不运行测试，通过不等于验收通过。

### Verification Report: add-mcp-server

| Dimension | Status |
|---|---|
| Completeness | 12/12 任务已完成；10 个 ADDED 需求（`mcp-server` 7 个、`project-access` 3 个）都能在代码里找到；没有 MODIFIED、REMOVED、RENAMED |
| Correctness | 10/10 需求有实现；场景覆盖 1 处部分未覆盖、1 处只在底层覆盖（见下） |
| Coherence | 设计决策 D1–D9 基本遵循；文档与规格各有小出入（见下） |

#### CRITICAL

无。

#### WARNING

1. **场景未完全覆盖：`mcp-server` 的“项目列表分页”（已授权项目很多、路径很长）。** `list_projects` 的测试用 27 个短路径验证了分页读完不重复，没有路径很长的情况；路径超长时每页不超过上限靠 `truncate` 加 `fit_page` 的收缩，只在 `read_session` 的长项目路径用例（`tools_tests.rs` 的 `read_session_leaves_room_for_a_long_session_header`）里间接验证过。建议在 `src-tauri/src/mcp/tests/tools_tests.rs` 的 `list_projects_pages_through_everything_without_repeats`（约第 70 行）旁加一个用 600 字符路径的项目的用例，断言每页不超过 8 000 字符、读完是全部项目。

#### SUGGESTION

1. **“空文件”场景只在底层覆盖。** `mcp-server` 的“空文件”（0 字节的库文件，工具返回“不是本应用的库”、文件不变）由 `store/access.rs` 的测试覆盖，工具层的 `a_missing_or_unusable_database_gives_a_clear_error_and_creates_nothing`（`tools_tests.rs:252`）只测了缺库、`.bak`、版本不对。建议在同一个测试里加一个 0 字节文件的断言。
2. **规格措辞与实现有细微出入：“`ping` 返回空结果”。** 旧代返回 `{}`；新代返回带 `resultType` 和服务信息的结果（`protocol.rs:176` 的 `shape(modern, json!({}))`），这是 3.2 里记录过的决定（官方页没有 `ping` 的定义）。阶段 6 同步规格时把这条改成“旧代返回空结果，新代另带 `resultType` 和服务信息”。
3. **规格里有一句重复**：“长度上限与分页”需求里“逐页读完不重复或遗漏”出现了两次（一次限定了静态库）。同步时合并成一句。
4. **设计 D1 的源码白名单描述需要补一句。** 实现里扫描跳过名为 `tests` 的目录（测试夹具要写库），并有测试保证只跳过这一种目录、`mod tests;` 前必须有 `#[cfg(test)]`；`access` 重新导出检索类型。已记在 3.3 的验证记录里，阶段 6 把它补进 `design.md` 或知识沉淀。

#### Not verified

- 与真实 Claude Code、Cursor 的互通、新代协议的 `ping` 和 `server/discover` 在真实客户端上的行为、macOS 安装包是否带上第二个二进制：需要用户在真实环境确认（已在 3.2、3.6 记录）。
- Cursor 配置格式没有对照官方文档（页面重定向到别的域名，未跟随）。

#### Assessment

没有 CRITICAL。1 个 WARNING、4 个 SUGGESTION；WARNING 打算在阶段 5 补测试修复。上面“Not verified”的项目需要用户在真实客户端确认，不能算已就绪。

## 六类验证

对照基线（1.1：库 298 通过 / 3 忽略，主程序 39，前端 27，clippy 非测试 7、测试 23）。

| 类别 | 命令 | 结果 |
|---|---|---|
| 静态检查 | `cargo clippy --all-targets`；`npm run lint` | clippy 非测试 7、测试 23，与基线相同，没有新增；lint 无错误 |
| 单元 | `cargo test` | 库 369 通过（基线 298，新增 71）、主程序 39、3 忽略、0 失败 |
| 集成 | `cargo test --test mcp_pipe --test mcp_panic` | 管道 12 通过、panic 钩子 2 通过 |
| 兼容性回归 | `npm test`；`npm run build`；`cargo build --release --bin codetrail-mcp` | 前端 27 通过；构建成功（`tsconfig.tsbuildinfo` 已恢复）；桌面应用的命令、事件、页面没有改动，`main.rs` 只改了模块引用 |
| 端到端 | 真实二进制经管道的总场景（`mcp_pipe`）；3.6 里用发布版二进制发 `tools/list` | 通过；与真实 Claude Code、Cursor 的互通未做，需用户确认 |
| 性能与安全 | 独立安全评审（见下）；响应长度和资源 | 评审没有发现越权读取或对主库的写入；长度上限的两处缺口已修；单个请求的 CPU 耗尽（评审 F6）未证实、未处理 |

## 审查

范围：5f50e34..HEAD。独立评审由一个全新上下文的子代理做，只读仓库，只用它在临时目录里造的虚构数据（用库的 `ingest_root`、`set_project_access` 建库，经真实的二进制对话），没有读用户的真实数据。逐条核实后处理如下。

| 编号 | 严重程度 | 发现 | 核实 | 处理 |
|---|---|---|---|---|
| F1 | 低 | `tool_name`（活动和搜索条目）、`read_session` 的会话头（`session_id`、`project_path`）和顶层 `source_path` 没有截断：50 000 字符的工具名让响应 50 379 字符，30 000 字符的项目路径让 `read_session` 响应 30 597 字符，8 000 字符上限和 500 字符字段上限被绕过 | 属实（读代码确认） | 已修：这几个字段都按 500 字符截断（会话头带 `header_truncated`，`source_path` 带 `source_path_truncated`）；来源路径超过 500 字符时不放进游标，避免十六进制把响应撑大（代价：这种会话标识重复时翻页要自己带 `source_path`，路径本身被截断所以带不了，属于极端情况，已知限制）。新增 `huge_tool_names_ids_and_paths_cannot_push_a_response_over_the_budget`；改坏复核：`tool_name` 不截断、会话头标识不截断、会话头项目路径不截断、来源路径不截断、游标总带来源路径，各被抓到。第一版测试没抓到前两个和最后一个（超长条目不在第一页、标识不够长、没有翻页），已加强 |
| F2 | 低（纵深防御） | `mcp/guard.rs` 逐行匹配，能被多行的 `use`、`store ::grants`、`use … as`、`prepare_cached`、`pragma_query_value`、`unchecked_transaction`、`Connection as C; C::open`、多行的 `rusqlite` 导入、`#[path]`、宏、`trace::`、`security::`、`std::fs`、`std::process` 绕过；运行时没有漏洞（连接只读加 `query_only`），但守卫是 `grants`、`ingest` 等 `pub` 项唯一的拦截 | 属实（读代码确认，评审也用复制的守卫实测） | 已修：匹配前先把源码规整成一行（去整行注释、合并空白、去掉标点旁的空格），括号列表按深度切分；`crate::`、`code_trail_lib::` 后面只允许 `store`、`mcp`；禁止列表扩到 `.execute*`、`.prepare*`、`.pragma*`、`.transaction`、`.unchecked_transaction`、`.backup`、`.load_extension`、`Connection as`、`rusqlite as`、`#[path`、`macro_rules`、`extern crate`、`std::fs`、`std::net`、`std::os`、`Command::new`、`include_*!`；新增两个测试（评审给的 21 种写法都要报出、普通写法不误报）。改坏复核：不规整、括号不分层各被抓到。仍是文本匹配，不是语法分析：宏展开出来的路径、`syn` 级别的检查没有做 |
| F3 | 信息 | 只读打开 WAL 模式的库会在库旁留下 `trace.db-shm`、空的 `trace.db-wal`，主库文件不变；设计里说文档会提这一点 | 属实 | 已修：`docs/mcp-setup.md` 加一句 |
| F4 | 信息（设计固有） | 授权按会话算：项目路径取第一个有路径的消息，一个会话里后面换到别的目录的内容仍显示在先到的项目下；从别的项目复制来的轮次在原始会话不在库里时会显示在已授权的会话里 | 属实，评审实测 | 不改代码（归属规则是 N2 的设计）；`docs/mcp-setup.md` 加一句说明 |
| F5 | 信息（设计如此） | `source_path` 是本机的绝对路径（含系统用户名），游标里是它的十六进制 | 属实 | 设计如此（用于引用出处，只对已授权的会话），文档已写；不处理 |
| F6 | 信息（未证实） | 只含 2 个字符以内的关键词的查询会对全部检索单元做 `instr(lower(...))`，最多 8 个词，单线程、没有超时；评审没建大库，规模下的耗时没有证实 | 未证实 | 不处理，记在这里；N7 的用法是本机单用户 |
| — | — | 评审另外列了试过没有问题的方向：未授权项目对五个工具、没有项目路径的会话、项目参数变体、检索语法与注入、标识重复、混合项目路径、伪造游标（重算校验和）、复制与非有效份轮次、撤销立即生效、SQL 注入/ATTACH/PRAGMA/`load_extension`、坏的 `--db`、协议滥用（超深嵌套、超长 id、NUL、代理对）、整数溢出、`src/mcp` 之外的改动 | — | 评审的结论：没有越权读取，没有对主库的写入 |

## QA

这是命令行程序，按真实用法把主要路径走了一遍：`cargo build --release --bin codetrail-mcp` 得到的二进制，经管道发 `initialize`、`tools/list`、对不存在的库调用工具（3.6），以及 `mcp_pipe` 里经真实二进制的总场景（授权、查询、撤销、密钥、超长会话、缺库、WAL）。没有用真实的 Claude Code 或 Cursor 连接（本机不能自动化，需要用户确认）。

## 验收条件对应的证据

| 验收条件 | 证据 |
|---|---|
| 1 拆库后回归 | 库 369 通过（基线 298 加新增）、主程序 39，0 失败；`cargo build` 与 `npm run tauri build -- --no-bundle` 产出 `code-trail` 和 `codetrail-mcp`（1.2、3.6）；clippy 7/23 同基线；`npm run lint`、`npm test`（27）、`npm run build` 通过；`Cargo.lock` 没有变化，`Cargo.toml` 只加了 `default-run`、库名、`rlib` 和两个 `[[bin]]`，没有新增依赖 |
| 2 协议层 | `mcp::protocol` 22 个测试加 `mcp_pipe` 里经真实二进制的旧代握手、新代无握手、通知后 `ping`、非法输入后继续服务、标准输出每行都是协议消息；-32022 在 `an_unsupported_modern_version_is_rejected_with_the_supported_list` |
| 3 五个工具 | `mcp::tests::tools_tests` 32 个：列项目只含已授权、活动合并与筛选、文件历史默认与两个开关、读取会话分页读完、搜索只在已授权项目里；夹具在临时目录、虚构 |
| 4 每条结果可引用 | `project_activity_merges_sources_newest_first_and_defaults_to_turns`、`file_history_defaults_to_successful_writes_newest_first_with_provenance` 逐项断言来源、会话标识、时间、来源文件路径，动作类带行号 |
| 5 长度上限与分页 | 响应上限由 `call()` 对每个响应断言；`read_session_pages_a_long_session_within_the_budget_without_repeats_or_gaps`、轮次序号不连续、超长字段（F1 的修复测试）、`mcp_pipe` 的长会话 |
| 6 未授权与撤销 | `unauthorized_and_unknown_projects_give_identical_errors_without_the_path`、`file_history_of_unauthorized_or_unknown_projects_gives_one_error`、`read_session_of_unauthorized_unknown_or_projectless_sessions_gives_one_error`、`revoking_access_takes_effect_on_the_next_call_without_a_restart`；`mcp_pipe` 总场景里经真实二进制撤销后立即未授权；已授权没有命中给空结果（`tools_tests` 的搜索用例） |
| 7 只读 | 缺库不建文件、版本不对、`.bak`、0 字节文件（工具层和 `store::access` 两层）；`the_database_file_is_byte_for_byte_unchanged_after_many_calls`（进程内）和 `mcp_pipe` 里的同名测试（内容和修改时间都不变）；只读连接上写入失败（`store::access` 的分层只读测试）；MCP 源码不引用 `store::grants`：`mcp/guard.rs` 的测试（阶段 5 加固，评审核对） |
| 8 无明文密钥 | `the_fake_secret_never_appears_in_any_tool_output`（采集带虚构密钥的夹具，五个工具读出都没有；先断言来源里有、读出含“已遮蔽”）；**已知缺口**：密钥紧跟全角标点时入库遮蔽不生效（I-008，已记问题清单，夹具里密钥后面用空格） |
| 9 总场景第 4–6 步 | `scenario_activity_and_file_history_for_an_authorized_project_and_a_refusal_for_the_other`；第 3 步按提案无法在 N7 通过（N4、N5 未做） |
| 10 接入说明与真实客户端 | `docs/mcp-setup.md` 已写，Claude Code 部分对照官方文档（2026-12-14）；**Cursor 配置没有核对**（官方页重定向，未跟随）；真实客户端连接由用户验证，**未做** |
| 11 独立审查 | 上面“审查”一节：全新上下文的子代理，只读仓库，虚构数据，复现越权读取、写库、泄露路径；结论：没有越权读取、没有对主库的写入；F1、F2 已修 |

## 未覆盖的范围

- 真实 Claude Code、Cursor 里连上并查到数据；新代协议的 `ping`、`server/discover` 与真实客户端的行为（页面上没有 `ping` 的定义）；Cursor 配置格式；macOS 安装包是否带第二个二进制。
- 总场景第 3 步（Cursor 与 Claude Code 对同一文件的修改出现在一条轨迹里）：依赖 N4、N5。
- Cursor 来源的端到端：N4 未做，管道测试只有 Claude Code 来源（进程内测试用直接写库的夹具覆盖了 `cursor` 来源的合并和筛选）。
- “连接不关闭”的检查只在 Windows 有效；评审的 F6（单个请求的 CPU 耗尽）未证实、未处理；I-008（入库遮蔽）未改。
- 来源文件路径超过 500 字符且会话标识重复时，翻页无法带 `source_path`（极端情况，已知限制）。

## 交付

- 规格同步：已完成（e78f609）。`mcp-server` 新建（7 个需求、46 个场景），`project-access` 补 3 个需求（共 10 个、51 个场景）；同步前按阶段 5 的建议修订了增量规格（`ping` 措辞、重复句、工具名和会话标识的截断）和 `design.md` D1。
- 规则更新：用户 2026-12-14 审阅草稿后同意按原样应用；`project.md`、`scopes/tauri-backend.md` 已更新（测试数 422、MCP 约束、两个二进制、只读服务不恢复），`manifest record` 后 `verify` 通过。
- PR 描述：`pr-description.md` 已写好，推送和开 PR 时一并给用户看。
- 推送、PR、合并、发布：未做（需用户当次同意）。
- 范围外问题：本任务新记录 I-008（入库遮蔽对紧跟全角标点的密钥不生效，待提交）；I-002、I-003、I-005、I-006、I-007 此前被用户暂缓。推送和 PR 之后请用户逐条决定。
