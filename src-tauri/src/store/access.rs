//! 给 MCP（N7）用的只读入口（N6 design D3、D4）。
//!
//! 这个模块只有读：没有改授权、没有“列出全部项目”，那些在 `grants`，只给 Tauri 命令和重建用。
//! N7 读库只能走这里；`store::search` 里不带授权的查询对 `store` 以外不可见。

// N7 接入之前只有测试调用
#![cfg_attr(not(test), allow(dead_code))]

use rusqlite::Connection;
use serde::Serialize;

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
