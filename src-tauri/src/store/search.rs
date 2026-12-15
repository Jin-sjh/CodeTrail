//! 结构化查询与关键词检索（N5b design.md D5、D6）。
//!
//! 两个函数都只读库，从检索单元出发、要求目标是有效份，所以只返回有效的那份。
//! 这里的类型就是给 N7（MCP）、N8（时间线）的契约，结果类型可以直接序列化返回。

// N7 接入之前只有测试调用
#![cfg_attr(not(test), allow(dead_code))]

use rusqlite::Connection;
use serde::Serialize;

use super::StoreError;

/// 一次查询最多的词数。
pub const MAX_TERMS: usize = 8;
/// 一次查询最多的字符数（去掉首尾空白后）。
pub const MAX_QUERY_CHARS: usize = 200;
/// 一页最多的结果数，避免一次返回太多内容占满 agent 的上下文。
pub const MAX_PAGE: u32 = 100;
/// trigram 索引对少于 3 个字的词不返回结果，这样的词改用子串匹配。
const MIN_FTS_CHARS: usize = 3;

/// 要哪类检索单元。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UnitKinds {
    #[default]
    Both,
    Turns,
    Actions,
}

/// 排序方式。没有相关度可用时（结构化查询、全是短词）`Relevance` 按 `Newest`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchOrder {
    #[default]
    Relevance,
    Newest,
    Oldest,
}

/// 过滤条件。项目路径和文件路径按原始字符串完全匹配（N5 规范化之前）。
#[derive(Debug, Clone, Default)]
pub struct SearchFilter {
    pub project_path: Option<String>,
    pub source: Option<String>,
    /// 时间范围是半开区间 `[from_ms, to_ms)`；设了时间过滤时，时间为空的单元被排除。
    pub from_ms: Option<i64>,
    pub to_ms: Option<i64>,
    /// 动作要有一条触达路径完全等于它；轮次要求轮次里有这样的动作。
    pub file_path: Option<String>,
    pub kinds: UnitKinds,
}

/// 分页。`limit` 取 1..=`MAX_PAGE`，越界按边界值处理。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Page {
    pub offset: u32,
    pub limit: u32,
}

impl Page {
    pub fn first(limit: u32) -> Self {
        Page { offset: 0, limit }
    }

    pub(in crate::store) fn effective_limit(&self) -> u32 {
        self.limit.clamp(1, MAX_PAGE)
    }
}

/// 一条结果：一个检索单元和引用它所需的位置信息。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SearchHit {
    pub unit_id: i64,
    /// `turn` 或 `action`
    pub kind: String,
    pub source: String,
    /// 会话在来源里的标识（`source_session_id`）
    pub session_id: String,
    pub project_path: Option<String>,
    pub source_path: String,
    pub source_line: Option<i64>,
    pub turn_index: i64,
    pub action_index: Option<i64>,
    pub tool_name: Option<String>,
    pub time_ms: Option<i64>,
    pub snippet: String,
}

/// 一页结果；`next_offset` 为空表示没有下一页。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SearchPage {
    pub hits: Vec<SearchHit>,
    pub next_offset: Option<u32>,
}

/// 切分后的查询：长词交给全文索引，短词用子串匹配，所有词都要满足。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Query {
    pub long: Vec<String>,
    pub short: Vec<String>,
}

impl Query {
    /// 长词组成的 FTS5 查询：每个词是一个双引号短语，内部的 `"` 写两遍，
    /// 所以用户输入只当作字面文本，不会被解释成查询语法。没有长词时为空。
    pub fn fts_expr(&self) -> Option<String> {
        if self.long.is_empty() {
            return None;
        }
        let phrases: Vec<String> = self.long.iter().map(|t| format!("\"{}\"", t.replace('"', "\"\""))).collect();
        Some(phrases.join(" "))
    }

    /// 全部的词，按输入顺序（片段按它们查找命中位置）。
    pub fn terms(&self) -> impl Iterator<Item = &String> {
        self.long.iter().chain(self.short.iter())
    }
}

/// 按 Unicode 空白切词、去重，按字符数分成长词和短词（D6）。
pub(crate) fn parse_query(text: &str) -> Result<Query, StoreError> {
    let trimmed = text.trim_matches(|c: char| c.is_whitespace() || c.is_control());
    if trimmed.is_empty() {
        return Err(StoreError::InvalidQuery("查询为空".into()));
    }
    let mut terms: Vec<&str> = Vec::new();
    // 控制字符（如 NUL）也当作分隔：FTS5 的查询解析遇到 NUL 会停下，留下没闭合的引号
    for t in trimmed.split(|c: char| c.is_whitespace() || c.is_control()).filter(|t| !t.is_empty()) {
        if !terms.contains(&t) {
            terms.push(t);
        }
    }
    if terms.len() > MAX_TERMS || trimmed.chars().count() > MAX_QUERY_CHARS {
        return Err(StoreError::InvalidQuery(format!(
            "查询太长（最多 {} 个词、{} 个字）",
            MAX_TERMS, MAX_QUERY_CHARS
        )));
    }
    let (long, short): (Vec<&str>, Vec<&str>) = terms.into_iter().partition(|t| t.chars().count() >= MIN_FTS_CHARS);
    Ok(Query {
        long: long.into_iter().map(String::from).collect(),
        short: short.into_iter().map(String::from).collect(),
    })
}

/// 关键词检索：结果的检索文本里同时包含所有的词（D6）。长词走全文索引，短词用子串匹配；
/// 片段围绕第一个命中的词截取。查询为空或太长时返回错误。
///
/// 不带授权：返回全部项目的内容，只给 `store` 内部用（桌面应用自己的界面以后经由明确命名的函数用它）。
/// 给 MCP 的入口是 `access::search`。
pub(in crate::store) fn search(
    conn: &Connection,
    text: &str,
    filter: &SearchFilter,
    order: SearchOrder,
    page: Page,
) -> Result<SearchPage, StoreError> {
    search_in(conn, text, filter, order, page, Scope::All)
}

/// 查询的范围：全部，或只含已授权的项目（N6 design D4）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::store) enum Scope {
    All,
    Authorized,
}

/// 授权条件：会话在视图 `session_projects` 里的项目（含手动指定）的键在授权表里（N5 设计 D6）。
/// 没有项目的会话（键为 NULL）不满足连接条件，永远不出现。作为第二道保险，不依赖调用方先检查过项目过滤。
pub(in crate::store) const AUTHORIZED_ONLY: &str = "EXISTS (SELECT 1 FROM session_projects sp JOIN project_access pa ON pa.project_key = sp.project_key WHERE sp.session_id = s.id)";

pub(in crate::store) fn search_in(
    conn: &Connection,
    text: &str,
    filter: &SearchFilter,
    order: SearchOrder,
    page: Page,
    scope: Scope,
) -> Result<SearchPage, StoreError> {
    let query = parse_query(text)?;
    let terms: Vec<&str> = query.terms().map(String::as_str).collect();
    run(conn, Some(&query), filter, order, page, scope, |body| keyword_snippet(body, &terms))
}

/// 片段里命中词前后各取的字符数。
const CONTEXT_CHARS: usize = 40;

/// 围绕第一个命中的词截取片段（D6）。先按 ASCII 不分大小写找，找不到再逐字符做 Unicode 小写后找
/// （与 trigram 的大小写规则对齐），仍找不到时取开头。
fn keyword_snippet(body: &str, terms: &[&str]) -> String {
    let chars: Vec<char> = body.chars().collect();
    let ascii = |c: char| vec![c.to_ascii_lowercase()];
    let unicode = |c: char| c.to_lowercase().collect::<Vec<char>>();
    let hit = first_hit(&chars, terms, &ascii).or_else(|| first_hit(&chars, terms, &unicode));
    match hit {
        Some((start, end)) => {
            let from = start.saturating_sub(CONTEXT_CHARS);
            window(body, from, (start - from) + (end - start) + CONTEXT_CHARS)
        }
        None => head_snippet(body, HEAD_SNIPPET_CHARS),
    }
}

/// 所有词里最早出现的那个，在原文里的字符区间 `[start, end)`。
/// 先把原文逐字符折叠（折叠后可能变长），记下每个折叠字符来自原文的哪个位置，再映射回去。
fn first_hit(chars: &[char], terms: &[&str], fold: &dyn Fn(char) -> Vec<char>) -> Option<(usize, usize)> {
    let mut folded: Vec<char> = Vec::with_capacity(chars.len());
    let mut origin: Vec<usize> = Vec::with_capacity(chars.len());
    for (i, &c) in chars.iter().enumerate() {
        for f in fold(c) {
            folded.push(f);
            origin.push(i);
        }
    }
    let mut best: Option<(usize, usize)> = None;
    for term in terms {
        let needle: Vec<char> = term.chars().flat_map(fold).collect();
        if needle.is_empty() || needle.len() > folded.len() {
            continue;
        }
        if let Some(pos) = folded.windows(needle.len()).position(|w| w == needle.as_slice()) {
            let span = (origin[pos], origin[pos + needle.len() - 1] + 1);
            if !matches!(best, Some(b) if b.0 <= span.0) {
                best = Some(span);
            }
        }
    }
    best
}

/// `list` 的片段长度（字符）。
const HEAD_SNIPPET_CHARS: usize = 120;

/// 结构化查询：按过滤条件列出检索单元，按时间排序、分页（D5）。片段取检索文本开头 120 个字。
///
/// 不带授权，可见性同 `search`；给 MCP 的入口是 `access::list`。
pub(in crate::store) fn list(
    conn: &Connection,
    filter: &SearchFilter,
    order: SearchOrder,
    page: Page,
) -> Result<SearchPage, StoreError> {
    list_in(conn, filter, order, page, Scope::All)
}

pub(in crate::store) fn list_in(
    conn: &Connection,
    filter: &SearchFilter,
    order: SearchOrder,
    page: Page,
    scope: Scope,
) -> Result<SearchPage, StoreError> {
    run(conn, None, filter, order, page, scope, |body| head_snippet(body, HEAD_SNIPPET_CHARS))
}

/// 单元所在的轮次：轮次单元是它自己，动作单元是动作所在的轮次。
/// 过期单元（目标已删除）在这一步连接不上，自然不出现。
const UNIT_FROM: &str = "search_units u
  LEFT JOIN actions a ON a.id = u.action_id
  JOIN turns t ON t.id = coalesce(u.turn_id, a.turn_id)
  JOIN sessions s ON s.id = t.session_id";

/// 只要有效份；同步之前目标已变成非有效份的单元也被排除。
const UNIT_CANONICAL: &str = "(CASE u.kind WHEN 'turn' THEN t.is_canonical ELSE a.is_canonical END) = 1";

/// 单元的时间：轮次取开始时间；动作取开始时间，为空时取所在轮次的开始时间。
const UNIT_TIME: &str = "(CASE u.kind WHEN 'turn' THEN t.started_at_ms ELSE coalesce(a.started_at_ms, t.started_at_ms) END)";

const UNIT_LINE: &str = "(CASE u.kind WHEN 'turn' THEN t.source_line ELSE a.source_line END)";

/// 平局时的自然键：来源路径、行号、轮次位置、类型（轮次在前）、动作位置，最后才是库内 id。
/// 自然键在重建前后不变，所以重建前后同样的查询顺序相同。
const NATURAL_KEY: &str = "s.source_path, line, t.idx, (CASE u.kind WHEN 'turn' THEN 0 ELSE 1 END), a.idx, u.id";

/// 按过滤条件取一页：先取 id 和位置信息，再只为这一页的单元读检索文本、生成片段，
/// 避免对全部命中现算检索文本。
fn run(
    conn: &Connection,
    query: Option<&Query>,
    filter: &SearchFilter,
    order: SearchOrder,
    page: Page,
    scope: Scope,
    snippet: impl Fn(&str) -> String,
) -> Result<SearchPage, StoreError> {
    use rusqlite::types::Value;

    let mut conds: Vec<String> = vec![UNIT_CANONICAL.to_string()];
    if scope == Scope::Authorized {
        conds.push(AUTHORIZED_ONLY.to_string());
    }
    let mut args: Vec<Value> = Vec::new();
    // 长词：全文索引的候选；短词：在候选（没有长词时是全部单元）的检索文本里做子串匹配
    let fts = query.and_then(Query::fts_expr);
    let from = match &fts {
        Some(expr) => {
            conds.push("search_fts MATCH ?".into());
            args.push(Value::Text(expr.clone()));
            format!("search_fts JOIN {}", UNIT_FROM.replacen("search_units u", "search_units u ON u.id = search_fts.rowid", 1))
        }
        None => UNIT_FROM.to_string(),
    };
    for term in query.map(|q| q.short.as_slice()).unwrap_or_default() {
        conds.push("instr(lower((SELECT b.body FROM search_unit_bodies b WHERE b.id = u.id)), lower(?)) > 0".into());
        args.push(Value::Text(term.clone()));
    }
    if let Some(p) = &filter.project_path {
        // 项目按规范化后的键比较；空白或无法规范化的路径不匹配任何会话
        match crate::store::path::canonical(p) {
            Some(c) => {
                conds.push("EXISTS (SELECT 1 FROM session_projects sp WHERE sp.session_id = s.id AND sp.project_key = ?)".into());
                args.push(Value::Text(c.key));
            }
            None => conds.push("0".into()),
        }
    }
    if let Some(src) = &filter.source {
        conds.push("s.source = ?".into());
        args.push(Value::Text(src.clone()));
    }
    if let Some(from) = filter.from_ms {
        conds.push(format!("{} >= ?", UNIT_TIME));
        args.push(Value::Integer(from));
    }
    if let Some(to) = filter.to_ms {
        conds.push(format!("{} < ?", UNIT_TIME));
        args.push(Value::Integer(to));
    }
    if let Some(path) = &filter.file_path {
        // 文件按触达路径的键比较（N5 设计 D6）
        match crate::store::path::canonical(path) {
            Some(c) => {
                conds.push(
                    "((u.kind = 'action' AND EXISTS (SELECT 1 FROM file_touches f WHERE f.action_id = a.id AND f.path_key = ?))
                      OR (u.kind = 'turn' AND EXISTS (SELECT 1 FROM actions a2 JOIN file_touches f ON f.action_id = a2.id
                                                       WHERE a2.turn_id = t.id AND f.path_key = ?)))"
                        .into(),
                );
                args.push(Value::Text(c.key.clone()));
                args.push(Value::Text(c.key));
            }
            None => conds.push("0".into()),
        }
    }
    match filter.kinds {
        UnitKinds::Both => {}
        UnitKinds::Turns => conds.push("u.kind = 'turn'".into()),
        UnitKinds::Actions => conds.push("u.kind = 'action'".into()),
    }
    let order_by = match (order, &fts) {
        (SearchOrder::Oldest, _) => format!("time ASC NULLS LAST, {}", NATURAL_KEY),
        // 相关度（bm25，越小越相关）相同时按时间、再按自然键；
        // 没有长词（结构化查询、全是短词）时没有相关度，按从新到旧
        (SearchOrder::Relevance, Some(_)) => format!("search_fts.rank, time DESC NULLS LAST, {}", NATURAL_KEY),
        _ => format!("time DESC NULLS LAST, {}", NATURAL_KEY),
    };
    let limit = page.effective_limit();
    let sql = format!(
        "SELECT u.id, u.kind, s.source, s.source_session_id, (SELECT sp.project_path FROM session_projects sp WHERE sp.session_id = s.id), s.source_path, {line} AS line,
                t.idx, a.idx, a.tool_name, {time} AS time
           FROM {from}
          WHERE {conds}
          ORDER BY {order_by}
          LIMIT ? OFFSET ?",
        line = UNIT_LINE,
        time = UNIT_TIME,
        from = from,
        conds = conds.join(" AND "),
        order_by = order_by,
    );
    // 多取一条，判断是否还有下一页
    args.push(Value::Integer(i64::from(limit) + 1));
    args.push(Value::Integer(i64::from(page.offset)));

    let mut hits: Vec<SearchHit> = conn
        .prepare(&sql)?
        .query_map(rusqlite::params_from_iter(args), |r| {
            Ok(SearchHit {
                unit_id: r.get(0)?,
                kind: r.get(1)?,
                source: r.get(2)?,
                session_id: r.get(3)?,
                project_path: r.get(4)?,
                source_path: r.get(5)?,
                source_line: r.get(6)?,
                turn_index: r.get(7)?,
                action_index: r.get(8)?,
                tool_name: r.get(9)?,
                time_ms: r.get(10)?,
                snippet: String::new(),
            })
        })?
        .collect::<Result<_, _>>()?;
    let next_offset = if hits.len() > limit as usize {
        hits.truncate(limit as usize);
        Some(page.offset + limit)
    } else {
        None
    };
    let mut body = conn.prepare_cached("SELECT body FROM search_unit_bodies WHERE id = ?1")?;
    for h in &mut hits {
        let text: String = body.query_row([h.unit_id], |r| r.get(0))?;
        h.snippet = snippet(&text);
    }
    Ok(SearchPage { hits, next_offset })
}

/// 从第 `start` 个字符起取 `len` 个字符；两头被截断时加“…”，换行等空白换成空格。
fn window(body: &str, start: usize, len: usize) -> String {
    let total = body.chars().count();
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    out.extend(body.chars().skip(start).take(len).map(|c| if c == '\n' || c == '\r' || c == '\t' { ' ' } else { c }));
    if start + len < total {
        out.push('…');
    }
    out.trim_end().to_string()
}

fn head_snippet(body: &str, len: usize) -> String {
    window(body, 0, len)
}

#[cfg(test)]
pub(crate) mod tests {
    use rusqlite::params;

    use super::*;
    use crate::store::schema;
    use crate::store::test_util::TempDir;

    // ---- 测试数据：直接写入虚构的会话、轮次、动作和文件触达，再同步索引 ----

    pub(crate) fn add_session(conn: &Connection, path: &str, source: &str, project: &str) -> i64 {
        conn.execute(
            "INSERT INTO source_files (source, path, status, missing) VALUES (?1, ?2, 'ok', 0)",
            params![source, path],
        )
        .unwrap();
        let file_id = conn.last_insert_rowid();
        // 与写入时的规则一致：规范形式与键（N5 设计 D8）
        let canon = crate::store::path::canonical(project);
        conn.execute(
            "INSERT INTO sessions (file_id, source, source_session_id, project_path, project_key, models, observed_session_ids,
                                   diagnostics, status_kind, schema_version, source_path)
             VALUES (?1, ?2, ?3, ?4, ?5, '[]', '[]', '[]', 'complete', 1, ?6)",
            params![
                file_id,
                source,
                format!("sid-{}", path),
                canon.as_ref().map(|c| c.display.as_str()),
                canon.as_ref().map(|c| c.key.as_str()),
                path
            ],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    pub(crate) fn add_turn(conn: &Connection, sid: i64, idx: i64, line: i64, time: Option<i64>, user: &str, canonical: bool) -> i64 {
        conn.execute(
            "INSERT INTO turns (session_id, source, idx, kind, is_copy, is_canonical, image_count, started_at_ms,
                                user_text, assistant_text, source_line)
             VALUES (?1, 'x', ?2, 'user', ?3, ?4, 0, ?5, ?6, NULL, ?7)",
            params![sid, idx, !canonical, canonical, time, user, line],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn add_action(
        conn: &Connection,
        tid: i64,
        idx: i64,
        line: i64,
        time: Option<i64>,
        tool: &str,
        input: &str,
        output: &str,
        touches: &[&str],
    ) -> i64 {
        let sid: i64 = conn.query_row("SELECT session_id FROM turns WHERE id = ?1", [tid], |r| r.get(0)).unwrap();
        conn.execute(
            "INSERT INTO actions (turn_id, session_id, source, idx, call_id, is_copy, is_canonical, kind, tool_name,
                                  input, output, output_has_non_text, started_at_ms, source_line)
             VALUES (?1, ?2, 'x', ?3, ?4, 0, 1, 'other', ?5, ?6, ?7, 0, ?8, ?9)",
            params![tid, sid, idx, format!("call-{}-{}", tid, idx), tool, input, output, time, line],
        )
        .unwrap();
        let aid = conn.last_insert_rowid();
        for (i, path) in touches.iter().enumerate() {
            let (display, key) = match crate::store::path::canonical(path) {
                Some(c) => (c.display, Some(c.key)),
                None => (path.to_string(), None),
            };
            conn.execute(
                "INSERT INTO file_touches (action_id, idx, path, path_key, access) VALUES (?1, ?2, ?3, ?4, 'write')",
                params![aid, i as i64, display, key],
            )
            .unwrap();
        }
        aid
    }

    pub(crate) fn sync(conn: &mut Connection) {
        let tx = conn.transaction().unwrap();
        crate::store::search_index::refresh(&tx).unwrap();
        tx.commit().unwrap();
    }

    /// 两个项目、两种来源，不同时间、触达不同文件；另有一份不是有效份的复制。
    fn sample(name: &str) -> (TempDir, Connection) {
        let dir = TempDir::new(name);
        let mut conn = schema::open(&dir.db()).unwrap();
        let a = add_session(&conn, "a.jsonl", "claude_code", "/p/alpha");
        let a0 = add_turn(&conn, a, 0, 1, Some(1000), "讨论 parse_session 的报错", true);
        add_action(&conn, a0, 0, 2, Some(1100), "Edit", r#"{"file_path":"src/main.rs"}"#, "ok", &["src/main.rs"]);
        add_action(&conn, a0, 1, 3, None, "Bash", r#"{"command":"cargo test"}"#, "error[E0599]: no method", &[]);
        let a1 = add_turn(&conn, a, 1, 4, Some(3000), "第二轮 提问", true);
        add_action(&conn, a1, 0, 5, Some(3100), "Read", r#"{"file_path":"src/lib.rs"}"#, "内容", &["src/lib.rs"]);
        let b = add_session(&conn, "b.jsonl", "codex", "/p/beta");
        let b0 = add_turn(&conn, b, 0, 1, Some(2000), "beta 的问题", true);
        add_action(&conn, b0, 0, 2, Some(2100), "Edit", r#"{"file_path":"src/main.rs"}"#, "ok", &["src/main.rs"]);
        add_turn(&conn, b, 1, 3, None, "没有时间的一轮", true);
        let c = add_session(&conn, "c.jsonl", "claude_code", "/p/alpha");
        add_turn(&conn, c, 0, 1, Some(1000), "讨论 parse_session 的报错", false);
        sync(&mut conn);
        (dir, conn)
    }

    /// 结果的标签：来源文件、类型、轮次位置、动作位置。
    pub(crate) fn labels(page: &SearchPage) -> Vec<String> {
        page.hits
            .iter()
            .map(|h| match h.action_index {
                Some(a) => format!("{}:{}:{}:{}", h.source_path, h.kind, h.turn_index, a),
                None => format!("{}:{}:{}", h.source_path, h.kind, h.turn_index),
            })
            .collect()
    }

    fn all(conn: &Connection, filter: &SearchFilter, order: SearchOrder) -> Vec<String> {
        let page = list(conn, filter, order, Page::first(MAX_PAGE)).unwrap();
        assert_eq!(page.next_offset, None);
        labels(&page)
    }

    // 审查 W1：控制字符（如 NUL）不能让全文查询报错，当作分隔
    #[test]
    fn control_characters_separate_terms() {
        let q = parse_query("abc\u{0}def\u{1}xy").unwrap();
        assert_eq!(q.long, ["abc", "def"]);
        assert_eq!(q.short, ["xy"]);
        let (_d, conn) = sample("control_chars");
        for text in ["parse_session\u{0}", "\u{0}报错\u{0}", "cargo\u{7}test", "error\u{0}E0599"] {
            search(&conn, text, &SearchFilter::default(), SearchOrder::Relevance, Page::first(10)).unwrap();
        }
        assert!(matches!(parse_query("\u{0}\u{1}"), Err(StoreError::InvalidQuery(_))), "只有控制字符时是空查询");
    }

    // 审查 S3：同一文件里两轮都没有行号、时间相同时，按轮次位置定序，不靠库内 id
    #[test]
    fn turns_without_lines_are_ordered_by_position() {
        let dir = TempDir::new("no_line_order");
        let mut conn = schema::open(&dir.db()).unwrap();
        let s = add_session(&conn, "a.jsonl", "claude_code", "/p/alpha");
        // 后一轮先插入，库内 id 的顺序与位置相反
        add_turn(&conn, s, 1, 0, Some(1000), "后一轮", true);
        add_turn(&conn, s, 0, 0, Some(1000), "前一轮", true);
        conn.execute("UPDATE turns SET source_line = NULL", []).unwrap();
        sync(&mut conn);
        let turns = SearchFilter { kinds: UnitKinds::Turns, ..Default::default() };
        assert_eq!(all(&conn, &turns, SearchOrder::Oldest), ["a.jsonl:turn:0", "a.jsonl:turn:1"]);
        assert_eq!(all(&conn, &turns, SearchOrder::Newest), ["a.jsonl:turn:0", "a.jsonl:turn:1"]);
    }

    // trace-search「某个文件的修改历史」
    #[test]
    fn list_file_history() {
        let (_d, conn) = sample("list_file");
        let actions = SearchFilter { file_path: Some("src/main.rs".into()), kinds: UnitKinds::Actions, ..Default::default() };
        assert_eq!(all(&conn, &actions, SearchOrder::Oldest), ["a.jsonl:action:0:0", "b.jsonl:action:0:0"]);
        let turns = SearchFilter { file_path: Some("src/main.rs".into()), kinds: UnitKinds::Turns, ..Default::default() };
        assert_eq!(all(&conn, &turns, SearchOrder::Oldest), ["a.jsonl:turn:0", "b.jsonl:turn:0"], "轮次里有触达它的动作");
    }

    // trace-search「某个项目的近期活动」：半开区间，最新的在前；时间相同按自然键
    #[test]
    fn list_recent_activity_of_a_project() {
        let (_d, conn) = sample("list_recent");
        let f = SearchFilter { project_path: Some("/p/alpha".into()), from_ms: Some(1000), to_ms: Some(3100), ..Default::default() };
        assert_eq!(
            all(&conn, &f, SearchOrder::Newest),
            ["a.jsonl:turn:1", "a.jsonl:action:0:0", "a.jsonl:turn:0", "a.jsonl:action:0:1"],
            "3100 不在区间内；没有时间的动作取所在轮次的时间 1000，与轮次同时，按行号排在轮次之后"
        );
        let f = SearchFilter { project_path: Some("/p/alpha".into()), from_ms: Some(1001), ..Default::default() };
        assert_eq!(all(&conn, &f, SearchOrder::Oldest), ["a.jsonl:action:0:0", "a.jsonl:turn:1", "a.jsonl:action:1:0"]);
    }

    // D5：时间为空的单元，有时间过滤时被排除，排序时排在最后
    #[test]
    fn units_without_time() {
        let (_d, conn) = sample("list_no_time");
        let beta = SearchFilter { project_path: Some("/p/beta".into()), ..Default::default() };
        assert_eq!(all(&conn, &beta, SearchOrder::Newest), ["b.jsonl:action:0:0", "b.jsonl:turn:0", "b.jsonl:turn:1"]);
        assert_eq!(all(&conn, &beta, SearchOrder::Oldest), ["b.jsonl:turn:0", "b.jsonl:action:0:0", "b.jsonl:turn:1"]);
        let timed = SearchFilter { from_ms: Some(0), ..beta };
        assert_eq!(all(&conn, &timed, SearchOrder::Oldest), ["b.jsonl:turn:0", "b.jsonl:action:0:0"]);
    }

    // trace-search「过滤」：来源、单元类型；不是有效份的复制不出现
    #[test]
    fn list_filters_by_source_and_kind() {
        let (_d, conn) = sample("list_filters");
        let codex = SearchFilter { source: Some("codex".into()), ..Default::default() };
        assert_eq!(all(&conn, &codex, SearchOrder::Oldest), ["b.jsonl:turn:0", "b.jsonl:action:0:0", "b.jsonl:turn:1"]);
        let turns = SearchFilter { kinds: UnitKinds::Turns, ..Default::default() };
        assert_eq!(
            all(&conn, &turns, SearchOrder::Oldest),
            ["a.jsonl:turn:0", "b.jsonl:turn:0", "a.jsonl:turn:1", "b.jsonl:turn:1"],
            "c.jsonl 的复制不是有效份"
        );
        let everything = all(&conn, &SearchFilter::default(), SearchOrder::Newest);
        assert_eq!(everything.len(), 8);
        assert!(everything.iter().all(|l| !l.starts_with("c.jsonl")));
    }

    // trace-search「翻页不重不漏」
    #[test]
    fn paging_covers_everything_once() {
        let (_d, conn) = sample("list_paging");
        let whole = all(&conn, &SearchFilter::default(), SearchOrder::Newest);
        let mut got = Vec::new();
        let mut page = Page::first(2);
        let mut pages = 0;
        loop {
            let p = list(&conn, &SearchFilter::default(), SearchOrder::Newest, page).unwrap();
            assert!(p.hits.len() <= 2);
            got.extend(labels(&p));
            pages += 1;
            match p.next_offset {
                Some(o) => page = Page { offset: o, limit: 2 },
                None => break,
            }
        }
        assert_eq!(got, whole);
        assert_eq!(pages, 4, "8 条、每页 2 条");
    }

    // D5：时间相同时按来源路径，路径也相同时按行号；让后面的键给出相反的顺序
    #[test]
    fn ties_are_broken_by_natural_key() {
        let dir = TempDir::new("list_ties");
        let mut conn = schema::open(&dir.db()).unwrap();
        let x2 = add_session(&conn, "x2.jsonl", "claude_code", "/p");
        add_turn(&conn, x2, 0, 1, Some(5000), "x2 第一行", true);
        let x1 = add_session(&conn, "x1.jsonl", "claude_code", "/p");
        add_turn(&conn, x1, 1, 9, Some(5000), "x1 第九行", true);
        add_turn(&conn, x1, 0, 3, Some(5000), "x1 第三行", true);
        sync(&mut conn);
        let expect = ["x1.jsonl:turn:0", "x1.jsonl:turn:1", "x2.jsonl:turn:0"];
        assert_eq!(all(&conn, &SearchFilter::default(), SearchOrder::Newest), expect);
        assert_eq!(all(&conn, &SearchFilter::default(), SearchOrder::Oldest), expect);
    }

    // ---- 关键词检索 ----

    /// 检索用的语料：中文、英文、函数名、Windows 路径、报错码、西里尔字母；一份复制；一个来源已删除的会话。
    fn corpus(name: &str) -> (TempDir, Connection) {
        let dir = TempDir::new(name);
        let mut conn = schema::open(&dir.db()).unwrap();
        let s = add_session(&conn, "s.jsonl", "claude_code", "/p");
        let t0 = add_turn(&conn, s, 0, 1, Some(1000), "如何修复空指针报错，检查 parse_session 的返回值", true);
        add_action(&conn, t0, 0, 2, Some(1100), "Read", r#"{"file_path":"D:\\proj\\src\\main.rs"}"#, "fn main() {}", &[]);
        add_action(&conn, t0, 1, 3, Some(1200), "Bash", r#"{"command":"cargo build"}"#, "error[E0599]: no method named `foo` found\nHello World", &[]);
        add_turn(&conn, s, 1, 4, Some(2000), "ПРИВЕТ мир 密钥 轮换", true);
        add_turn(&conn, s, 2, 5, Some(3000), "error handling in Rust 报错", true);
        let c = add_session(&conn, "copy.jsonl", "claude_code", "/p");
        add_turn(&conn, c, 0, 1, Some(1000), "如何修复空指针报错，检查 parse_session 的返回值", false);
        let g = add_session(&conn, "gone.jsonl", "claude_code", "/p");
        add_turn(&conn, g, 0, 1, Some(500), "来源已删除的会话内容", true);
        conn.execute("UPDATE source_files SET missing = 1 WHERE path = 'gone.jsonl'", []).unwrap();
        sync(&mut conn);
        (dir, conn)
    }

    fn found(conn: &Connection, text: &str, order: SearchOrder) -> Vec<String> {
        let page = search(conn, text, &SearchFilter::default(), order, Page::first(MAX_PAGE)).unwrap();
        labels(&page)
    }

    fn found_set(conn: &Connection, text: &str) -> Vec<String> {
        let mut v = found(conn, text, SearchOrder::Newest);
        v.sort();
        v
    }

    // trace-search「各类内容都能搜到」
    #[test]
    fn every_kind_of_content_is_found() {
        let (_d, conn) = corpus("search_kinds");
        assert_eq!(found_set(&conn, "空指针"), ["s.jsonl:turn:0"]);
        assert_eq!(found_set(&conn, "hello world"), ["s.jsonl:action:0:1"]);
        assert_eq!(found_set(&conn, "HELLO"), ["s.jsonl:action:0:1"], "英文不分大小写");
        assert_eq!(found_set(&conn, "parse_session"), ["s.jsonl:turn:0"]);
        assert_eq!(found_set(&conn, "D:\\proj\\src\\main.rs"), ["s.jsonl:action:0:0"], "单个反斜杠的路径");
        assert_eq!(found_set(&conn, "E0599"), ["s.jsonl:action:0:1"]);
    }

    // trace-search「两个字的词」
    #[test]
    fn two_character_terms_are_found() {
        let (_d, conn) = corpus("search_short");
        assert_eq!(found_set(&conn, "密钥"), ["s.jsonl:turn:1"]);
        assert_eq!(found_set(&conn, "报错"), ["s.jsonl:turn:0", "s.jsonl:turn:2"]);
        assert_eq!(found_set(&conn, "fn"), ["s.jsonl:action:0:0"]);
        assert_eq!(found_set(&conn, "FN"), ["s.jsonl:action:0:0"], "短词的英文也不分大小写");
    }

    // trace-search「多个词」：长词和短词混合，都要满足
    #[test]
    fn all_terms_must_match() {
        let (_d, conn) = corpus("search_and");
        assert_eq!(found_set(&conn, "报错 Rust"), ["s.jsonl:turn:2"]);
        assert_eq!(found_set(&conn, "密钥 轮换"), ["s.jsonl:turn:1"]);
        assert!(found_set(&conn, "空指针 Rust").is_empty());
    }

    // trace-search「输入里有查询语法的符号」
    #[test]
    fn syntax_characters_are_literal() {
        let (_d, conn) = corpus("search_syntax");
        for text in ["a\"b", "(x) AND y", "abc*", "NOT error", "error OR rust"] {
            let r = search(&conn, text, &SearchFilter::default(), SearchOrder::Relevance, Page::first(10));
            assert!(r.is_ok(), "{} 报错: {:?}", text, r.err());
        }
        assert!(found_set(&conn, "NOT error").is_empty(), "NOT 是字面的词");
        assert_eq!(found_set(&conn, "`foo`"), ["s.jsonl:action:0:1"]);
    }

    // trace-search「查询为空」
    #[test]
    fn blank_search_is_an_error() {
        let (_d, conn) = corpus("search_blank");
        let e = search(&conn, " \u{3000} ", &SearchFilter::default(), SearchOrder::Relevance, Page::first(10)).unwrap_err();
        assert_eq!(e.to_string(), "查询为空");
    }

    // trace-search「按相关度排序时没有长词」；有长词时结果确定
    #[test]
    fn relevance_needs_a_long_term() {
        let (_d, conn) = corpus("search_rank");
        assert_eq!(found(&conn, "报错", SearchOrder::Relevance), ["s.jsonl:turn:2", "s.jsonl:turn:0"], "从新到旧");
        assert_eq!(found(&conn, "报错", SearchOrder::Oldest), ["s.jsonl:turn:0", "s.jsonl:turn:2"]);
        let first = found(&conn, "error", SearchOrder::Relevance);
        assert_eq!(first.len(), 2);
        assert_eq!(found(&conn, "error", SearchOrder::Relevance), first);
    }

    // trace-search「结果带引用信息」
    #[test]
    fn hits_carry_location_and_matching_snippet() {
        let (_d, conn) = corpus("search_fields");
        let page = search(&conn, "e0599", &SearchFilter::default(), SearchOrder::Relevance, Page::first(10)).unwrap();
        assert_eq!(page.hits.len(), 1);
        let h = &page.hits[0];
        assert_eq!(
            (h.kind.as_str(), h.source.as_str(), h.session_id.as_str(), h.source_path.as_str(), h.source_line),
            ("action", "claude_code", "sid-s.jsonl", "s.jsonl", Some(3))
        );
        assert_eq!((h.turn_index, h.action_index, h.tool_name.as_deref(), h.time_ms), (0, Some(1), Some("Bash"), Some(1200)));
        assert!(h.snippet.contains("E0599"), "{}", h.snippet);
    }

    // trace-search「同一轮只出现一次」「来源已不存在的会话」；过滤同样适用于检索
    #[test]
    fn copies_missing_sources_and_filters() {
        let (_d, conn) = corpus("search_copies");
        assert_eq!(found(&conn, "空指针", SearchOrder::Newest), ["s.jsonl:turn:0"]);
        assert_eq!(found(&conn, "来源已删除", SearchOrder::Newest), ["gone.jsonl:turn:0"]);
        let turns = SearchFilter { kinds: UnitKinds::Turns, ..Default::default() };
        let page = search(&conn, "error", &turns, SearchOrder::Newest, Page::first(10)).unwrap();
        assert_eq!(labels(&page), ["s.jsonl:turn:2"]);
        let late = SearchFilter { from_ms: Some(1150), ..Default::default() };
        let page = search(&conn, "error", &late, SearchOrder::Oldest, Page::first(1)).unwrap();
        assert_eq!((labels(&page), page.next_offset), (vec!["s.jsonl:action:0:1".to_string()], Some(1)));
    }

    // D6：命中词在开头、中间、结尾时的截断标记
    #[test]
    fn snippet_is_centred_on_the_first_hit() {
        let x = "x".repeat(100);
        let y = "y".repeat(100);
        assert_eq!(keyword_snippet(&format!("KEY{}", x), &["key"]), format!("KEY{}…", "x".repeat(40)));
        assert_eq!(keyword_snippet(&format!("{}KEY{}", y, x), &["key"]), format!("…{}KEY{}…", "y".repeat(40), "x".repeat(40)));
        assert_eq!(keyword_snippet(&format!("{}KEY", y), &["key"]), format!("…{}KEY", "y".repeat(40)));
        assert_eq!(keyword_snippet("前\n命中词\n后", &["命中"]), "前 命中词 后");
        // 第一个出现的词决定位置，与词在查询里的顺序无关
        assert_eq!(keyword_snippet(&format!("bb{}aa", y), &["aa", "bb"]), format!("bb{}…", "y".repeat(40)));
    }

    // D6：trigram 按 Unicode 大小写命中时，片段里也有命中的词；都找不到时取开头
    #[test]
    fn snippet_handles_unicode_case_and_misses() {
        assert_eq!(keyword_snippet("ПРИВЕТ мир", &["привет"]), "ПРИВЕТ мир");
        let long = format!("{}ПРИВЕТ", "z".repeat(100));
        assert_eq!(keyword_snippet(&long, &["привет"]), format!("…{}ПРИВЕТ", "z".repeat(40)));
        assert_eq!(keyword_snippet("没有命中的文本", &["abc"]), "没有命中的文本");
        let (_d, conn) = corpus("search_unicode");
        let page = search(&conn, "привет", &SearchFilter::default(), SearchOrder::Relevance, Page::first(10)).unwrap();
        assert_eq!(labels(&page), ["s.jsonl:turn:1"]);
        assert!(page.hits[0].snippet.contains("ПРИВЕТ"), "{}", page.hits[0].snippet);
    }

    /// 运行时生成的虚构会话：一轮提问（与 sess-orig 的第一轮同一时刻），一次带 Windows 路径的命令和它的输出。
    fn write_extra_session(path: &std::path::Path, word: &str) {
        let lines = [
            format!(
                r#"{{"isSidechain":false,"cwd":"/work/demo","sessionId":"sess-extra","parentUuid":null,"type":"user","uuid":"u-x1","timestamp":"2026-03-02T10:00:00.000Z","message":{{"role":"user","content":"端到端检索 {} 的问题"}}}}"#,
                word
            ),
            r#"{"isSidechain":false,"cwd":"/work/demo","sessionId":"sess-extra","parentUuid":"u-x1","type":"assistant","uuid":"a-x1","timestamp":"2026-03-05T10:00:01.000Z","message":{"id":"m-x1","role":"assistant","model":"claude-demo-1","content":[{"type":"tool_use","id":"call-x1","name":"Bash","input":{"command":"type D:\\data\\notes.txt"}}]}}"#.to_string(),
            format!(
                r#"{{"isSidechain":false,"cwd":"/work/demo","sessionId":"sess-extra","parentUuid":"a-x1","type":"user","uuid":"r-x1","timestamp":"2026-03-05T10:00:02.000Z","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"call-x1","content":"{} 的输出","is_error":false}}]}}}}"#,
                word
            ),
        ];
        std::fs::write(path, lines.join("\n") + "\n").unwrap();
    }

    /// 端到端：采集 → 降成第 1 版 → 再次采集（迁移）→ 检索 → 改写文件后采集 → 检索 → 重建 → 检索。
    #[test]
    fn end_to_end_ingest_migrate_search_rewrite_rebuild() {
        use crate::store::ingest::{ingest_root, rebuild};
        use crate::store::search_index::assert_index_consistent;
        let dir = TempDir::new("search_e2e");
        let root = dir.0.join("projects");
        let demo = root.join("demo");
        std::fs::create_dir_all(&demo).unwrap();
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_code/store");
        for name in ["sess-orig", "sess-resume", "sess-fork-c", "sess-pure"] {
            std::fs::copy(fixtures.join(format!("{}.jsonl", name)), demo.join(format!("{}.jsonl", name))).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        let extra = demo.join("sess-extra.jsonl");
        write_extra_session(&extra, "zeta");
        let db = dir.db();
        let check = |step: &str| {
            let conn = Connection::open(&db).unwrap();
            assert_index_consistent(&conn);
            let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
            assert_eq!(v, crate::store::schema::DB_VERSION, "{}", step);
        };
        // 文件名、类型、轮次位置、动作位置：自然键，不含库内 id
        let ask = |text: &str, order: SearchOrder| -> Vec<String> {
            let conn = Connection::open(&db).unwrap();
            let page = search(&conn, text, &SearchFilter::default(), order, Page::first(MAX_PAGE)).unwrap();
            page.hits
                .iter()
                .map(|h| {
                    let file = std::path::Path::new(&h.source_path).file_name().unwrap().to_string_lossy().into_owned();
                    format!("{}:{}:{}:{:?}", file, h.kind, h.turn_index, h.action_index)
                })
                .collect()
        };
        let battery = || -> Vec<Vec<String>> {
            vec![
                ask("/work/demo", SearchOrder::Relevance),
                ask("问题", SearchOrder::Relevance),
                ask("o1.txt", SearchOrder::Newest),
                ask("D:\\data\\notes.txt", SearchOrder::Oldest),
                ask("回答 o1", SearchOrder::Oldest),
                // 与 sess-orig 的第一轮同一时刻：平局靠自然键，库内 id 的先后在重建前后不同
                ask("问题", SearchOrder::Oldest),
            ]
        };

        // 采集，再降成第 1 版
        assert_eq!(ingest_root(&db, &root, 1).error, None);
        crate::store::schema::downgrade_to_v1(&Connection::open(&db).unwrap());

        // 再次采集触发迁移：迁移前的内容能搜到
        assert_eq!(ingest_root(&db, &root, 2).error, None);
        check("迁移后");
        let mut zeta = ask("zeta", SearchOrder::Relevance);
        zeta.sort();
        assert_eq!(zeta, ["sess-extra.jsonl:action:0:Some(0)", "sess-extra.jsonl:turn:0:None"]);
        let migrated = battery();
        assert!(migrated.iter().all(|r| !r.is_empty()), "{:?}", migrated);
        assert_eq!(migrated[2].len(), 1, "o1.txt 只在有效的那份里出现一次: {:?}", migrated[2]);

        // 改写文件：旧内容搜不到，新内容搜得到
        std::thread::sleep(std::time::Duration::from_millis(30));
        write_extra_session(&extra, "omega");
        assert_eq!(ingest_root(&db, &root, 3).error, None);
        check("改写后");
        assert!(ask("zeta", SearchOrder::Relevance).is_empty());
        assert_eq!(ask("omega", SearchOrder::Relevance).len(), 2);
        let before_rebuild = battery();

        // 重建：同一组查询（含相关度平局）得到顺序相同的结果
        rebuild(&db, &root, 4).unwrap();
        check("重建后");
        assert_eq!(battery(), before_rebuild);
    }

    /// 用本机真实会话量迁移、建索引的耗时，库的大小，以及固定通用查询词的效果（design.md D7）。
    ///
    /// 这是“测试不读用户真实数据”这条项目规则的例外，经用户在 N5b 阶段 1 同意，限制与 N2 的冒烟测试相同：
    /// 默认跳过（`#[ignore]`，并且要设 `CODETRAIL_SMOKE=1`）；库建在临时目录、跑完即删；
    /// 只打印 `smoke-search:` 开头的数字行，查询词是固定的通用词，不取自会话内容。
    ///
    /// 运行：`CODETRAIL_SMOKE=1 cargo test smoke_search_real_sessions -- --ignored --nocapture`
    #[test]
    #[ignore = "读取本机真实会话目录，需要 CODETRAIL_SMOKE=1"]
    fn smoke_search_real_sessions() {
        use std::time::Instant;
        if std::env::var("CODETRAIL_SMOKE").as_deref() != Ok("1") {
            return;
        }
        let Some(root) = crate::store::claude_projects_root() else {
            println!("smoke-search: 找不到用户主目录");
            return;
        };
        let dir = TempDir::new("smoke_search");
        let db = dir.db();
        let mib = |p: &std::path::Path| std::fs::metadata(p).map(|m| m.len() as f64 / 1048576.0).unwrap_or(0.0);
        let wal = db.with_extension("db-wal");
        let checkpoint = |c: &Connection| {
            let _: i64 = c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0)).unwrap();
        };
        let one = |c: &Connection, sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() };
        let now = crate::store::now_ms();

        // 1. 采集进临时库（第 2 版、带索引），再降成第 1 版，等价于旧版本应用写出的库
        let t = Instant::now();
        let r = crate::store::ingest::ingest_root(&db, &root, now);
        assert_eq!(r.error, None, "采集整次失败");
        println!(
            "smoke-search: initial_ingest files={} failed={} secs={:.1}",
            r.files_total, r.files_failed, t.elapsed().as_secs_f64()
        );
        {
            let c = Connection::open(&db).unwrap();
            checkpoint(&c);
            println!("smoke-search: v2_fresh db_mib={:.1} units={}", mib(&db), one(&c, "SELECT COUNT(*) FROM search_units"));
            crate::store::schema::downgrade_to_v1(&c);
            c.execute_batch("VACUUM").unwrap();
            checkpoint(&c);
        }
        println!("smoke-search: v1 db_mib={:.1}", mib(&db));

        // 2. 迁移到第 2 版
        let t = Instant::now();
        let conn = schema::open(&db).unwrap();
        let migrate_secs = t.elapsed().as_secs_f64();
        let wal_peak = mib(&wal);
        checkpoint(&conn);
        let units = one(&conn, "SELECT COUNT(*) FROM search_units");
        println!(
            "smoke-search: migrate secs={:.1} wal_peak_mib={:.1} db_mib={:.1} units={} canonical={}",
            migrate_secs,
            wal_peak,
            mib(&db),
            units,
            one(&conn, "SELECT (SELECT COUNT(*) FROM turns WHERE is_canonical = 1) + (SELECT COUNT(*) FROM actions WHERE is_canonical = 1)")
        );

        // 3. 固定的通用查询词：第一页耗时、命中总数与计数耗时
        let queries = ["error", "function", ".rs", "src/", "cargo test", "错误 信息", "报错", "密钥", "fn"];
        let run_queries = |conn: &Connection, tag: &str| {
            for text in queries {
                let t = Instant::now();
                let page = search(conn, text, &SearchFilter::default(), SearchOrder::Relevance, Page::first(20)).unwrap();
                let page_ms = t.elapsed().as_secs_f64() * 1000.0;
                let q = parse_query(text).unwrap();
                let mut sql = String::from("SELECT COUNT(*) FROM search_units u WHERE 1 = 1");
                let mut args: Vec<String> = Vec::new();
                if let Some(expr) = q.fts_expr() {
                    sql.push_str(" AND u.id IN (SELECT rowid FROM search_fts WHERE search_fts MATCH ?)");
                    args.push(expr);
                }
                for term in &q.short {
                    sql.push_str(" AND instr(lower((SELECT body FROM search_unit_bodies b WHERE b.id = u.id)), lower(?)) > 0");
                    args.push(term.clone());
                }
                let t = Instant::now();
                let total: i64 = conn.query_row(&sql, rusqlite::params_from_iter(args), |r| r.get(0)).unwrap();
                let count_ms = t.elapsed().as_secs_f64() * 1000.0;
                println!(
                    "smoke-search: query[{}] {:?} long={} short={} first_page={} page_ms={:.0} total={} count_ms={:.0}",
                    tag,
                    text,
                    q.long.len(),
                    q.short.len(),
                    page.hits.len(),
                    page_ms,
                    total,
                    count_ms
                );
            }
        };
        run_queries(&conn, "after_migrate");

        // 3b. 授权查询层（N6）：临时库里授权全部项目，同样的查询并排比较耗时（只输出数字）
        conn.execute(
            "INSERT OR IGNORE INTO project_access (project_key, project_path, granted_at_ms)
             SELECT DISTINCT project_key, project_path, 0 FROM sessions WHERE project_key IS NOT NULL",
            [],
        )
        .unwrap();
        println!("smoke-search: authorized_projects={}", one(&conn, "SELECT COUNT(*) FROM project_access"));
        let time_ms = |f: &dyn Fn() -> SearchPage| {
            f(); // 预热一次，再取三次中位
            let mut v: Vec<f64> = (0..3)
                .map(|_| {
                    let t = Instant::now();
                    let _ = f();
                    t.elapsed().as_secs_f64() * 1000.0
                })
                .collect();
            v.sort_by(|a, b| a.partial_cmp(b).unwrap());
            v[1]
        };
        for text in queries {
            let plain = || search(&conn, text, &SearchFilter::default(), SearchOrder::Relevance, Page::first(20)).unwrap();
            let scoped = || {
                crate::store::access::search(&conn, text, &SearchFilter::default(), SearchOrder::Relevance, Page::first(20)).unwrap()
            };
            let (a, b) = (plain(), scoped());
            println!(
                "smoke-search: scoped {:?} plain_ms={:.0} scoped_ms={:.0} plain_hits={} scoped_hits={}",
                text,
                time_ms(&plain),
                time_ms(&scoped),
                a.hits.len(),
                b.hits.len()
            );
        }
        let plain_list = || list(&conn, &SearchFilter::default(), SearchOrder::Newest, Page::first(20)).unwrap();
        let scoped_list =
            || crate::store::access::list(&conn, &SearchFilter::default(), SearchOrder::Newest, Page::first(20)).unwrap();
        println!("smoke-search: scoped_list plain_ms={:.0} scoped_ms={:.0}", time_ms(&plain_list), time_ms(&scoped_list));
        drop(conn);

        // 4. 再采集一次：没有变化的文件不改变索引
        let t = Instant::now();
        let r = crate::store::ingest::ingest_root(&db, &root, now + 1);
        assert_eq!(r.error, None);
        let conn = Connection::open(&db).unwrap();
        println!(
            "smoke-search: incremental secs={:.1} processed={} skipped={} units_delta={} docsize_eq_units={}",
            t.elapsed().as_secs_f64(),
            r.files_processed,
            r.files_skipped,
            one(&conn, "SELECT COUNT(*) FROM search_units") - units,
            one(&conn, "SELECT (SELECT COUNT(*) FROM search_fts_docsize) = (SELECT COUNT(*) FROM search_units)")
        );

        // 4b. 直接测量：没有变化时一次同步的耗时；在完整大小的索引上逐行删除的代价（回滚，不改库）
        drop(conn);
        let mut conn = Connection::open(&db).unwrap();
        let t = Instant::now();
        let tx = conn.transaction().unwrap();
        let noop = crate::store::search_index::refresh(&tx).unwrap();
        tx.commit().unwrap();
        println!("smoke-search: refresh_noop secs={:.2} removed={} created={}", t.elapsed().as_secs_f64(), noop.removed, noop.created);
        let ids: Vec<i64> = conn
            .prepare("SELECT id FROM search_units WHERE id % 150 = 0 LIMIT 200")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let tx = conn.transaction().unwrap();
        let t = Instant::now();
        for id in &ids {
            tx.execute("DELETE FROM search_fts WHERE rowid = ?1", [id]).unwrap();
        }
        let del_secs = t.elapsed().as_secs_f64();
        tx.rollback().unwrap();
        println!(
            "smoke-search: fts_delete_probe rows={} ms_per_row={:.2}",
            ids.len(),
            del_secs * 1000.0 / ids.len().max(1) as f64
        );

        // 5. 重采单元最多的那个文件（改掉库里记录的大小）：内容没变时单元都复用
        let (file_id, file_units): (i64, i64) = conn
            .query_row(
                "SELECT s.file_id, COUNT(*) AS n FROM search_units u
                   LEFT JOIN actions a ON a.id = u.action_id
                   JOIN turns t ON t.id = coalesce(u.turn_id, a.turn_id)
                   JOIN sessions s ON s.id = t.session_id
                  GROUP BY s.file_id ORDER BY n DESC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        conn.execute("UPDATE source_files SET size = size - 1 WHERE id = ?1", [file_id]).unwrap();
        let max_unit = one(&conn, "SELECT max(id) FROM search_units");
        drop(conn);
        let t = Instant::now();
        let r = crate::store::ingest::ingest_root(&db, &root, now + 2);
        assert_eq!(r.error, None);
        let largest_secs = t.elapsed().as_secs_f64();
        let conn = Connection::open(&db).unwrap();
        println!(
            "smoke-search: reingest_largest secs={:.1} processed={} file_units={} new_units={}",
            largest_secs,
            r.files_processed,
            file_units,
            one(&conn, &format!("SELECT COUNT(*) FROM search_units WHERE id > {}", max_unit))
        );
        drop(conn);

        // 6. 规则升级后的全量重采：遮蔽结果没变时单元都复用，不必整体重建
        let conn = Connection::open(&db).unwrap();
        let before_all = one(&conn, "SELECT COUNT(*) FROM search_units");
        conn.execute("UPDATE source_files SET mask_version = mask_version - 1", []).unwrap();
        let max_unit = one(&conn, "SELECT max(id) FROM search_units");
        drop(conn);
        let t = Instant::now();
        let r = crate::store::ingest::ingest_root(&db, &root, now + 3);
        assert_eq!(r.error, None);
        let conn = Connection::open(&db).unwrap();
        checkpoint(&conn);
        println!(
            "smoke-search: reingest_all secs={:.1} processed={} units_before={} units_after={} new_units={} db_mib={:.1}",
            t.elapsed().as_secs_f64(),
            r.files_processed,
            before_all,
            one(&conn, "SELECT COUNT(*) FROM search_units"),
            one(&conn, &format!("SELECT COUNT(*) FROM search_units WHERE id > {}", max_unit)),
            mib(&db)
        );

        // 7. optimize 前后的体积与查询耗时（Open Questions），完整性检查
        let t = Instant::now();
        conn.execute("INSERT INTO search_fts (search_fts) VALUES ('optimize')", []).unwrap();
        checkpoint(&conn);
        println!("smoke-search: optimize secs={:.1} db_mib={:.1}", t.elapsed().as_secs_f64(), mib(&db));
        run_queries(&conn, "after_optimize");
        conn.execute("INSERT INTO search_fts (search_fts) VALUES ('integrity-check')", []).unwrap();
        crate::store::search_index::assert_index_consistent(&conn);
        println!("smoke-search: integrity ok");
        drop(conn);
        drop(dir);
    }

    // D5：同步之前的过期单元不出现
    #[test]
    fn stale_units_are_not_listed() {
        let (_d, conn) = sample("list_stale");
        conn.execute("DELETE FROM source_files WHERE path = 'b.jsonl'", []).unwrap();
        conn.execute(
            "UPDATE turns SET is_canonical = 0 WHERE idx = 1 AND session_id = (SELECT id FROM sessions WHERE source_path = 'a.jsonl')",
            [],
        )
        .unwrap();
        let everything = all(&conn, &SearchFilter::default(), SearchOrder::Newest);
        assert_eq!(everything, ["a.jsonl:action:1:0", "a.jsonl:action:0:0", "a.jsonl:turn:0", "a.jsonl:action:0:1"],
                   "目标已删除的、目标变成非有效份的（a 的第 1 轮）都不出现");
    }

    // D5、D6：结果字段与 list 的片段
    #[test]
    fn list_hits_carry_their_location_and_a_head_snippet() {
        let (_d, conn) = sample("list_fields");
        let f = SearchFilter { project_path: Some("/p/alpha".into()), kinds: UnitKinds::Actions, ..Default::default() };
        let page = list(&conn, &f, SearchOrder::Oldest, Page::first(1)).unwrap();
        assert_eq!(page.next_offset, Some(1));
        let h = &page.hits[0];
        assert_eq!(
            (h.kind.as_str(), h.source.as_str(), h.session_id.as_str(), h.project_path.as_deref(), h.source_path.as_str()),
            ("action", "claude_code", "sid-a.jsonl", Some("/p/alpha"), "a.jsonl")
        );
        assert_eq!((h.source_line, h.turn_index, h.action_index, h.tool_name.as_deref(), h.time_ms), (Some(3), 0, Some(1), Some("Bash"), Some(1000)));
        assert_eq!(h.snippet, "Bash cargo test error[E0599]: no method", "换行换成空格");
        let long = "字".repeat(200);
        let dir = TempDir::new("list_long");
        let mut c2 = schema::open(&dir.db()).unwrap();
        let s = add_session(&c2, "l.jsonl", "claude_code", "/p");
        add_turn(&c2, s, 0, 1, Some(1), &long, true);
        sync(&mut c2);
        let p = list(&c2, &SearchFilter::default(), SearchOrder::Newest, Page::first(1)).unwrap();
        assert_eq!(p.hits[0].snippet, format!("{}…", "字".repeat(120)));
    }

    fn q(text: &str) -> Query {
        parse_query(text).unwrap()
    }

    fn strings(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    // D6：按字符数分长短，两个汉字是短词、三个汉字是长词
    #[test]
    fn terms_are_split_by_character_count() {
        let query = q("报错 空指针 fn parse_session");
        assert_eq!(query.long, strings(&["空指针", "parse_session"]));
        assert_eq!(query.short, strings(&["报错", "fn"]));
    }

    // D6：全角空格、制表符、换行都能切分，重复的词只留一个
    #[test]
    fn any_unicode_whitespace_splits_and_duplicates_are_dropped() {
        let query = q("  error\u{3000}错误信息\terror\nAB ");
        assert_eq!(query.long, strings(&["error", "错误信息"]));
        assert_eq!(query.short, strings(&["AB"]));
    }

    // trace-search「查询为空」
    #[test]
    fn blank_query_is_rejected() {
        for text in ["", "   ", "\u{3000}\t\n"] {
            match parse_query(text) {
                Err(e) => assert_eq!(e.to_string(), "查询为空"),
                Ok(q) => panic!("应拒绝空查询: {:?}", q),
            }
        }
    }

    // D6：超过 8 个词或 200 个字时拒绝
    #[test]
    fn overlong_query_is_rejected() {
        let nine = "a1 b2 c3 d4 e5 f6 g7 h8 i9";
        let long = "字".repeat(MAX_QUERY_CHARS + 1);
        for text in [nine, long.as_str()] {
            match parse_query(text) {
                Err(e) => assert!(e.to_string().starts_with("查询太长"), "{}", e),
                Ok(q) => panic!("应拒绝: {:?}", q),
            }
        }
        assert!(parse_query("a1 b2 c3 d4 e5 f6 g7 h8").is_ok(), "正好 8 个词可以");
        assert!(parse_query(&"字".repeat(MAX_QUERY_CHARS)).is_ok(), "正好 200 个字可以");
    }

    // D6：长词各自是双引号短语，内部引号写两遍
    #[test]
    fn fts_expression_quotes_every_long_term() {
        assert_eq!(q("报错 fn").fts_expr(), None);
        assert_eq!(q("a\"b\"c error").fts_expr().as_deref(), Some("\"a\"\"b\"\"c\" \"error\""));
    }

    // trace-search「输入里有查询语法的符号」：生成的表达式能被 FTS5 接受
    #[test]
    fn syntax_characters_never_break_the_match() {
        let dir = TempDir::new("search_syntax");
        let conn = schema::open(&dir.db()).unwrap();
        for text in ["a\"bc", "(x) AND y", "NOT abc", "abc*", "col:abc", "^abc", "a\"\"\"", "NEAR(abc def)"] {
            let query = q(text);
            if let Some(expr) = query.fts_expr() {
                let n: i64 = conn
                    .query_row("SELECT COUNT(*) FROM search_fts WHERE search_fts MATCH ?1", [&expr], |r| r.get(0))
                    .unwrap_or_else(|e| panic!("{} → {} 报错: {}", text, expr, e));
                assert_eq!(n, 0);
            }
        }
    }

    // D5：一页的大小夹在 1..=100
    #[test]
    fn page_limit_is_clamped() {
        assert_eq!(Page::first(0).effective_limit(), 1);
        assert_eq!(Page::first(1000).effective_limit(), MAX_PAGE);
        assert_eq!(Page::first(20).effective_limit(), 20);
    }
}
