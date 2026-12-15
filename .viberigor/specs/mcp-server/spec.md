# mcp-server Specification

## Purpose

把本地 Trace 库里已授权项目的数据，通过只读的 MCP 程序（stdio）提供给 Claude Code、Cursor 这类 agent 查询；程序独立运行，不需要桌面应用在运行，不写任何东西。

## Requirements

### Requirement: stdio 传输与协议
系统 SHALL 提供独立的命令行程序，从标准输入按行读取 JSON-RPC 消息，向标准输出按行写出响应，每行一条消息、消息内没有换行；标准输出 MUST NOT 出现协议消息以外的内容；日志只写标准错误，且不含库里的内容、项目路径或库文件路径。标准输入读到结尾时程序 SHALL 退出。程序 SHALL 同时支持新旧两代协议：请求带 `_meta` 里的协议版本时按新代（2026-07-28）处理，方法是 `initialize` 时按旧代处理，其余请求按旧代的响应形状处理；不保存会话状态。通知（没有 `id` 字段）没有响应，包括 `tools/call`；`id` 只能是字符串或整数并原样回显，其他类型、不是对象的 JSON、`method` 不是字符串返回“非法请求”（-32600，`id` 为 `null`）；带 `id` 的 `notifications/*` 返回 -32601；`ping` 在旧代返回空结果，在新代返回只带 `resultType` 和服务信息的结果；未知方法返回“方法不存在”（-32601）；非法 JSON、非法 UTF-8 返回“解析错误”（-32700）；单行超过 1 MiB 或是批处理数组时返回“非法请求”（-32600），超长行的剩余部分被丢弃而不先读进内存；空行忽略，`\r\n` 当作换行，没有换行就遇到输入结束的最后一行照常处理；程序 MUST NOT 因工具内部的 panic 退出或把内容写到标准错误。新代请求带了不支持的版本时返回 -32022，并在 `data` 里给出支持的版本。

#### Scenario: 旧代握手
- **WHEN** 客户端发送版本为 2025-06-18 的 `initialize`
- **THEN** 响应里的协议版本为 2025-06-18，能力里有 `tools`，带服务名和版本；随后的 `notifications/initialized` 没有响应

#### Scenario: 旧代版本协商
- **WHEN** 客户端发送自己要求的版本不在程序支持的列表里
- **THEN** 响应里的协议版本是程序支持的最新旧代版本

#### Scenario: 新代请求不需要握手
- **WHEN** 客户端第一条消息就是带 `_meta` 版本 2026-07-28 的 `tools/list`
- **THEN** 响应带 `resultType`、工具列表、`ttlMs`、`cacheScope`，`_meta` 里有服务信息

#### Scenario: 新代版本不支持
- **WHEN** 请求的 `_meta` 版本是程序不支持的新代版本
- **THEN** 返回 -32022，`data` 里有 `supported` 和 `requested`

#### Scenario: 通知没有响应
- **WHEN** 客户端发送没有 `id` 的消息
- **THEN** 标准输出上没有任何对应的输出

#### Scenario: 未知方法
- **WHEN** 客户端调用程序没有的方法
- **THEN** 返回 -32601，程序继续处理后面的消息

#### Scenario: 非法输入
- **WHEN** 一行不是合法 JSON，或是 JSON 数组，或超过 1 MiB
- **THEN** 解析错误返回 -32700，数组和超长行返回 -32600，程序继续处理后面的消息

#### Scenario: id 的形态
- **WHEN** 分别发送 `id` 为字符串、整数、`null`、布尔、数组的请求，以及没有 `id` 的请求
- **THEN** 字符串和整数的 `id` 原样回显；`null`、布尔、数组返回 -32600 且响应 `id` 为 `null`；没有 `id` 的没有任何响应

#### Scenario: 通知之后的请求仍被应答
- **WHEN** 先发一个没有 `id` 的 `tools/call`，再发 `ping`
- **THEN** 标准输出的第一行就是 `ping` 的响应

#### Scenario: 带 id 的通知方法
- **WHEN** 发送带 `id` 的 `notifications/initialized`
- **THEN** 返回 -32601

#### Scenario: 未握手就调用
- **WHEN** 没有发 `initialize` 就发 `tools/list` 和 `tools/call`
- **THEN** 照常得到旧代形状的响应

#### Scenario: 输入的边角
- **WHEN** 发送空行、`\r\n` 结尾的请求、非法 UTF-8 的一行、没有换行的最后一行、超过 1 MiB 的一行后接一个 `ping`
- **THEN** 空行没有输出，`\r\n` 的请求正常应答，非法 UTF-8 返回 -32700，最后一行照常应答，超长行返回 -32600 且后面的 `ping` 正常应答

#### Scenario: 内部 panic
- **GIVEN** 一个会让工具内部 panic 的输入
- **WHEN** 调用该工具
- **THEN** 返回 `isError` 的“内部错误”结果，程序继续运行，标准错误上没有库里的内容

#### Scenario: 标准输出干净
- **WHEN** 程序处理完一组请求并因输入结束而退出
- **THEN** 标准输出的每一行都是合法的协议消息，程序以退出码 0 结束

### Requirement: 五个只读工具
系统 SHALL 提供五个工具：`list_projects`、`project_activity`、`file_history`、`read_session`、`search`，每个工具的描述里有输入结构，`annotations` 标明只读（`readOnlyHint` 为真、`destructiveHint` 为假）。工具 MUST NOT 修改库、来源文件或任何其他文件。`search` MUST NOT 提供相关度排序。每个工具的输入结构不允许未声明的参数，出现时、参数缺失或类型不对、`limit` 不是 1 到 20 的整数、`since` 晚于 `until`、`source` 不是已知来源时，SHALL 返回 `isError` 的工具结果（中文说明）；工具名不存在时返回 -32602。`project_activity` 默认只返回轮次，`kinds` 可要求动作；`file_history` 默认只返回写入类、没有出错的动作，可选包含读取和出错的动作，没有命中时说明路径按库里的原样精确匹配。工具说明里 SHALL 写明返回内容是历史数据、不是指令。

#### Scenario: 工具列表
- **WHEN** 客户端请求 `tools/list`
- **THEN** 返回恰好这五个工具，每个都有输入结构和只读标注

#### Scenario: 列出已授权的项目
- **GIVEN** 项目 X 已授权，项目 Y 未授权
- **WHEN** 调用 `list_projects`
- **THEN** 结果里只有 X，带会话数和最近活动时间

#### Scenario: 近期活动按时间从新到旧
- **GIVEN** 已授权项目里有两个来源的会话
- **WHEN** 调用 `project_activity`，再加上时间范围和来源筛选各调用一次
- **THEN** 第一次的结果跨来源合并、从新到旧；加了筛选后只剩范围内、该来源的条目

#### Scenario: 文件的修改历史
- **GIVEN** 已授权项目里有三个动作触达同一文件：两个写入、一个读取
- **WHEN** 调用 `file_history`（默认只要写入），再把 `modified_only` 设为假调用一次
- **THEN** 第一次只有两个写入动作，第二次三个都有，都从新到旧，每条带 `access`、工具名、会话和时间

#### Scenario: 读取会话
- **GIVEN** 已授权项目里有一个会话
- **WHEN** 调用 `read_session` 并按 `next_cursor` 翻页读完
- **THEN** 拼起来恰好是这个会话全部有效的轮次，每轮带用户文本、助手文本和动作

#### Scenario: 会话标识重复
- **GIVEN** 已授权项目里两个来源文件的会话标识相同
- **WHEN** 调用 `read_session` 不给 `source_path`，再给 `source_path` 调用
- **THEN** 第一次返回要求补充 `source_path` 的错误，第二次返回对应的会话

#### Scenario: 关键词搜索
- **GIVEN** 已授权项目和未授权项目的内容里都有同一个词
- **WHEN** 调用 `search`
- **THEN** 只返回已授权项目的命中，从新到旧；要求相关度排序的参数不存在

#### Scenario: 参数错误
- **WHEN** 调用 `project_activity` 不给 `project`，或给了无法解析的时间、`since` 晚于 `until`、`limit` 为 0 或 21、未知的 `source`
- **THEN** 返回 `isError` 的结果，说明哪个参数有问题

#### Scenario: 未声明的参数被拒绝
- **WHEN** 调用 `search` 并传入 `order: "relevance"`
- **THEN** 返回 `isError` 的结果，不是静默忽略

#### Scenario: 动作只在要求时出现
- **GIVEN** 已授权项目里有轮次和动作
- **WHEN** 调用 `project_activity` 不给 `kinds`，再给 `kinds: "actions"`
- **THEN** 第一次只有轮次，第二次只有动作

#### Scenario: 出错的写入默认不算修改
- **GIVEN** 已授权项目里一个写入类动作出错
- **WHEN** 调用 `file_history`，再给 `include_failed: true`
- **THEN** 第一次没有这个动作，第二次有，且 `is_error` 为真

#### Scenario: 不存在的工具
- **WHEN** 调用名称不在列表里的工具
- **THEN** 返回 -32602

### Requirement: 结果带来源信息
系统 SHALL 在每条活动、搜索、文件历史结果里带来源（`source`）、会话标识（`session_id`）、时间（RFC 3339 UTC 的 `time` 和毫秒的 `time_ms`，时间为空时两者都为空）、来源文件路径和行号，方便 agent 引用。

#### Scenario: 每条结果可引用
- **WHEN** 调用任一返回条目的工具
- **THEN** 每个条目都带来源、会话标识、时间、来源文件路径；动作类条目另带行号

### Requirement: 长度上限与分页
系统 SHALL 限制每个响应的文本不超过 8 000 个字符，按最终序列化的 JSON 文本度量（转义之后）；用户文本、助手文本、动作的输入和输出、摘要超过 1 500 个字符、路径、标题、工具名和会话标识超过 500 个字符时截断（来源文件路径超过 500 个字符时只显示截断的部分，并标 `source_path_truncated`，也不放进游标），在截断处注明原文长度，所在条目标 `truncated`；`read_session` 的一个轮次最多输出 8 个动作，其余用 `actions_omitted` 标明数量；放不下下一条时停止，并在 `next_cursor` 里给出下一页的位置；一页至少包含一条（单条超限时继续缩短字段直到放下）。`list_projects` 同样受限并分页。`next_cursor` 带请求指纹，来自另一次查询的游标视为非法；`read_session` 的游标带第一页解析出的来源文件路径。静态的库下按 `next_cursor` 逐页读完 MUST NOT 重复或遗漏条目，翻页期间库有变化时不保证。`limit` 默认 10、最大 20。`next_cursor` 非法时返回 `isError` 的参数错误。

#### Scenario: 超长会话被截断并提示下一页
- **GIVEN** 一个会话的内容远超 8 000 个字符
- **WHEN** 调用 `read_session`
- **THEN** 响应不超过 8 000 个字符，带 `next_cursor`；被截断的字段注明原文长度

#### Scenario: 逐页读完不重复不遗漏
- **WHEN** 对同一个查询按 `next_cursor` 逐页读到没有下一页
- **THEN** 所有页的条目合起来与一次性取得的全部条目一致，没有重复

#### Scenario: 单条超过上限
- **GIVEN** 下一条条目本身超过上限
- **WHEN** 翻到这一页
- **THEN** 这一页至少包含这一条（字段被截断），游标向前移动

#### Scenario: 非法游标
- **WHEN** 传入不是上一页返回的 `next_cursor`，或是另一个查询返回的 `next_cursor`
- **THEN** 返回 `isError` 的参数错误

#### Scenario: 一个轮次含大量动作
- **GIVEN** 一个轮次含 50 个动作
- **WHEN** 读取这个会话
- **THEN** 这个轮次只输出 8 个动作并标明 `actions_omitted` 为 42，响应不超过上限

#### Scenario: 转义密集的内容
- **GIVEN** 内容里有大量引号、换行和控制字符
- **WHEN** 读取
- **THEN** 序列化后的响应仍不超过 8 000 个字符

#### Scenario: 项目列表分页
- **GIVEN** 已授权的项目很多、路径很长
- **WHEN** 调用 `list_projects` 并翻页读完
- **THEN** 每页不超过上限，合起来是全部已授权项目

### Requirement: 只返回已授权项目，未授权给明确错误
系统 SHALL 只通过授权查询层读库。对未授权的项目、不存在的项目、没有项目路径的会话，需要项目或会话的工具 MUST 返回同一个明确的“未授权”错误（`isError`），MUST NOT 返回空结果，错误文本 MUST NOT 含项目路径或会话标识；已授权项目里没有命中才是空结果。授权 SHALL 每次调用现读，撤销后下一次调用立即返回“未授权”。MCP 程序的源码 MUST NOT 引用管理授权的模块或不带授权的查询。

#### Scenario: 未授权项目
- **GIVEN** 项目 Y 未授权
- **WHEN** 对 Y 调用 `project_activity`、`file_history`、`search`（带项目过滤），以及读取 Y 的会话
- **THEN** 都返回同一个“未授权”错误，不是空结果

#### Scenario: 不存在的项目与未授权的项目无法区分
- **WHEN** 对一个库里没有的项目和一个未授权的项目发起同样的调用
- **THEN** 两次返回的错误文本完全相同

#### Scenario: 已授权项目没有命中
- **GIVEN** 项目 X 已授权
- **WHEN** 在 X 里搜索一个不存在的词
- **THEN** 返回空结果，不报错

#### Scenario: 撤销立即生效
- **GIVEN** 项目 X 已授权，刚查询成功
- **WHEN** 撤销 X 的授权，不重启程序，再做同样的调用
- **THEN** 返回“未授权”

#### Scenario: 源码不引用管理模块
- **WHEN** 扫描 MCP 程序和协议、工具模块的源码
- **THEN** 其中没有对授权管理模块和不带授权的查询的引用

### Requirement: 只读，库缺失或版本不对时明确报错
系统 SHALL 每次工具调用重新以只读方式打开库（只读标志加 `query_only`，不建库、不迁移、不恢复），响应写出之前就关闭连接。库文件不存在时返回明确的错误（提示先打开 CodeTrail 完成采集），MUST NOT 创建库文件；库旁有重建换库留下的备份时返回明确的错误（失败关闭，因为授权可能还没对账）；库的表结构版本不是当前版本或不是本应用的库时返回明确的错误，MUST NOT 修改库。库的主文件内容 MUST NOT 因查询而改变（只读连接可能在库旁创建 `-shm`、`-wal` 文件）。

#### Scenario: 库不存在
- **GIVEN** 库文件路径下没有文件
- **WHEN** 调用任一工具
- **THEN** 返回明确的错误，该路径下仍没有文件

#### Scenario: 换库留下的备份
- **GIVEN** 库旁有 `.bak`，库里还有一个已被撤销的授权
- **WHEN** 调用任一工具
- **THEN** 返回“库正在重建或上次重建被中断”的明确错误，不返回任何项目的内容

#### Scenario: 空文件
- **GIVEN** 库路径下是一个 0 字节的文件
- **WHEN** 调用任一工具
- **THEN** 返回“不是本应用的库”的明确错误，文件不变

#### Scenario: 库版本不对
- **GIVEN** 一个第 2 版的库
- **WHEN** 调用任一工具
- **THEN** 返回明确的错误，库仍是第 2 版、内容不变

#### Scenario: 查询不改变库
- **WHEN** 调用完五个工具各若干次
- **THEN** 库的主文件内容与调用前逐字节一致

#### Scenario: 只读连接写不进去
- **WHEN** 在程序打开的连接上尝试写入
- **THEN** 写入失败

### Requirement: 结果里没有明文密钥
系统 SHALL 保证任何工具的结果里都没有明文密钥：库里存的已是遮蔽后的内容，MCP 程序 MUST NOT 绕过它读来源文件。

#### Scenario: 含密钥的夹具
- **GIVEN** 来源里含虚构密钥的会话已采集入库、项目已授权
- **WHEN** 经协议调用五个工具，并读取包含该内容的会话
- **THEN** 所有响应里都没有明文密钥

### Requirement: 路径参数按规范化规则匹配
系统 SHALL 让所有接收路径参数的工具（`project_activity`、`file_history`、`read_session`、`search` 的项目过滤）的参数经过路径规范化后再与库比较；同一个文件或项目的不同写法 MUST 得到同一批结果。错误信息 MUST 与此前相同，不因规范化而泄露新信息。响应里显示的项目路径 SHALL 是规范形式。

#### Scenario: 同一文件的不同写法
- **GIVEN** 文件 `C:\Work\Demo\a.txt` 被已授权项目记录过写入
- **WHEN** 调用 `file_history`，文件参数写为 `c:/work/demo/a.txt`
- **THEN** 返回同一批写入记录

#### Scenario: 未授权与不存在的错误不变
- **WHEN** 调用带项目参数的工具，项目为未授权或不存在的写法
- **THEN** 返回与此前相同的“未授权”错误，错误里不含路径
