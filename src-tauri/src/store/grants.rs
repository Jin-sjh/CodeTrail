//! 项目授权的读写与全部项目列表（N6 design D3）。
//!
//! 这里是管理用的：能改授权、能看到全部项目的路径，只给 Tauri 命令和重建使用。
//! 给 MCP 用的只读入口在 `access`，那里没有这些函数。

// N6 任务 3.1 接入命令之前只有测试调用
#![cfg_attr(not(test), allow(dead_code))]

use rusqlite::{Connection, Transaction};
use serde::{Deserialize, Serialize};

use super::StoreError;

/// 一条授权记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    pub project_path: String,
    pub granted_at_ms: i64,
}

/// 项目列表的一行，字段与 `src/types.ts` 的 `TraceProject` 对应。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectInfo {
    pub project_path: String,
    pub session_count: i64,
    pub last_active_ms: Option<i64>,
    pub mcp_allowed: bool,
}

/// 开启或撤销一个项目的授权。
pub fn set_project_access(conn: &mut Connection, project_path: &str, allowed: bool, now_ms: i64) -> Result<(), StoreError> {
    // 立即事务：先读后写，别的连接在中间提交时延迟事务会直接报 database is locked
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if allowed {
        if project_path.is_empty() {
            return Err(StoreError::InvalidProject);
        }
        let known: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM sessions WHERE project_path = ?1)
                 OR EXISTS(SELECT 1 FROM project_access WHERE project_path = ?1)",
            [project_path],
            |r| r.get(0),
        )?;
        if !known {
            return Err(StoreError::UnknownProject);
        }
        tx.execute(
            "INSERT OR IGNORE INTO project_access (project_path, granted_at_ms) VALUES (?1, ?2)",
            rusqlite::params![project_path, now_ms],
        )?;
    } else {
        tx.execute("DELETE FROM project_access WHERE project_path = ?1", [project_path])?;
    }
    tx.commit()?;
    Ok(())
}

/// 库里的全部项目，最近活动的在前。
pub fn list_projects(conn: &Connection) -> Result<Vec<ProjectInfo>, StoreError> {
    // 项目 = 会话里非空的项目路径，加上只剩授权记录的路径；会话数含子 agent 会话
    let mut stmt = conn.prepare(
        "SELECT p.project_path,
                coalesce(s.cnt, 0),
                s.last_ms,
                a.project_path IS NOT NULL
           FROM (SELECT project_path FROM sessions WHERE project_path IS NOT NULL AND project_path <> ''
                 UNION SELECT project_path FROM project_access) p
           LEFT JOIN (SELECT project_path, COUNT(*) AS cnt, MAX(coalesce(ended_at_ms, started_at_ms)) AS last_ms
                        FROM sessions GROUP BY project_path) s ON s.project_path = p.project_path
           LEFT JOIN project_access a ON a.project_path = p.project_path
          ORDER BY s.last_ms IS NULL, s.last_ms DESC, p.project_path",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(ProjectInfo { project_path: r.get(0)?, session_count: r.get(1)?, last_active_ms: r.get(2)?, mcp_allowed: r.get(3)? })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// 读出全部授权记录（重建带过授权用）。
pub fn read_grants(conn: &Connection) -> Result<Vec<Grant>, StoreError> {
    let mut stmt = conn.prepare("SELECT project_path, granted_at_ms FROM project_access ORDER BY project_path")?;
    let rows = stmt.query_map([], |r| Ok(Grant { project_path: r.get(0)?, granted_at_ms: r.get(1)? }))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// 把授权记录写进库（重建时写进新库）。
pub fn write_grants(tx: &Transaction, grants: &[Grant]) -> Result<(), StoreError> {
    let mut stmt = tx.prepare("INSERT INTO project_access (project_path, granted_at_ms) VALUES (?1, ?2)")?;
    for g in grants {
        stmt.execute(rusqlite::params![g.project_path, g.granted_at_ms])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::schema;
    use crate::store::test_util::{add_session_row, TempDir};

    fn db(name: &str) -> (TempDir, Connection) {
        let dir = TempDir::new(name);
        let conn = schema::open(&dir.db()).unwrap();
        (dir, conn)
    }

    fn allowed(conn: &Connection, path: &str) -> bool {
        list_projects(conn).unwrap().into_iter().find(|p| p.project_path == path).map(|p| p.mcp_allowed).unwrap_or(false)
    }

    fn grant_rows(conn: &Connection) -> i64 {
        conn.query_row("SELECT COUNT(*) FROM project_access", [], |r| r.get(0)).unwrap()
    }

    // project-access「新出现的项目默认关闭」
    #[test]
    fn new_projects_are_listed_as_unauthorized() {
        let (_d, conn) = db("grants_default");
        add_session_row(&conn, 1, Some("/p/x"), Some(10), Some(20));
        let list = list_projects(&conn).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].project_path, "/p/x");
        assert!(!list[0].mcp_allowed);
    }

    // 「开启授权」「撤销授权」：关闭再打开库后保持
    #[test]
    fn grant_persists_across_reopen_and_revoke_removes_it() {
        let (d, mut conn) = db("grants_persist");
        add_session_row(&conn, 1, Some("/p/x"), Some(10), Some(20));
        set_project_access(&mut conn, "/p/x", true, 100).unwrap();
        drop(conn);
        let mut conn = schema::open(&d.db()).unwrap();
        assert!(allowed(&conn, "/p/x"));
        set_project_access(&mut conn, "/p/x", false, 200).unwrap();
        assert!(!allowed(&conn, "/p/x"));
        assert_eq!(grant_rows(&conn), 0, "撤销删除这一行");
    }

    // 「重复开启」：不出错，授权时间不变
    #[test]
    fn granting_twice_is_idempotent_and_keeps_the_first_time() {
        let (_d, mut conn) = db("grants_twice");
        add_session_row(&conn, 1, Some("/p/x"), None, None);
        set_project_access(&mut conn, "/p/x", true, 100).unwrap();
        set_project_access(&mut conn, "/p/x", true, 999).unwrap();
        assert!(allowed(&conn, "/p/x"));
        let grants = read_grants(&conn).unwrap();
        assert_eq!(grants, vec![Grant { project_path: "/p/x".into(), granted_at_ms: 100 }]);
    }

    // 「撤销授权」：对一个未授权的项目撤销也不出错
    #[test]
    fn revoking_an_unauthorized_project_is_a_no_op() {
        let (_d, mut conn) = db("grants_revoke_noop");
        add_session_row(&conn, 1, Some("/p/x"), None, None);
        set_project_access(&mut conn, "/p/x", false, 1).unwrap();
        set_project_access(&mut conn, "/p/never-seen", false, 1).unwrap();
        assert_eq!(grant_rows(&conn), 0);
    }

    // 「不认识的项目」「空路径」：返回错误，不留记录
    #[test]
    fn unknown_and_empty_paths_are_rejected_without_leaving_a_row() {
        let (_d, mut conn) = db("grants_reject");
        add_session_row(&conn, 1, Some("/p/x"), None, None);
        assert!(matches!(set_project_access(&mut conn, "/p/none", true, 1), Err(StoreError::UnknownProject)));
        assert!(matches!(set_project_access(&mut conn, "", true, 1), Err(StoreError::InvalidProject)));
        assert_eq!(grant_rows(&conn), 0);
        // 没有项目路径的会话不能被授权：空串先于 NULL 被拒绝
        add_session_row(&conn, 2, None, None, None);
        assert!(set_project_access(&mut conn, "", true, 1).is_err());
        assert_eq!(grant_rows(&conn), 0);
    }

    // 「路径写法不同」：按原始字符串完全匹配
    #[test]
    fn differently_written_paths_are_different_projects() {
        let (_d, mut conn) = db("grants_case");
        add_session_row(&conn, 1, Some("/p/Alpha"), None, None);
        add_session_row(&conn, 2, Some("/p/alpha"), None, None);
        set_project_access(&mut conn, "/p/Alpha", true, 1).unwrap();
        assert!(allowed(&conn, "/p/Alpha"));
        assert!(!allowed(&conn, "/p/alpha"));
        // 写法不对的路径不是库里的项目，不能借此授权
        assert!(matches!(set_project_access(&mut conn, "/p/Alpha/", true, 1), Err(StoreError::UnknownProject)));
        assert!(matches!(set_project_access(&mut conn, " /p/Alpha", true, 1), Err(StoreError::UnknownProject)));
    }

    // 「列表内容」：会话数、最近活动、排序、没有项目路径的会话不出现
    #[test]
    fn list_has_counts_last_activity_order_and_skips_unattributed_sessions() {
        let (_d, mut conn) = db("grants_list");
        add_session_row(&conn, 1, Some("/p/old"), Some(100), Some(200));
        add_session_row(&conn, 2, Some("/p/new"), Some(500), None);
        add_session_row(&conn, 3, Some("/p/new"), Some(300), Some(900));
        add_session_row(&conn, 4, Some("/p/none-time"), None, None);
        add_session_row(&conn, 5, None, Some(5000), Some(6000));
        set_project_access(&mut conn, "/p/old", true, 1).unwrap();
        let list = list_projects(&conn).unwrap();
        let rows: Vec<(String, i64, Option<i64>, bool)> =
            list.into_iter().map(|p| (p.project_path, p.session_count, p.last_active_ms, p.mcp_allowed)).collect();
        assert_eq!(
            rows,
            vec![
                ("/p/new".to_string(), 2, Some(900), false),
                ("/p/old".to_string(), 1, Some(200), true),
                ("/p/none-time".to_string(), 1, None, false),
            ]
        );
    }

    // 「会话已清理的已授权项目」：仍在列表里，会话数为 0，可以撤销
    #[test]
    fn authorized_project_without_sessions_stays_listed_and_revocable() {
        let (_d, mut conn) = db("grants_orphan");
        add_session_row(&conn, 1, Some("/p/gone"), Some(1), Some(2));
        set_project_access(&mut conn, "/p/gone", true, 1).unwrap();
        conn.execute("DELETE FROM sessions", []).unwrap();
        let list = list_projects(&conn).unwrap();
        assert_eq!(list, vec![ProjectInfo { project_path: "/p/gone".into(), session_count: 0, last_active_ms: None, mcp_allowed: true }]);
        set_project_access(&mut conn, "/p/gone", true, 5).unwrap(); // 仍认得，重复授权不报错
        set_project_access(&mut conn, "/p/gone", false, 6).unwrap();
        assert!(list_projects(&conn).unwrap().is_empty());
    }

    // 重建带授权用的读写：读出全部，写进另一个库
    #[test]
    fn grants_can_be_read_and_written_to_another_database() {
        let (_d1, mut a) = db("grants_rw_a");
        let (_d2, mut b) = db("grants_rw_b");
        add_session_row(&a, 1, Some("/p/x"), None, None);
        add_session_row(&a, 2, Some("/p/y"), None, None);
        set_project_access(&mut a, "/p/x", true, 11).unwrap();
        set_project_access(&mut a, "/p/y", true, 22).unwrap();
        let mut grants = read_grants(&a).unwrap();
        grants.sort_by(|l, r| l.project_path.cmp(&r.project_path));
        assert_eq!(grants.len(), 2);
        let tx = b.transaction().unwrap();
        write_grants(&tx, &grants).unwrap();
        tx.commit().unwrap();
        let mut copied = read_grants(&b).unwrap();
        copied.sort_by(|l, r| l.project_path.cmp(&r.project_path));
        assert_eq!(copied, grants);
    }

    // 撤销只删这一个项目的授权，不动别的
    #[test]
    fn revoking_one_project_keeps_the_others() {
        let (_d, mut conn) = db("grants_revoke_one");
        add_session_row(&conn, 1, Some("/p/x"), None, None);
        add_session_row(&conn, 2, Some("/p/y"), None, None);
        set_project_access(&mut conn, "/p/x", true, 1).unwrap();
        set_project_access(&mut conn, "/p/y", true, 2).unwrap();
        set_project_access(&mut conn, "/p/x", false, 3).unwrap();
        assert!(!allowed(&conn, "/p/x"));
        assert!(allowed(&conn, "/p/y"));
        // 对一个没有授权的项目撤销也不影响别的
        set_project_access(&mut conn, "/p/x", false, 4).unwrap();
        assert!(allowed(&conn, "/p/y"));
    }

    // 授权在另一个连接中途提交写入时不会因为延迟事务而失败（立即事务）
    #[test]
    fn granting_survives_a_concurrent_write_from_another_connection() {
        let (d, mut conn) = db("grants_busy");
        add_session_row(&conn, 1, Some("/p/x"), None, None);
        let other_db = d.db();
        let t = std::thread::spawn(move || {
            let c = schema::open(&other_db).unwrap();
            for i in 0..600 {
                add_session_row(&c, 1000 + i, Some("/p/other"), None, None);
            }
        });
        // 另一个连接不停提交写入；延迟事务在“先读后写”的中间被它提交就会 database is locked
        for i in 0..300 {
            set_project_access(&mut conn, "/p/x", i % 2 == 0, i).unwrap();
        }
        t.join().unwrap();
    }
}
