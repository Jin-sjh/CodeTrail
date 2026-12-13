//! 结构化查询与关键词检索（N5b design.md D5、D6）。
//!
//! 两个函数都只读库，从检索单元出发、要求目标是有效份，所以只返回有效的那份。
//! 这里的类型就是给 N7（MCP）、N8（时间线）的契约，结果类型可以直接序列化返回。

// N7 接入之前只有测试调用；3.3 之前测试也没用到全部类型，3.3 改回 cfg_attr(not(test))
#![allow(dead_code)]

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

    fn effective_limit(&self) -> u32 {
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
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(StoreError::InvalidQuery("查询为空".into()));
    }
    let mut terms: Vec<&str> = Vec::new();
    for t in trimmed.split_whitespace() {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::schema;
    use crate::store::test_util::TempDir;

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
