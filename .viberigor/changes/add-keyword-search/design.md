# Design

## Context

- N2 的本地 Trace 库是第 1 版（`PRAGMA user_version = 1`）：五张内容表、`canonical_turns` 和 `canonical_actions` 两个视图。所有写入都在 `store::ingest` 里：
  - 每个文件一个事务，先 `DELETE FROM sessions WHERE file_id = ?`，靠级联删掉子行，再重写。
  - 每次采集结束后，`recompute_canonical` 重算有效份，只改值有变化的行。采集中途出错时也会先重算再返回（N2 审查修复）。
  - 删除并重建先写 `trace.db.rebuild`，完整成功后再换库。
- 内容表里的文本已经在入库前遮蔽过。
- `schema::open` 先读版本，比应用新就拒绝；第 0 版建表。N2 的设计 D3 定下：以后的表结构只原地迁移，不删库重建，因为来源可能已被清理，库里的历史是唯一副本。
- **用户本机的数据**（2026-12-13 只读统计，只看数字）：
  - 库 154 MiB；有效轮次 2231 个，动作约 24.5k 个。
  - 有效份的文本约 86 MiB：轮次 5.6 MiB，动作参数约 26 MiB，动作输出约 54 MiB（命令输出 30 MiB，读文件输出 13.8 MiB）。
- **FTS5 的事实**：
  - 依据官方文档 https://www.sqlite.org/fts5.html ，并在本机锁定版本的 rusqlite 0.31 上实测；bundled SQLite 是 3.45.0，构建时开了 FTS5。
  - 实测确认：
    - trigram 分词器能匹配中文、函数名、带反斜杠的 Windows 路径和报错码，不区分大小写。
    - 少于 3 个字的 MATCH 不报错，只返回空。
    - `content='', contentless_delete=1` 可以按 rowid 直接删除，但读不回列值，`snippet()` 返回 NULL；`bm25()` 可用。
    - FTS5 删除索引行的代价很高，与表类型无关：用高熵的虚构文本（含十六进制标识）实测，release 构建下无内容表、普通表、外部内容表删 5.4k 行分别约 1.5 s、2.7 s、2.7 s；工程评审的实验里经级联逐行删 11k 个单元约 21 s，同样的内容不带索引只要 0.2 s。`'delete-all'` 清空整个索引只要零点几秒。
    - `integrity-check` 通过。
    - 内置的 `json_tree` 能取出 JSON 里反转义后的字符串。
  - 文档写明：
    - 外部内容表删除索引行时必须先删、并提供原来的值；
    - 短语用双引号括起，内部的双引号写两遍；trigram 的短语按子串匹配；
    - `bm25` 越小越相关。
- **索引体积**：在用户的数据上实测 trigram 索引约为文本的 2.2 倍。
  - 只读打开库，索引建在 scratch 临时目录，量完删除。
  - 结果：所有行 +267 MiB；只索引有效份 +186 MiB；再去掉读文件输出 +158 MiB；每条输出截到 32 KiB 只省 2.7 MiB。
  - 用户 2026-12-13 选了“只索引有效份”。
- **引用的经验**（`archive/2026-12-12-add-local-trace-store/knowledge.md`）：
  - 每个任务后跑全量测试。N2 的端到端测试把整个 `tests/fixtures/claude_code/` 当作会话根目录，并断言正好 11 个文件；`temp_projects_root` 只跳过了 `store/`。所以检索用的虚构会话不放进 fixture 目录，而是在测试运行时生成到临时目录，做法同 N2 的密钥测试。
  - 测试优先级规则的某一级时，让后面各级给出相反的答案。适用于排序：相关度相同时按时间、再按自然键（D5）。
  - “成功后才替换”的操作要算上部分失败，并考虑中断后的恢复。适用于迁移：迁移在一个事务里，失败就整体回滚。

## Goals / Non-Goals

**Goals:**

- 表结构第 2 版：检索单元表、trigram 全文索引、检索文本视图；第 1 版原地迁移，失败不改动库。
- 索引只覆盖有效份，与内容和有效份保持同步：文件改写、有效份变化、来源被删除、重建之后都正确。
- `store::search` 提供关键词检索和结构化查询两个只读函数，支持过滤、排序、分页，返回 N7 需要的字段。
- 冒烟运行量出迁移、建索引的耗时、库的大小和固定查询词的效果。

**Non-Goals:**

- Tauri 命令、界面、MCP（N7、N8）。
- 项目路径规范化（N5）。按项目和文件路径过滤，暂时按原始字符串完全匹配。
- 权限过滤（N6）。
- 语义检索、向量索引（只保证检索单元有稳定 id，可以以后挂上）。
- 查询语法（OR、NOT、前缀、引号短语）：用户输入一律当作若干个按空白分开的字面词。

## Impact Analysis

- **Direct changes**:
  - `src-tauri/src/store/schema.rs`：`DB_VERSION = 2`；新增 `SCHEMA_V2`（只含新增对象）和迁移；`open` 对第 0 版执行 V1 再 V2，对第 1 版执行 V2。
  - `src-tauri/src/store/ingest.rs`：在 `recompute_canonical` 之后、同一个事务里调用索引同步。
  - 新增 `src-tauri/src/store/search_index.rs`：索引同步，以及检索文本的唯一定义。
  - 新增 `src-tauri/src/store/search.rs`：两个查询函数和结果类型。
  - `src-tauri/src/store/mod.rs`：声明模块。
  - 测试里运行时生成的虚构会话：不新增 fixture 文件，原因见 Context。
- **Upstream / downstream and interfaces**:
  - 上游：采集流程不变，只多一步同步。
  - 下游：N7、N8 调用 `store::search`。这次不定命令和 MCP 的接口，`search` 的 Rust 类型就是给它们的契约，用 `serde::Serialize` 方便以后直接返回。
  - `main.rs` 和前端不变。
- **Existing data and state**:
  - 用户本机的 `trace.db` 在新版本第一次打开时从第 1 版迁移到第 2 版，库预计从约 154 MiB 增到约 340 MiB。
  - 迁移在一个事务里，WAL 会临时涨到与新增数据相当（约 200 MiB），checkpoint 后按现有的 `journal_size_limit` 截回 64 MiB。
  - 迁移后旧版本的应用会拒绝打开这个库（“库的版本比应用新”）。

## Decisions

### D1 检索单元表 + 无内容的 FTS5 索引 + 检索文本视图

- **决定**：在 `SCHEMA_V2` 里新增：

  ```sql
  CREATE TABLE search_units (
      id INTEGER PRIMARY KEY AUTOINCREMENT,
      kind TEXT NOT NULL CHECK (kind IN ('turn', 'action')),
      turn_id INTEGER UNIQUE,
      action_id INTEGER UNIQUE,
      ident TEXT,
      body_hash INTEGER,
      CHECK ((kind = 'turn' AND turn_id IS NOT NULL AND action_id IS NULL)
          OR (kind = 'action' AND action_id IS NOT NULL AND turn_id IS NULL))
  );
  CREATE VIRTUAL TABLE search_fts USING fts5(body, tokenize = 'trigram', content = '', contentless_delete = 1);
  CREATE VIEW search_unit_bodies AS ...;  -- 见 D2
  ```

  - `turn_id`、`action_id` **不声明外键、不挂触发器**：删除内容时不连带删除检索单元和索引行，索引的增删全部集中在 D3 的同步里做。
  - 不会指错行：N2 的轮次表和动作表的主键都是 `AUTOINCREMENT`，删掉的 id 不会分给新行，所以目标已被删除的单元只会“找不到目标”，不会指到别的内容上。
  - 两个 `UNIQUE` 约束自带索引，同步时按它们反连接。
  - `ident` 是目标的跨文件身份：轮次是 `source`、`char(31)`、`record_id` 拼成的串（`record_id` 为空时为空），动作是 `source`、`char(31)`、`call_id`。`body_hash` 是建单元时检索文本的 64 位 FNV-1a 哈希。两列只供 D3 的复用使用。
  - `search_fts` 的 rowid 就是 `search_units.id`，同样 `AUTOINCREMENT`、不复用。同一文件重新采集时，内容没变的轮次和动作沿用原来的单元 id（D3 第 3 步），变了的得到新的 id；执行 D8 的降级会清掉 `sqlite_sequence` 里的计数，再升级后 id 从 1 重新分配。这两点写进 `trace-schema.md`。
- **理由**：
  - 无内容表不存原文，比外部内容表或普通 FTS 表少存一份约 86 MiB 的文本。
  - `contentless_delete=1` 只需要 rowid 就能删除，不需要原来的值。
  - FTS5 逐行删除很慢（见 Context），三种表都一样。如果靠外键级联加触发器同步，每次重新采集文件都要逐行删除，版本升级导致全量重采时会慢到几分钟，而且删多少无法预先决定。集中到同步里，就能在要删的很多时改成清空索引后整体重建（D3）。
  - 内容表完全不变，以后重建检索单元或挂向量索引都只动这三个对象。
- **备选**：
  - 外键级联 + `AFTER DELETE` 触发器：库保证索引随内容删除，实测成立，但删除代价无法控制（评审 W1）。
  - 外部内容表，以视图作内容：可以用 `snippet()`，但删除时必须先删索引、提供原来的值，与 N2 先删会话、靠级联删子行的顺序对不上；删除同样慢。
  - 普通 FTS 表：多存一份文本，多出约 86 MiB，删除同样慢。

### D2 检索文本只在一处定义

- **决定**：视图 `search_unit_bodies(id, body)` 是检索文本的唯一定义。建索引、短查询的子串匹配、命中片段都从它取。
  - 轮次：`用户文本 + 换行 + 助手文本`，空值当空串。
  - 动作：`工具名 + 换行 + 参数里所有字符串值（json_tree 的 type = 'text'，用 `group_concat(value, char(10) ORDER BY id)` 按出现顺序连接，SQLite 3.44 起支持）+ 换行 + 输出`。
    - 参数取字符串值而不用原始 JSON 文本，是因为原始 JSON 里 Windows 路径的反斜杠是转义过的（`D:\\a\\b`），直接索引会让 `D:\a\b` 搜不到。
    - 键名不进检索文本，避免 `file_path`、`command` 这类键名命中所有动作。
    - 参数不是合法 JSON 时（`json_valid` 为假）只用原文。N2 写入的参数都是合法 JSON，这只是兜底。
- **理由**：三处用同一段文本，索引搜得到的，短查询和片段也一定对得上。
- **备选**：在 Rust 里拼文本再插入索引：建索引快一点，但短查询要在 SQL 里扫描，文本定义就会分成两份。

### D3 只索引有效份，同步集中在重算之后

- **决定**：新增 `search_index::refresh(tx)`，在 `ingest_files_into` 里紧跟 `recompute_canonical`、在同一个事务里执行；迁移（D4）也调用它。步骤：
  1. **找出过期的单元**：目标行不存在或已不是有效份的单元，写法是 `NOT EXISTS (SELECT 1 FROM turns t WHERE t.id = u.turn_id AND t.is_canonical = 1)`（动作同理）。这样目标被删掉的和目标变成非有效份的都算在内。
  2. **建新单元**：为还没有检索单元的有效轮次和有效动作新建单元，`kind` 按来源表填，`ident` 按 D1 拼。读出这些新单元（id 大于这一步之前的最大 id，表为空时取 0）的检索文本，算出 `body_hash`。
  3. **复用**：新单元与某个过期单元的 `kind`、`ident`、`body_hash` 都相同（`ident` 不为空）时，把过期单元改指到新单元的目标，删掉新单元；这个过期单元不再过期，它的索引行原样保留。一个过期单元最多被复用一次。
  4. **决定删除方式**：剩下的过期单元达到全部单元的四分之一（且不少于 1000 个）时，**整体重建**：`INSERT INTO search_fts(search_fts) VALUES('delete-all')`，删掉剩下的过期单元，把全部单元的检索文本重新写进索引。否则**逐个删除**：按 rowid 从 `search_fts` 删掉剩下的过期单元的索引行，再删掉这些单元，然后只把第 2 步里没被复用的新单元写进索引。
- **理由**：
  - 用户选了“只索引有效份”。
  - 复用（2026-12-14 冒烟后加入）：N2 对变化过的文件整份重写，轮次和动作全部换新 id。不复用时，一个正在使用、每次都在变长的会话文件，每次采集都要把整份重新分词写进索引。冒烟实测每个单元约 16 ms，单元最多的文件要 57 s；虚构数据拆开计时，代价主要在写索引（分词）和建单元，逐行删除不是瓶颈。按跨文件身份而不是行号匹配，有效份从复制换到原会话时也能复用。哈希只和同一身份的旧文本比较，64 位碰撞可以不计；碰撞的后果是这一个单元仍按旧文本被搜到，直到它下次变化。
  - 所有的删除都在这里决定。重采少量文件时逐个删，代价与改动量成正比；解析器或遮蔽规则升级导致全量重采时，清空重建比逐行删除快得多（评审的实验：11k 个单元逐行删约 21 s，整体建索引约 7 s）。四分之一这个阈值按这两个实测值定，冒烟时复核。
  - 对比后补齐：每次采集都把单元补齐到与有效份一一对应，可以重复执行。上次采集在文件之间中断、留下没有单元的有效行或指向已删内容的单元，下一次都会补齐。
  - 单元在、索引行缺失的情况，这里不检测。它只会因为同步事务被打断而出现，而事务是原子的。测试另用 `search_fts_docsize` 核对单元和索引行一一对应。
  - 没有变化时第 2 到 4 步都是空操作，库不写入。但第 1、2 步要扫一遍全部单元和有效行：评审实测 11k 个单元约 0.3–0.4 s，用户的数据约 27k 个单元，估计每次采集多 1 s 左右。
  - 放在重算的事务里：采集中途出错的路径（N2 审查修复）也会同步。
  - 每个文件写入和同步之间，库里会短暂存在过期单元。查询都要求目标是有效份（D5），所以它们不会出现在结果里。
- **备选**：
  - 外键级联 + 触发器（见 D1）。
  - 在 `write_session` 里逐行插入索引：但新写入的行先是有效的，重算后才确定，会多插再删。
  - 索引所有行、查询时过滤：用户没有选，多 81 MiB。
  - 不复用、接受重采代价：正在使用的会话每次采集多几十秒，而且随会话变长，用户选了复用。
  - 按来源路径和行号匹配：有效份换文件时匹配不上；哈希改用 SQL 算：SQLite 没有内置哈希函数，注册自定义函数要打开 rusqlite 的 `functions` 特性，只读的下游也得注册。

### D4 迁移与新建共用一段 SQL

- **决定**：
  - `SCHEMA_V1` 原样保留，新增 `SCHEMA_V2`，只含 D1 的新对象。
  - `open` 的分支：
    - 第 0 版（新库）：一个事务里执行 `SCHEMA_V1`、`SCHEMA_V2`，设版本 2。
    - 第 1 版：一个事务里执行 `SCHEMA_V2`、`search_index::refresh`（为全部有效份建单元和索引），设版本 2。
    - 第 2 版：不动。
    - 更高：拒绝，不改动库（不变）。
  - 迁移失败时事务回滚，库仍是第 1 版、内容不变，返回 `StoreError`，文案是“库升级失败，原来的库没有改动: …”。这次采集整次失败，下次启动或手动采集时重试。
- **理由**：
  - 新库和迁移出来的库结构一定相同，有测试比较两者的 `sqlite_master`。
  - SQLite 的 DDL 可以放进事务，整个迁移是原子的，中断（进程被结束、断电）也等于没开始。不需要另存备份文件，所以写入范围不变。
- **备选**：迁移前复制一份 `trace.db.v1`：要多一个写入的文件名，改写入范围的规则；而且事务已经保证原子性。

### D5 查询接口

- **决定**：`store::search` 对外提供：

  ```rust
  pub enum UnitKinds { Both, Turns, Actions }
  pub enum SearchOrder { Relevance, Newest, Oldest }
  pub struct SearchFilter {
      pub project_path: Option<String>, pub source: Option<String>,
      pub from_ms: Option<i64>, pub to_ms: Option<i64>,     // 半开区间 [from, to)
      pub file_path: Option<String>, pub kinds: UnitKinds,
  }
  pub struct Page { pub offset: u32, pub limit: u32 }      // limit 取 1..=100，越界按边界值处理
  pub struct SearchHit {
      pub unit_id: i64, pub kind: String /* turn | action */, pub source: String,
      pub session_id: String /* source_session_id */, pub project_path: Option<String>,
      pub source_path: String, pub source_line: Option<i64>,
      pub turn_index: i64, pub action_index: Option<i64>, pub tool_name: Option<String>,
      pub time_ms: Option<i64>, pub snippet: String,
  }
  pub struct SearchPage { pub hits: Vec<SearchHit>, pub next_offset: Option<u32> }
  pub fn search(conn: &Connection, text: &str, filter: &SearchFilter, order: SearchOrder, page: Page) -> Result<SearchPage, StoreError>;
  pub fn list(conn: &Connection, filter: &SearchFilter, order: SearchOrder, page: Page) -> Result<SearchPage, StoreError>;
  ```

  - **只读**：两个函数都从 `search_units` 出发，并且再连接目标行、要求 `is_canonical = 1`，所以只会看到有效份，同步之前的过期单元也不会出现。
  - **单元的时间**：
    - 轮次取 `turns.started_at_ms`；
    - 动作取 `actions.started_at_ms`，为空时取所在轮次的开始时间。
    - 时间为空的单元在设了时间过滤时被排除，排序时排在最后。
  - **过滤**：
    - `project_path`、`source` 按 `sessions` 的列完全匹配；
    - `file_path`：
      - 动作单元要求该动作有一条触达路径完全等于它；
      - 轮次单元要求该轮次里有这样的动作；
    - `kinds` 限定单元类型。
  - **排序**：
    - `Relevance` 按 `bm25` 升序；
    - `Newest`、`Oldest` 按单元时间；
    - 平局再按自然键定序：单元时间、来源文件路径、来源行号、`kind`（轮次在前）、动作在轮次里的位置，最后才是 `unit_id`。
    - 自然键在重建前后不变，所以同样的查询在重建前后得到同样顺序的结果；`unit_id` 只在两条记录的自然键也完全相同时起作用。
    - `list` 没有相关度，传 `Relevance` 时按 `Newest`。
  - **分页**：多取一条判断是否还有下一页，有就给出 `next_offset`。在两次采集之间翻页，结果不重不漏；翻页过程中库被采集更新，不做保证（写进文档）。
- **理由**：
  - N7 要列近期活动（`list` 加时间、项目过滤），要文件的修改历史（`list` 加 `file_path`、`Actions`），要关键词搜索（`search`）。N8 的时间线也能用 `list`。
  - 分页大小有上限，避免一次返回太多内容占满 agent 的上下文。
- **备选**：按会话返回（会话列表）：N7 引用时需要精确到轮次或动作，会话列表可以在 N7 里由单元结果聚合。

### D6 关键词的切分、短词和命中片段

- **决定**：
  - **切分**：查询按 Unicode 空白切成词，去重。词的长度按字符数（`chars().count()`）算，不按字节：两个汉字是 2 个字，走短词路径。
    - 去掉空白后为空时返回错误“查询为空”。
    - 超过 8 个词，或总长超过 200 个字符时，返回错误“查询太长”。
  - **全部满足**：所有词都要出现在同一个单元的检索文本里，按子串匹配。
  - **长词**：3 个字及以上的词组成 FTS 查询 `"词1" "词2"`，词里的 `"` 写成 `""`，交给 `search_fts MATCH`。用户的输入只当作字面短语，不会被解释成 FTS 语法。
  - **短词**：少于 3 个字的词，对 `search_unit_bodies.body` 用 `instr(lower(body), lower(词)) > 0` 过滤。
    - 有长词时，只在 FTS 的候选里过滤；
    - 全是短词时，扫描全部检索单元。
    - 不用 `LIKE`，免得 `%`、`_` 要转义。
  - **大小写**：trigram 默认按 Unicode 规则不区分大小写，`lower()` 只处理 ASCII。所以英文两侧一致；非 ASCII 字母（西里尔字母等）的大小写在短词路径上要完全一致才命中，写进文档。
  - **排序**：有长词时可以按相关度排；全是短词时没有相关度，`Relevance` 退回 `Newest`。
  - **命中片段**：在 Rust 里从检索文本中找到第一个出现的查询词，按字符截取它前后各 40 个字，两头被截断时加“…”，换行替换成空格。
    - 先按 ASCII 不分大小写查找；找不到时，逐个字符做 Unicode 小写后再查找，并映射回原文的字符位置，因为小写可能改变长度。这样 trigram 按 Unicode 大小写命中的结果（如 `ПРИВЕТ` 搜 `привет`），片段里也有命中的词。
    - 仍然找不到时取检索文本开头。这只在 trigram 与 Rust 的大小写规则不一致的极少数字符上发生。
    - `list` 的片段取检索文本开头的 120 个字。
    - 检索文本已经遮蔽过，片段里也没有按规则能识别的密钥。
- **理由**：
  - trigram 对少于 3 个字的词不返回结果。用户确认这时退回子串匹配，中文两个字的词（“密钥”“报错”）很常见。
  - 无内容表的 `snippet()` 不可用，所以片段自己截取，取自同一段检索文本。
- **备选**：只给“查询太短”的提示（用户没有选）；用 FTS5 的 `detail=column` 缩小索引（官方文档写明这样短语里就不能有超过 3 个字的词，不适用）。

### D7 冒烟运行

- **决定**：新增 `#[ignore]` 测试 `store::search::tests::smoke_search_real_sessions`，设 `CODETRAIL_SMOKE=1` 才运行，只输出 `smoke-search:` 开头的数字行。步骤：
  1. 用 N2 的写入代码把本机会话目录采集进临时目录里的库，并把它降成第 1 版（用 D8 的降级 SQL，等价于旧版本应用写出的库）。
  2. 计时迁移到第 2 版，记录迁移前后的库大小（checkpoint 之后）。
  3. 对固定的通用查询词，记录命中数（第一页之外用 `COUNT` 统计）和耗时：长词如 `error`、`function`、`.rs`、`src/`、`cargo test`、`错误`+`信息`（两个短词）；短词如 `报错`、`密钥`、`fn`。
  4. 再做一次增量采集，记录耗时，检查没有变化的文件不改变索引的行数。
  5. 把最大的那个会话文件记为已变化（改库里记录的大小），再采集一次，记录耗时和逐个删除的单元数。
  6. 把全部文件的 `mask_version` 改成旧值，模拟规则升级后的全量重采，记录耗时，确认走的是整体重建。
  7. 跑 `integrity-check`，删除临时目录。
- **理由**：用真实数据验证 trigram 的效果、迁移耗时和体积（需求文档第 10 节第 7 条），做法与 N2 的冒烟一致，用户已同意。查询词是通用词，不取自会话内容。

### D8 回退：降级 SQL

- **决定**：在 `schema.rs` 里提供 `pub(crate) const DOWNGRADE_V2_TO_V1`：

  ```sql
  BEGIN;
  DROP VIEW search_unit_bodies;
  DROP TABLE search_fts;
  DROP TABLE search_units;
  PRAGMA user_version = 1;
  COMMIT;
  ```

  - 有测试验证：迁移后的库执行它之后，`sqlite_master`（type、name、sql）与新建的第 1 版库相同，内容表的数据不变。
  - 删除 FTS5 虚拟表要先加载它，所以执行它的 SQLite 必须支持 trigram 和 `contentless_delete`，即 3.43 及以上；放在事务里，中途失败不会留下降一半的库。
  - 降级后空页不回收，文件大小不变；要缩小可以再执行 `VACUUM`。
  - 冒烟测试也用它造第 1 版库。
- **理由**：旧版本应用打不开第 2 版的库。回退时执行这段 SQL 就能保住库里的历史，不用删库重新采集，来源已被清理的会话不会丢。

## Compatibility

- 内容表、视图和它们的含义不变。`trace-store` 的其他行为不变，`Settings` 和 16 个命令不变。
- 新版本应用打开第 1 版的库会自动迁移。第 2 版的库，旧版本应用会拒绝打开。回退见 Rollback。
- `IngestReport` 的字段不变。迁移失败通过 `error` 返回，设置页照常显示。
- N7 的只读程序以后要求库版本为 2；更高的版本照旧拒绝。
- 现在唯一的打开函数 `schema::open` 会建表、迁移。`search`、`list` 只接受连接、自己不写库；N7 接入前需要一个只读、不迁移的打开方式，留给 N7。两个进程同时打开第 1 版的库时，后一个可能报“库升级失败”（库不会损坏）；应用内采集是串行的，N7 加只读打开时再处理（阶段 5 审查 S2）。
- 开发中间版本（任务 2.3 之前的提交）写出的第 2 版库，检索单元表没有 `ident`、`body_hash`。`schema::open` 发现时在一个事务里删掉三个检索对象、按现在的结构重建；内容表不动，失败时回滚（阶段 5 审查 W2）。

## Regression Scope

- 全量 `cargo test`：N2 的全部 `store` 测试，特别是重建、换库中断的恢复、中途出错仍重算、重算只写变化行（`recompute_without_changes_writes_no_rows` 要扩展为同步也不写：虚拟表上挂不了触发器，用 `PRAGMA wal_checkpoint(PASSIVE)` 返回的帧数为 0 断言），以及端到端测试。
- `trace::claude_code` 的 fixture 发现测试和 N2 的端到端测试：fixture 目录没有新增文件，它们的文件数不变。
- 会因版本号变化而失败、要在 CP1 修改的现有测试：
  - `schema.rs` 的 `newer_db_version_is_refused_without_changes`，以及 `ingest.rs` 的 `rebuild_refuses_a_newer_database`、`interrupted_swap_is_restored_before_rebuild`：它们把 2 当作“比应用新”的版本。改为 `DB_VERSION + 1`，不再写死数字。
  - `schema.rs` 的 `new_db_uses_wal_version_1_and_foreign_keys`、`reopening_existing_db_keeps_tables`：断言版本为 1，改为 `DB_VERSION`。
  - `every_foreign_key_child_column_is_indexed` 不受影响：新表不声明外键。
- `security` 的遮蔽测试，以及 N2 的“库里没有明文密钥”测试：后者只遍历声明为 TEXT 的列，FTS 的影子表不在其中，对索引没有证明力。索引另由检索测试证明：搜密钥原文没有结果，`search_unit_bodies` 里也找不到它。
- 前端 `npm test`、lint、build。前端不改，确认不受影响。
- 冒烟运行。

## Rollback

- 代码：还原本任务的提交。
- 数据（已经迁移的库）：在旧版本应用启动之前执行 D8 的降级 SQL，库回到第 1 版、内容不变。
  - 例如用 `sqlite3` 命令行打开 `%LOCALAPPDATA%\com.codetrail.app\trace.db`，粘贴执行。
  - 验证方式：任务里有测试证明降级后的结构与新建的第 1 版相同、内容不变。
- 不执行降级时，旧版本应用会报“库的版本比应用新”。这时只能删库重新采集，来源已被清理的历史会丢失。
- 迁移本身失败不需要回退：事务回滚，库仍是第 1 版。

## Checkpoints

- **CP1 第 2 版与迁移**：`SCHEMA_V2`、检索文本视图、迁移、降级 SQL、`search_index::refresh`（D1–D4、D8）。
  - 验证：新库与迁移库结构相同；迁移后内容不变、每个有效份都有单元和索引；注入失败时回滚为第 1 版；降级后与第 1 版相同；更新的版本被拒绝。
  - 注入迁移失败的方法：在第 1 版的测试库里预先建一张名为 `search_unit_bodies` 的表。`SCHEMA_V2` 最后才建这个视图，失败时检索单元表和 FTS 表都已建出，能证明它们一起回滚。断言迁移前后 `sqlite_master`、`user_version` 和内容表完全相同，没有 `search_fts_*` 影子表。
  - 同步的两种删除方式各测一次：少量过期时逐个删，大量过期时整体重建。两种之后都核对单元与有效份一一对应、索引行数（`search_fts_docsize`）等于单元数。
- **CP2 同步**：在采集里接入同步（D3）。
  - 验证：文件改写、有效份变化、来源删除、重建、中途出错之后，单元与有效份一一对应，`integrity-check` 通过；没有变化时不写；库里和索引里都没有密钥原文。
- **CP3 查询与收尾**：`store::search` 与 fixture（D5、D6）、冒烟运行（D7）、`trace-schema.md` 等文档更新、全量回归。

## Risks / Trade-offs

- [库变大：约 154 → 340 MiB，并随使用增长] → 用户已在三种方案里选了中间那种。冒烟实测并记录。以后的“空间管理”（需求文档 9.1）可以按来源或项目清理。
- [迁移在后台启动采集里一次做完，约半分钟到一分钟] → 设置页这期间显示“正在采集”。冒烟记录实际耗时。
- [FTS5 逐行删除慢：重采一个几千单元的活跃会话要多花几秒] → D3 按过期比例选择逐个删或整体重建；冒烟记录重采最大文件和全量重采的耗时，阈值按实测调整。
- [每次采集的同步要扫一遍全部单元，约 1 s] → 冒烟记录。变慢了再改成只检查本次写过的文件。
- [迁移时 WAL 临时涨到约 200 MiB] → checkpoint 后按 `journal_size_limit` 截回。需要的磁盘空间写进变更说明。
- [短词路径要扫描全部检索单元，每行都要现算检索文本（含 `json_tree`）] → 冒烟记录耗时。慢到不能接受时，再给短词加缓存或改成存一份检索文本（要回到用户做过的体积取舍）。
- [索引和有效份不同步] → 同步是幂等的补齐，每次采集都执行，过期单元按“目标不存在或不是有效份”找，外键关闭时删掉的内容也能清掉；查询再要求目标是有效份。测试在各条路径之后核对单元、索引行与有效份一一对应，并跑 `integrity-check`。
- [查询词被当作 FTS 语法注入] → 每个长词都包成双引号短语、内部引号转义。测试覆盖带引号、括号、`AND`、`*` 的输入。
- [`lower()` 只处理 ASCII，短词路径对非 ASCII 字母的大小写不敏感性与 trigram 不一致] → 记为已知局限，影响西里尔字母等少见情况，中文不受影响。片段按 D6 的两级查找保证包含命中词。
- [按原始路径完全匹配：Windows 下大小写或斜杠不同就搜不到] → N5 统一路径规范化后改为按规范化的值匹配。

## 工程评审记录

2026-12-13 由独立的子 agent 只读评审：只给它 proposal、design、规格变更和相关代码的位置，不给本人的结论。它在仓库外的临时 crate 里，用锁定版本的 rusqlite（SQLite 3.45.0）和虚构数据实测了部分行为，没有读取用户的本地数据。没有 C 级意见。

| 意见 | 处理 |
|---|---|
| W1 FTS5 逐行删除很慢：经级联删 11k 个单元约 41 s（不带索引 0.2 s），全量重采会要几分钟；冒烟测不到 | 复核属实：release 构建下 20.9 s；另测普通表、外部内容表删除同样慢，代价来自 FTS5 本身。D1 去掉外键和触发器，D3 集中删除，过期单元多时清空整体重建；D7 加重采最大文件、全量重采两项 |
| W2 有 5 个现有测试会因版本号变成 2 而失败 | 采纳。Regression Scope 列出，改用 `DB_VERSION + 1`、`DB_VERSION`。外键计数测试因新表不声明外键而不受影响 |
| W3 重建后 id 重排，“平局按 id 定序”与“重建后同样的结果”冲突 | 采纳。D5 平局按自然键定序，规格写明不依赖库内主键 |
| W4 非 ASCII 字母大小写不同时，片段可能找不到命中词 | 采纳。D6 片段两级查找：ASCII 不分大小写，再逐字符 Unicode 小写并映射回原位置 |
| W5 提案验收 2 写“每个已有的轮次和动作都有单元”，与规格矛盾 | 采纳。改为“每个有效的” |
| W6 迁移失败场景没有注入方式 | 采纳。CP1 写明：预先建同名的表让视图创建失败，断言结构、版本和内容完全不变 |
| S1 降级 SQL 需要 3.43 以上的 sqlite3，不在事务里，空页不回收；id 计数被清掉 | 采纳。D8 加 `BEGIN`/`COMMIT`，写明版本要求和可选的 `VACUUM`；D1 写明降级后 id 从 1 重新分配 |
| S2 同步补不了“单元在、索引行缺失”；外键关闭时删除内容会留孤儿单元 | 采纳。D3 按“目标不存在或不是有效份”找过期单元，写明索引行缺失靠事务原子性；查询再要求目标是有效份；测试用 `search_fts_docsize` 核对 |
| S3 库文件字节里找不到密钥，对 FTS 索引没有证明力 | 采纳。规格改为“搜不到、检索文本里也找不到” |
| S4 词长按字符数算；参数拼接要 `ORDER BY`；同步空跑约 0.3–0.4 s 不是毫秒级；需要只读的打开方式 | 采纳。分别写进 D6、D2、D3 和 Compatibility |

2026-12-14 冒烟运行（任务 3.4）后回到设计：变化过的文件重采每个单元约 16 ms，用户选择复用内容没变的单元。D1 加 `ident`、`body_hash` 两列，D3 改成建新单元、复用、再删除剩下的过期单元；规格加场景「会话追加内容后再采集」，任务加 2.3。第 2 版还没有发布，直接改 `SCHEMA_V2`，版本号不变。

## Open Questions

- FTS5 的 `optimize`：冒烟实测执行 16 s，库没有变小，查询没有变快，不加入。
