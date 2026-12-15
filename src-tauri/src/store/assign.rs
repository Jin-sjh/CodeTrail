//! 手动指定会话的项目（N5 设计 D4）。
//!
//! 指定只改视图 `session_projects` 的结果，`sessions.project_path` 保留解析器给出的值。
//! 指定按（来源、会话编号、源文件路径）对应会话；重新采集会重写会话行，但不会丢失指定。

use rusqlite::{params, Connection, Transaction};

use super::path::canonical;
use super::StoreError;

/// 一条手动指定（重建时复制用）。键不保存：写入新库时按新规则从显示路径重算（设计 D4）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assignment {
    pub source: String,
    pub source_session_id: String,
    pub source_path: String,
    pub project_path: String,
    pub assigned_at_ms: i64,
}

/// 读出全部手动指定。
pub fn read_assignments(conn: &Connection) -> Result<Vec<Assignment>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT source, source_session_id, source_path, project_path, assigned_at_ms
           FROM session_project_assignments ORDER BY source, source_session_id, source_path",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(Assignment {
            source: r.get(0)?,
            source_session_id: r.get(1)?,
            source_path: r.get(2)?,
            project_path: r.get(3)?,
            assigned_at_ms: r.get(4)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// 把手动指定写进新库。键从显示路径按新规则重算；任何一条无法规范化都返回错误，由调用方放弃这次重建。
pub fn write_assignments(tx: &Transaction, list: &[Assignment]) -> Result<(), StoreError> {
    let mut stmt = tx.prepare(
        "INSERT INTO session_project_assignments (source, source_session_id, source_path, project_key, project_path, assigned_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    for a in list {
        let Some(c) = canonical(&a.project_path) else {
            return Err(StoreError::InvalidProject);
        };
        stmt.execute(params![a.source, a.source_session_id, a.source_path, c.key, c.display, a.assigned_at_ms])?;
    }
    Ok(())
}

/// 把一个会话指定到项目。目标按规范化规则处理；无法规范化（空白、`.` 等）返回 `InvalidProject`，不留记录。
pub fn assign_session_project(
    conn: &Connection,
    source: &str,
    session_id: &str,
    source_path: &str,
    project_path: &str,
    now_ms: i64,
) -> Result<(), StoreError> {
    let Some(c) = canonical(project_path) else {
        return Err(StoreError::InvalidProject);
    };
    conn.execute(
        "INSERT INTO session_project_assignments (source, source_session_id, source_path, project_key, project_path, assigned_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (source, source_session_id, source_path) DO UPDATE SET
             project_key = excluded.project_key,
             project_path = excluded.project_path,
             assigned_at_ms = excluded.assigned_at_ms",
        params![source, session_id, source_path, c.key, c.display, now_ms],
    )?;
    Ok(())
}

/// 清除指定：会话回到解析器给出的项目（没有则未归属）。没有指定时也不出错。
pub fn clear_session_project(conn: &Connection, source: &str, session_id: &str, source_path: &str) -> Result<(), StoreError> {
    conn.execute(
        "DELETE FROM session_project_assignments WHERE source = ?1 AND source_session_id = ?2 AND source_path = ?3",
        params![source, session_id, source_path],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::ingest::ingest_files;
    use crate::store::schema;
    use crate::store::test_util::{add_session_row, TempDir};
    use crate::trace::claude_code::{SessionFile, SessionKind};

    const NOW: i64 = 1_800_000_000_000;

    fn db(name: &str) -> (TempDir, Connection) {
        let dir = TempDir::new(name);
        let conn = schema::open(&dir.db()).unwrap();
        (dir, conn)
    }

    /// 视图里这个会话的 (键, 显示路径)
    fn view(conn: &Connection, sid: &str) -> (Option<String>, Option<String>) {
        conn.query_row("SELECT project_key, project_path FROM session_projects WHERE source_session_id = ?1", [sid], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
    }

    fn parsed(conn: &Connection, sid: &str) -> Option<String> {
        conn.query_row("SELECT project_path FROM sessions WHERE source_session_id = ?1", [sid], |r| r.get(0)).unwrap()
    }

    fn rows(conn: &Connection) -> i64 {
        conn.query_row("SELECT COUNT(*) FROM session_project_assignments", [], |r| r.get(0)).unwrap()
    }

    // 指定后视图按指定的键；会话的解析器路径不变
    #[test]
    fn assignment_changes_the_view_and_keeps_the_parsed_path() {
        let (_d, conn) = db("assign_view");
        add_session_row(&conn, 1, Some("C:\\Work\\Demo"), Some(1), Some(2));
        assign_session_project(&conn, "claude_code", "s1", "/src/1.jsonl", "/p/Target/", 5).unwrap();
        assert_eq!(view(&conn, "s1"), (Some("/p/Target".into()), Some("/p/Target".into())));
        assert_eq!(parsed(&conn, "s1"), Some("C:/Work/Demo".into()), "sessions.project_path 不被覆盖");
    }

    // 清除后回到解析器的值
    #[test]
    fn clearing_returns_the_session_to_the_parsed_project() {
        let (_d, conn) = db("assign_clear");
        add_session_row(&conn, 1, Some("C:\\Work\\Demo"), Some(1), Some(2));
        assign_session_project(&conn, "claude_code", "s1", "/src/1.jsonl", "/p/Target", 5).unwrap();
        clear_session_project(&conn, "claude_code", "s1", "/src/1.jsonl").unwrap();
        assert_eq!(view(&conn, "s1"), (Some("c:/work/demo".into()), Some("C:/Work/Demo".into())));
        assert_eq!(rows(&conn), 0);
        // 没有指定时清除也不出错
        clear_session_project(&conn, "claude_code", "s1", "/src/1.jsonl").unwrap();
    }

    // 没有解析器值的会话：指定后归属，清除后回到未归属
    #[test]
    fn an_unattributed_session_can_be_assigned_and_cleared() {
        let (_d, conn) = db("assign_unattributed");
        add_session_row(&conn, 2, None, Some(1), Some(2));
        assert_eq!(view(&conn, "s2"), (None, None));
        assign_session_project(&conn, "claude_code", "s2", "/src/2.jsonl", "/p/Target", 5).unwrap();
        assert_eq!(view(&conn, "s2").0, Some("/p/Target".into()));
        clear_session_project(&conn, "claude_code", "s2", "/src/2.jsonl").unwrap();
        assert_eq!(view(&conn, "s2"), (None, None), "清除后回到未归属");
    }

    // 目标为空或无法规范化：返回错误，不留记录
    #[test]
    fn a_blank_or_unusable_target_is_refused_and_leaves_no_record() {
        let (_d, conn) = db("assign_refused");
        add_session_row(&conn, 3, Some("/p/x"), Some(1), Some(2));
        for target in ["", "   ", "."] {
            let r = assign_session_project(&conn, "claude_code", "s3", "/src/3.jsonl", target, 5);
            assert!(matches!(r, Err(StoreError::InvalidProject)), "{target:?}: {r:?}");
        }
        assert_eq!(rows(&conn), 0);
        assert_eq!(view(&conn, "s3").0, Some("/p/x".into()));
    }

    // 再次指定同一个会话：覆盖为新的目标，仍只有一条
    #[test]
    fn assigning_again_replaces_the_target() {
        let (_d, conn) = db("assign_again");
        add_session_row(&conn, 4, Some("/p/x"), Some(1), Some(2));
        assign_session_project(&conn, "claude_code", "s4", "/src/4.jsonl", "/p/a", 5).unwrap();
        assign_session_project(&conn, "claude_code", "s4", "/src/4.jsonl", "/p/b", 6).unwrap();
        assert_eq!(view(&conn, "s4").0, Some("/p/b".into()));
        assert_eq!(rows(&conn), 1);
    }

    // 重新采集（会话行被重写）不丢失指定
    #[test]
    fn an_assignment_survives_a_new_ingest_of_the_session() {
        let dir = TempDir::new("assign_reingest");
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_code/store/sess-orig.jsonl");
        let file = dir.0.join("sess-orig.jsonl");
        std::fs::copy(&src, &file).unwrap();
        let files = vec![SessionFile { path: file.clone(), kind: SessionKind::Main }];
        assert_eq!(ingest_files(&dir.db(), &files, NOW).error, None);
        let conn = schema::open(&dir.db()).unwrap();
        let (source, sid, spath): (String, String, String) = conn
            .query_row("SELECT source, source_session_id, source_path FROM sessions", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap();
        assign_session_project(&conn, &source, &sid, &spath, "/p/Target", 5).unwrap();
        // 文件内容变了（cwd 换了），重新采集会重写会话行
        let text = std::fs::read_to_string(&file).unwrap().replace("\"cwd\":\"/work/demo\"", "\"cwd\":\"/work/other\"");
        std::fs::write(&file, text).unwrap();
        assert_eq!(ingest_files(&dir.db(), &files, NOW + 1).error, None);
        assert_eq!(parsed(&conn, &sid), Some("/work/other".into()), "解析器的值已更新");
        assert_eq!(view(&conn, &sid).0, Some("/p/Target".into()), "指定仍然生效");
        assert_eq!(rows(&conn), 1);
    }
}
