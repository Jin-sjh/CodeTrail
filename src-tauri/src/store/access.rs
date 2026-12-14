//! 给 MCP（N7）用的只读入口（N6 design D3、D4）。
//!
//! 这个模块只有读：没有改授权、没有“列出全部项目”，那些在 `grants`，只给 Tauri 命令和重建用。
//! N7 读库只能走这里；`store::search` 里不带授权的查询对 `store` 以外不可见。

// N7 接入之前只有测试调用
#![cfg_attr(not(test), allow(dead_code))]

use rusqlite::Connection;
use serde::Serialize;

use super::search::{list_in, search_in, Page, Scope, SearchFilter, SearchOrder, SearchPage};
use super::StoreError;

/// 已授权项目的一行。字段是 N7 返回给 agent 的内容，不含授权状态以外的管理信息。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AuthorizedProject {
    pub project_path: String,
    pub session_count: i64,
    pub last_active_ms: Option<i64>,
}

/// 这个项目路径是否已授权。按原始字符串完全相等比较；空串、库里没有的项目都是 false。
pub fn is_project_allowed(conn: &Connection, project_path: &str) -> Result<bool, StoreError> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM project_access WHERE project_path = ?1 AND project_path <> '')",
        [project_path],
        |r| r.get(0),
    )?)
}

/// 只列已授权的项目（含没有会话的），不含任何未授权项目，也不透露它们的数量。
pub fn list_authorized_projects(conn: &Connection) -> Result<Vec<AuthorizedProject>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT a.project_path, coalesce(s.cnt, 0), s.last_ms
           FROM project_access a
           LEFT JOIN (SELECT project_path, COUNT(*) AS cnt, MAX(coalesce(ended_at_ms, started_at_ms)) AS last_ms
                        FROM sessions GROUP BY project_path) s ON s.project_path = a.project_path
          WHERE a.project_path <> ''
          ORDER BY s.last_ms IS NULL, s.last_ms DESC, a.project_path",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(AuthorizedProject { project_path: r.get(0)?, session_count: r.get(1)?, last_active_ms: r.get(2)? })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// 授权后的关键词检索（design D4）：只返回已授权项目的轮次和动作。参数、结果与 `store::search::search` 相同，
/// 唯一的差别：`Relevance` 按 `Newest` 处理。bm25 相关度用的是全库词频，未授权内容会改变已授权结果的相对顺序
/// （安全审查 F3 复现过），所以授权层不提供相关度排序。
pub fn search(conn: &Connection, text: &str, filter: &SearchFilter, order: SearchOrder, page: Page) -> Result<SearchPage, StoreError> {
    let order = match order {
        SearchOrder::Relevance => SearchOrder::Newest,
        other => other,
    };
    scoped(conn, filter, |c| search_in(c, text, filter, order, page, Scope::Authorized))
}

/// 授权后的结构化查询：只返回已授权项目的轮次和动作。参数、结果与 `store::search::list` 相同。
pub fn list(conn: &Connection, filter: &SearchFilter, order: SearchOrder, page: Page) -> Result<SearchPage, StoreError> {
    scoped(conn, filter, |c| list_in(c, filter, order, page, Scope::Authorized))
}

/// 在一个读事务里先检查项目过滤、再查询：两步看到同一份快照，撤销不会落在两步之间。
/// 带项目过滤而该项目没有授权（含不存在、空串）时返回 `NotAuthorized`，与哪种原因无关。
fn scoped<T>(conn: &Connection, filter: &SearchFilter, query: impl FnOnce(&Connection) -> Result<T, StoreError>) -> Result<T, StoreError> {
    let tx = conn.unchecked_transaction()?;
    if let Some(project) = &filter.project_path {
        if !is_project_allowed(&tx, project)? {
            return Err(StoreError::NotAuthorized);
        }
    }
    query(&tx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::grants::set_project_access;
    use crate::store::schema;
    use crate::store::test_util::{add_session_row, TempDir};

    fn db(name: &str) -> (TempDir, Connection) {
        let dir = TempDir::new(name);
        let conn = schema::open(&dir.db()).unwrap();
        (dir, conn)
    }

    // project-access「只有已授权的」
    #[test]
    fn only_authorized_projects_are_listed_and_unauthorized_paths_never_appear() {
        let (_d, mut conn) = db("access_list");
        add_session_row(&conn, 1, Some("/p/x"), Some(10), Some(20));
        add_session_row(&conn, 2, Some("/p/x"), Some(30), None);
        add_session_row(&conn, 3, Some("/p/secret-y"), Some(1), Some(2));
        add_session_row(&conn, 4, Some("/p/secret-z"), Some(1), Some(2));
        add_session_row(&conn, 5, None, Some(1), Some(2));
        // 授权前：空列表（也不透露别的）
        assert_eq!(list_authorized_projects(&conn).unwrap(), vec![]);
        set_project_access(&mut conn, "/p/x", true, 1).unwrap();
        let list = list_authorized_projects(&conn).unwrap();
        assert_eq!(list, vec![AuthorizedProject { project_path: "/p/x".into(), session_count: 2, last_active_ms: Some(30) }]);
        let json = serde_json::to_string(&list).unwrap();
        assert!(!json.contains("secret"), "{}", json);
        // 对照：授权之后才出现
        set_project_access(&mut conn, "/p/secret-y", true, 2).unwrap();
        let paths: Vec<String> = list_authorized_projects(&conn).unwrap().into_iter().map(|p| p.project_path).collect();
        assert_eq!(paths, vec!["/p/x".to_string(), "/p/secret-y".to_string()]);
    }

    // 「没有授权」：空列表
    #[test]
    fn no_grants_means_an_empty_list() {
        let (_d, conn) = db("access_none");
        add_session_row(&conn, 1, Some("/p/x"), Some(1), Some(2));
        assert!(list_authorized_projects(&conn).unwrap().is_empty());
    }

    // 已授权但没有会话的项目仍列出，会话数为 0
    #[test]
    fn authorized_project_without_sessions_is_listed() {
        let (_d, mut conn) = db("access_orphan");
        add_session_row(&conn, 1, Some("/p/gone"), Some(1), Some(2));
        set_project_access(&mut conn, "/p/gone", true, 1).unwrap();
        conn.execute("DELETE FROM sessions", []).unwrap();
        assert_eq!(
            list_authorized_projects(&conn).unwrap(),
            vec![AuthorizedProject { project_path: "/p/gone".into(), session_count: 0, last_active_ms: None }]
        );
    }

    // 撤销之后下一次就不在列表里（授权每次现读）
    #[test]
    fn revocation_takes_effect_on_the_next_call() {
        let (_d, mut conn) = db("access_revoke");
        add_session_row(&conn, 1, Some("/p/x"), Some(1), Some(2));
        set_project_access(&mut conn, "/p/x", true, 1).unwrap();
        assert!(is_project_allowed(&conn, "/p/x").unwrap());
        assert_eq!(list_authorized_projects(&conn).unwrap().len(), 1);
        set_project_access(&mut conn, "/p/x", false, 2).unwrap();
        assert!(!is_project_allowed(&conn, "/p/x").unwrap());
        assert!(list_authorized_projects(&conn).unwrap().is_empty());
    }

    // 完全相等：写法变体、空串、不存在的项目都不是已授权
    #[test]
    fn allowed_means_exact_match_only() {
        let (_d, mut conn) = db("access_exact");
        add_session_row(&conn, 1, Some("/p/Alpha"), Some(1), Some(2));
        set_project_access(&mut conn, "/p/Alpha", true, 1).unwrap();
        assert!(is_project_allowed(&conn, "/p/Alpha").unwrap());
        for variant in ["/p/alpha", "/p/Alpha/", " /p/Alpha", "/p/Alpha ", "\\p\\Alpha", "", "/p/none"] {
            assert!(!is_project_allowed(&conn, variant).unwrap(), "{:?}", variant);
        }
    }

    // ---- 授权后的查询（search / list） ----

    use crate::store::search::tests::{add_action, add_session, add_turn, labels, sync};
    use crate::store::search::{self as unscoped, UnitKinds, MAX_PAGE};

    /// X、Y 两个项目里都有含“共同词”的轮次和触达同一个文件的动作，另有一个没有项目路径的会话也含“共同词”。
    /// 全部会话的时间穿插：X、Y、X、Y……。
    fn two_projects(name: &str) -> (TempDir, Connection) {
        let dir = TempDir::new(name);
        let mut conn = schema::open(&dir.db()).unwrap();
        let x = add_session(&conn, "x.jsonl", "claude_code", "/p/x");
        let y = add_session(&conn, "y.jsonl", "claude_code", "/p/y");
        let n = add_session(&conn, "n.jsonl", "claude_code", "/p/none");
        conn.execute("UPDATE sessions SET project_path = NULL WHERE id = ?1", [n]).unwrap();
        for i in 0..4 {
            let tx = add_turn(&conn, x, i, 10 + i * 2, Some(1000 + i * 100), &format!("共同词 来自X第{}轮", i), true);
            add_action(&conn, tx, 0, 11 + i * 2, Some(1010 + i * 100), "Edit", r#"{"file_path":"src/shared.rs"}"#, "ok X", &["src/shared.rs"]);
            let ty = add_turn(&conn, y, i, 10 + i * 2, Some(1050 + i * 100), &format!("共同词 秘密Y第{}轮", i), true);
            add_action(&conn, ty, 0, 11 + i * 2, Some(1060 + i * 100), "Edit", r#"{"file_path":"src/shared.rs"}"#, "ok 秘密Y", &["src/shared.rs"]);
        }
        let tn = add_turn(&conn, n, 0, 1, Some(1075), "共同词 没有项目的会话", true);
        add_action(&conn, tn, 0, 2, Some(1076), "Edit", r#"{"file_path":"src/shared.rs"}"#, "ok 无项目", &["src/shared.rs"]);
        sync(&mut conn);
        (dir, conn)
    }

    fn first_page() -> Page {
        Page::first(MAX_PAGE)
    }

    fn word_filter() -> SearchFilter {
        SearchFilter::default()
    }

    fn texts(page: &SearchPage) -> String {
        serde_json::to_string(page).unwrap()
    }

    // project-access「只返回已授权的项目」「授权之后同样的查询看得到」「撤销立即生效」
    #[test]
    fn search_and_list_return_only_authorized_projects_and_follow_grants() {
        let (_d, mut conn) = two_projects("access_scope");
        // 没有授权：不带项目过滤时什么也没有
        assert!(search(&conn, "共同词", &word_filter(), SearchOrder::Newest, first_page()).unwrap().hits.is_empty());
        assert!(list(&conn, &word_filter(), SearchOrder::Newest, first_page()).unwrap().hits.is_empty());
        set_project_access(&mut conn, "/p/x", true, 1).unwrap();
        // 关键词检索只命中轮次（4 个），结构化查询列出轮次和动作（8 个）
        for (page, expected) in [
            (search(&conn, "共同词", &word_filter(), SearchOrder::Newest, first_page()).unwrap(), 4),
            (list(&conn, &word_filter(), SearchOrder::Newest, first_page()).unwrap(), 8),
        ] {
            assert_eq!(page.hits.len(), expected, "X 的内容");
            assert!(page.hits.iter().all(|h| h.project_path.as_deref() == Some("/p/x")));
            let json = texts(&page);
            assert!(!json.contains("秘密") && !json.contains("没有项目") && !json.contains("/p/y"), "{}", json);
        }
        // 对照：授权 Y 之后同样的查询看得到 Y
        set_project_access(&mut conn, "/p/y", true, 2).unwrap();
        let page = search(&conn, "共同词", &word_filter(), SearchOrder::Newest, first_page()).unwrap();
        assert!(texts(&page).contains("秘密Y第"), "授权之后应看得到 Y 的内容和片段");
        assert_eq!(page.hits.len(), 8);
        // 撤销 Y：下一次调用立即不再有
        set_project_access(&mut conn, "/p/y", false, 3).unwrap();
        let page = search(&conn, "共同词", &word_filter(), SearchOrder::Newest, first_page()).unwrap();
        assert_eq!(page.hits.len(), 4);
        assert!(!texts(&page).contains("秘密"));
    }

    // 「按未授权的项目过滤」「不存在的项目」：同一个错误；「已授权项目里没有命中」：空结果
    #[test]
    fn unauthorized_and_unknown_projects_give_the_same_error_but_an_authorized_miss_is_empty() {
        let (_d, mut conn) = two_projects("access_filter");
        set_project_access(&mut conn, "/p/x", true, 1).unwrap();
        let by = |p: &str| SearchFilter { project_path: Some(p.into()), ..Default::default() };
        let err_text = |r: Result<SearchPage, StoreError>| match r {
            Err(StoreError::NotAuthorized) => StoreError::NotAuthorized.to_string(),
            other => panic!("应返回未授权错误: {:?}", other.map(|p| p.hits.len())),
        };
        let e1 = err_text(search(&conn, "共同词", &by("/p/y"), SearchOrder::Newest, first_page()));
        let e2 = err_text(list(&conn, &by("/p/y"), SearchOrder::Newest, first_page()));
        let e3 = err_text(search(&conn, "共同词", &by("/p/not-there"), SearchOrder::Newest, first_page()));
        let e4 = err_text(list(&conn, &by("/p/not-there"), SearchOrder::Newest, first_page()));
        assert!(e1 == e2 && e2 == e3 && e3 == e4);
        assert!(!e1.contains("/p/"), "错误不回显路径");
        // 空串、没有项目路径的会话：同样是未授权
        assert!(matches!(list(&conn, &by(""), SearchOrder::Newest, first_page()), Err(StoreError::NotAuthorized)));
        // 已授权、没有命中：空结果
        let page = search(&conn, "查不到的词语", &by("/p/x"), SearchOrder::Newest, first_page()).unwrap();
        assert!(page.hits.is_empty() && page.next_offset.is_none());
        // 对照：授权后按 Y 过滤能查到
        set_project_access(&mut conn, "/p/y", true, 2).unwrap();
        assert_eq!(search(&conn, "共同词", &by("/p/y"), SearchOrder::Newest, first_page()).unwrap().hits.len(), 4);
    }

    // 「没有项目路径的会话」：所有项目都授权之后仍不出现
    #[test]
    fn sessions_without_a_project_never_appear() {
        let (_d, mut conn) = two_projects("access_null_project");
        set_project_access(&mut conn, "/p/x", true, 1).unwrap();
        set_project_access(&mut conn, "/p/y", true, 1).unwrap();
        let page = search(&conn, "共同词", &word_filter(), SearchOrder::Newest, first_page()).unwrap();
        assert!(!texts(&page).contains("没有项目的会话"));
        assert!(page.hits.iter().all(|h| h.project_path.is_some()));
        let page = list(&conn, &word_filter(), SearchOrder::Newest, first_page()).unwrap();
        assert!(!texts(&page).contains("无项目") && !texts(&page).contains("没有项目"));
        // 对照：不带授权的查询看得到它
        let raw = unscoped::search(&conn, "共同词", &word_filter(), SearchOrder::Newest, first_page()).unwrap();
        assert!(texts(&raw).contains("没有项目的会话"));
    }

    // 审查 F3：授权层的结果顺序不受未授权内容影响（不用全库词频的 bm25）
    #[test]
    fn result_order_does_not_depend_on_unauthorized_content() {
        let dir = TempDir::new("access_no_bm25_side_channel");
        let mut conn = schema::open(&dir.db()).unwrap();
        let x = add_session(&conn, "x.jsonl", "claude_code", "/p/x");
        let y = add_session(&conn, "y.jsonl", "claude_code", "/p/y");
        add_turn(&conn, x, 0, 1, Some(100), "alphaword alphaword alphaword gammaword", true);
        add_turn(&conn, x, 1, 2, Some(200), "alphaword gammaword gammaword gammaword", true);
        sync(&mut conn);
        set_project_access(&mut conn, "/p/x", true, 1).unwrap();
        let ask = |conn: &Connection, order| labels(&search(conn, "alphaword gammaword", &word_filter(), order, first_page()).unwrap());
        let before = ask(&conn, SearchOrder::Relevance);
        for i in 0..30 {
            add_turn(&conn, y, i, 10 + i, Some(300 + i), "gammaword gammaword", true);
        }
        sync(&mut conn);
        let after = ask(&conn, SearchOrder::Relevance);
        assert_eq!(before, after, "未授权内容不应改变已授权结果的顺序");
        assert_eq!(after, ask(&conn, SearchOrder::Newest), "授权层的相关度排序按从新到旧");
        assert_eq!(after, ["x.jsonl:turn:1", "x.jsonl:turn:0"]);
    }

    // 「与不带授权的查询一致」「差别恰好是未归属会话」
    #[test]
    fn scoped_queries_match_unscoped_ones_except_for_unattributed_sessions() {
        let (_d, mut conn) = two_projects("access_equivalence");
        set_project_access(&mut conn, "/p/x", true, 1).unwrap();
        set_project_access(&mut conn, "/p/y", true, 1).unwrap();
        let unattributed = |label: &String| label.starts_with("n.jsonl");
        for order in [SearchOrder::Relevance, SearchOrder::Newest, SearchOrder::Oldest] {
            for kinds in [UnitKinds::Both, UnitKinds::Turns, UnitKinds::Actions] {
                let f = SearchFilter { kinds, ..Default::default() };
                let s = labels(&search(&conn, "共同词", &f, order, first_page()).unwrap());
                // 授权层没有相关度排序：`Relevance` 与 `Newest` 一样
                let u_order = if order == SearchOrder::Relevance { SearchOrder::Newest } else { order };
                let u = labels(&unscoped::search(&conn, "共同词", &f, u_order, first_page()).unwrap());
                let l = labels(&list(&conn, &f, order, first_page()).unwrap());
                let ul = labels(&unscoped::list(&conn, &f, order, first_page()).unwrap());
                let strip = |v: Vec<String>| v.into_iter().filter(|x| !unattributed(x)).collect::<Vec<_>>();
                assert_eq!(s, strip(u.clone()), "search {:?} {:?}", order, kinds);
                assert_eq!(l, strip(ul.clone()), "list {:?} {:?}", order, kinds);
                assert!(ul.iter().any(unattributed), "对照：不带授权的结构化查询看得到未归属会话");
            }
        }
        // 去掉未归属会话之后，两者完全一致（含分页位置）
        conn.execute("DELETE FROM sessions WHERE project_path IS NULL", []).unwrap();
        for limit in [1u32, 3, 100] {
            let mut offset = 0;
            loop {
                let page = Page { offset, limit };
                let a = list(&conn, &word_filter(), SearchOrder::Oldest, page).unwrap();
                let b = unscoped::list(&conn, &word_filter(), SearchOrder::Oldest, page).unwrap();
                assert_eq!(a, b);
                match a.next_offset {
                    Some(n) => offset = n,
                    None => break,
                }
            }
        }
    }

    // 「按文件过滤」：未授权项目里触达同一文件的动作和轮次不出现
    #[test]
    fn file_filter_does_not_reach_unauthorized_projects() {
        let (_d, mut conn) = two_projects("access_file");
        set_project_access(&mut conn, "/p/x", true, 1).unwrap();
        let f = SearchFilter { file_path: Some("src/shared.rs".into()), ..Default::default() };
        let page = list(&conn, &f, SearchOrder::Oldest, first_page()).unwrap();
        assert_eq!(page.hits.len(), 8);
        assert!(page.hits.iter().all(|h| h.source_path == "x.jsonl"));
        let page = search(&conn, "ok", &f, SearchOrder::Oldest, first_page()).unwrap();
        assert!(page.hits.iter().all(|h| h.source_path == "x.jsonl") && !page.hits.is_empty());
        set_project_access(&mut conn, "/p/y", true, 2).unwrap();
        let page = list(&conn, &f, SearchOrder::Oldest, first_page()).unwrap();
        assert!(page.hits.iter().any(|h| h.source_path == "y.jsonl"), "对照：授权后看得到 Y");
    }

    // 「翻页」：未授权内容夹在已授权内容之间，翻页不重不漏，下一页位置不透露被过滤的条数
    #[test]
    fn paging_skips_unauthorized_rows_without_gaps_or_leaks() {
        let (_d, mut conn) = two_projects("access_paging");
        set_project_access(&mut conn, "/p/x", true, 1).unwrap();
        let full = labels(&list(&conn, &word_filter(), SearchOrder::Oldest, first_page()).unwrap());
        assert_eq!(full.len(), 8);
        let mut walked = Vec::new();
        let mut offsets = Vec::new();
        let mut offset = 0;
        loop {
            let page = list(&conn, &word_filter(), SearchOrder::Oldest, Page { offset, limit: 3 }).unwrap();
            assert!(page.hits.iter().all(|h| h.project_path.as_deref() == Some("/p/x")));
            walked.extend(labels(&page));
            match page.next_offset {
                Some(n) => {
                    offsets.push(n);
                    offset = n;
                }
                None => break,
            }
        }
        assert_eq!(walked, full, "不重不漏");
        assert_eq!(offsets, vec![3, 6], "位置只按已授权的行数前进");
    }

    // 「路径写法变体按未授权处理」
    #[test]
    fn path_variants_of_an_authorized_project_are_unauthorized() {
        let (_d, mut conn) = two_projects("access_variants");
        set_project_access(&mut conn, "/p/x", true, 1).unwrap();
        for variant in ["/P/x", "/p/x/", " /p/x", "/p/x ", "\\p\\x", "/p//x"] {
            let f = SearchFilter { project_path: Some(variant.into()), ..Default::default() };
            assert!(
                matches!(list(&conn, &f, SearchOrder::Newest, first_page()), Err(StoreError::NotAuthorized)),
                "{:?}",
                variant
            );
        }
    }

    // 「复制来的轮次」：X 的会话里复制自 Y 的轮次，Y 的原件是有效份，X 里看不到
    #[test]
    fn a_copy_of_an_unauthorized_turn_is_not_visible_through_an_authorized_project() {
        let dir = TempDir::new("access_copy");
        let mut conn = schema::open(&dir.db()).unwrap();
        let y = add_session(&conn, "y.jsonl", "claude_code", "/p/y");
        add_turn(&conn, y, 0, 1, Some(1000), "来自Y的内容 独有词汇", true);
        let x = add_session(&conn, "x.jsonl", "claude_code", "/p/x");
        add_turn(&conn, x, 0, 1, Some(1000), "来自Y的内容 独有词汇", false);
        add_turn(&conn, x, 1, 2, Some(2000), "X 自己的内容", true);
        sync(&mut conn);
        set_project_access(&mut conn, "/p/x", true, 1).unwrap();
        let page = search(&conn, "独有词汇", &word_filter(), SearchOrder::Newest, first_page()).unwrap();
        assert!(page.hits.is_empty(), "有效份属于未授权的 Y");
        set_project_access(&mut conn, "/p/y", true, 2).unwrap();
        let page = search(&conn, "独有词汇", &word_filter(), SearchOrder::Newest, first_page()).unwrap();
        assert_eq!(labels(&page), ["y.jsonl:turn:0"], "对照：授权 Y 后只有原件");
    }

    // 「授权表读不出来」：报错，不退化成不带授权的结果
    #[test]
    fn scoped_queries_fail_without_the_grant_table() {
        let (_d, conn) = two_projects("access_no_table");
        conn.execute_batch("DROP TABLE project_access").unwrap();
        assert!(search(&conn, "共同词", &word_filter(), SearchOrder::Newest, first_page()).is_err());
        assert!(list(&conn, &word_filter(), SearchOrder::Newest, first_page()).is_err());
        let f = SearchFilter { project_path: Some("/p/x".into()), ..Default::default() };
        assert!(list(&conn, &f, SearchOrder::Newest, first_page()).is_err());
    }

    // 授权检查和查询在同一个读事务里：检查之后、查询之前另一个连接撤销，这一次调用看到的仍是同一份快照；
    // 下一次调用现读，立即生效
    #[test]
    fn check_and_query_share_one_snapshot() {
        let (d, mut conn) = two_projects("access_snapshot");
        set_project_access(&mut conn, "/p/x", true, 1).unwrap();
        let mut other = schema::open(&d.db()).unwrap();
        let f = SearchFilter { project_path: Some("/p/x".into()), ..Default::default() };
        let seen = scoped(&conn, &f, |c| {
            // 检查已经通过；此时另一个连接撤销授权
            set_project_access(&mut other, "/p/x", false, 2).unwrap();
            list_in(c, &f, SearchOrder::Newest, first_page(), Scope::Authorized)
        })
        .unwrap();
        assert_eq!(seen.hits.len(), 8, "同一份快照：撤销落在检查与查询之间时，这一次仍按检查时的授权");
        assert!(matches!(list(&conn, &f, SearchOrder::Newest, first_page()), Err(StoreError::NotAuthorized)), "下一次调用立即生效");
    }

    // 授权表读不出来时报错，不当作“都已授权”
    #[test]
    fn a_missing_grant_table_is_an_error_not_an_open_door() {
        let (_d, conn) = db("access_missing_table");
        add_session_row(&conn, 1, Some("/p/x"), Some(1), Some(2));
        conn.execute_batch("DROP TABLE project_access").unwrap();
        assert!(is_project_allowed(&conn, "/p/x").is_err());
        assert!(list_authorized_projects(&conn).is_err());
    }
}
