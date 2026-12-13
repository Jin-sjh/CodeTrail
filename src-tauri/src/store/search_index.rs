//! 检索单元与全文索引的同步（N5b design.md D3）。
//!
//! 索引只覆盖有效的那份。内容表删除行时不连带删除检索单元和索引行，
//! 所有的增删都集中在 [`refresh`]：每次采集重算有效份之后、迁移时各执行一次。

use rusqlite::Transaction;

use super::StoreError;

/// 过期单元至少这么多、且占全部单元的四分之一以上时，清空索引后整体重建，
/// 否则逐个删除。FTS5 逐行删除很慢（评审实验：11k 个单元逐行删约 21 s，整体建索引约 7 s）。
pub(crate) const REBUILD_MIN_STALE: usize = 1000;

/// 一次同步的结果，供测试和冒烟运行核对。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct RefreshCounts {
    /// 删除的过期单元数（整体重建时是重建前的全部单元数）。
    pub removed: usize,
    /// 新建的单元数（同时写进索引）。
    pub created: usize,
    /// 这次是否清空索引后整体重建。
    pub rebuilt: bool,
}

/// 让检索单元与有效份一一对应，并把新单元的检索文本写进索引。可以重复执行。
pub(crate) fn refresh(tx: &Transaction) -> Result<RefreshCounts, StoreError> {
    refresh_with(tx, REBUILD_MIN_STALE)
}

fn refresh_with(tx: &Transaction, min_stale: usize) -> Result<RefreshCounts, StoreError> {
    let mut counts = RefreshCounts::default();

    // 1. 过期的单元：目标行不存在，或已不是有效份（NOT EXISTS 同时覆盖两种）
    let stale: Vec<i64> = tx
        .prepare(
            "SELECT u.id FROM search_units u
              WHERE (u.kind = 'turn'
                     AND NOT EXISTS (SELECT 1 FROM turns t WHERE t.id = u.turn_id AND t.is_canonical = 1))
                 OR (u.kind = 'action'
                     AND NOT EXISTS (SELECT 1 FROM actions a WHERE a.id = u.action_id AND a.is_canonical = 1))",
        )?
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;

    // 2. 过期的多就清空重建，少就逐个删
    if !stale.is_empty() {
        let total: i64 = tx.query_row("SELECT COUNT(*) FROM search_units", [], |r| r.get(0))?;
        if stale.len() >= min_stale && stale.len() as i64 * 4 >= total {
            tx.execute("INSERT INTO search_fts (search_fts) VALUES ('delete-all')", [])?;
            counts.removed = tx.execute("DELETE FROM search_units", [])?;
            counts.rebuilt = true;
        } else {
            let mut del_fts = tx.prepare_cached("DELETE FROM search_fts WHERE rowid = ?1")?;
            let mut del_unit = tx.prepare_cached("DELETE FROM search_units WHERE id = ?1")?;
            for id in &stale {
                del_fts.execute([id])?;
                counts.removed += del_unit.execute([id])?;
            }
        }
    }

    // 3. 为还没有单元的有效行建单元；AUTOINCREMENT 保证新单元的 id 都大于之前的最大值
    let max_before: i64 = tx.query_row("SELECT coalesce(max(id), 0) FROM search_units", [], |r| r.get(0))?;
    counts.created += tx.execute(
        "INSERT INTO search_units (kind, turn_id)
         SELECT 'turn', t.id FROM turns t
          WHERE t.is_canonical = 1 AND NOT EXISTS (SELECT 1 FROM search_units u WHERE u.turn_id = t.id)
          ORDER BY t.id",
        [],
    )?;
    counts.created += tx.execute(
        "INSERT INTO search_units (kind, action_id)
         SELECT 'action', a.id FROM actions a
          WHERE a.is_canonical = 1 AND NOT EXISTS (SELECT 1 FROM search_units u WHERE u.action_id = a.id)
          ORDER BY a.id",
        [],
    )?;

    // 4. 新单元的检索文本写进索引
    if counts.created > 0 {
        tx.execute(
            "INSERT INTO search_fts (rowid, body) SELECT id, body FROM search_unit_bodies WHERE id > ?1",
            [max_before],
        )?;
    }
    Ok(counts)
}

#[cfg(test)]
/// 单元与有效份一一对应，每个单元恰有一条索引行，索引完整。
pub(crate) fn assert_index_consistent(conn: &rusqlite::Connection) {
    let one = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
    let canonical = one(
        "SELECT (SELECT COUNT(*) FROM turns WHERE is_canonical = 1) + (SELECT COUNT(*) FROM actions WHERE is_canonical = 1)",
    );
    let units = one("SELECT COUNT(*) FROM search_units");
    assert_eq!(units, canonical, "单元数应等于有效轮次数加有效动作数");
    let covered = one(
        "SELECT COUNT(*) FROM search_units u
          WHERE (u.kind = 'turn' AND EXISTS (SELECT 1 FROM turns t WHERE t.id = u.turn_id AND t.is_canonical = 1))
             OR (u.kind = 'action' AND EXISTS (SELECT 1 FROM actions a WHERE a.id = u.action_id AND a.is_canonical = 1))",
    );
    assert_eq!(covered, units, "每个单元的目标都应是有效份");
    assert_eq!(one("SELECT COUNT(*) FROM search_fts_docsize"), units, "索引行数应等于单元数");
    let orphans = one(
        "SELECT COUNT(*) FROM search_fts_docsize d WHERE NOT EXISTS (SELECT 1 FROM search_units u WHERE u.id = d.id)",
    );
    assert_eq!(orphans, 0, "不应有没有单元的索引行");
    conn.execute("INSERT INTO search_fts (search_fts) VALUES ('integrity-check')", []).unwrap();
}

#[cfg(test)]
mod tests {
    use rusqlite::{params, Connection};

    use super::*;
    use crate::store::schema;
    use crate::store::test_util::TempDir;

    fn session(conn: &Connection, name: &str) -> i64 {
        conn.execute(
            "INSERT INTO source_files (source, path, status, missing) VALUES ('claude_code', ?1, 'ok', 0)",
            [name],
        )
        .unwrap();
        let file_id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO sessions (file_id, source, source_session_id, models, observed_session_ids, diagnostics,
                                   status_kind, schema_version, source_path)
             VALUES (?1, 'claude_code', ?2, '[]', '[]', '[]', 'complete', 1, ?2)",
            params![file_id, name],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    fn turn(conn: &Connection, session_id: i64, idx: i64, canonical: bool, user: &str, assistant: Option<&str>) -> i64 {
        conn.execute(
            "INSERT INTO turns (session_id, source, idx, kind, is_copy, is_canonical, image_count, user_text, assistant_text)
             VALUES (?1, 'claude_code', ?2, 'user', 0, ?3, 0, ?4, ?5)",
            params![session_id, idx, canonical, user, assistant],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    #[allow(clippy::too_many_arguments)]
    fn action(conn: &Connection, turn_id: i64, idx: i64, canonical: bool, tool: &str, input: &str, output: Option<&str>) -> i64 {
        let session_id: i64 = conn.query_row("SELECT session_id FROM turns WHERE id = ?1", [turn_id], |r| r.get(0)).unwrap();
        conn.execute(
            "INSERT INTO actions (turn_id, session_id, source, idx, call_id, is_copy, is_canonical, kind, tool_name,
                                  input, output, output_has_non_text)
             VALUES (?1, ?2, 'claude_code', ?3, ?4, 0, ?5, 'other', ?6, ?7, ?8, 0)",
            params![turn_id, session_id, idx, format!("call-{}-{}", turn_id, idx), canonical, tool, input, output],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    /// 一个会话：两轮，每轮两个动作，全部有效。返回会话 id。
    fn small_session(conn: &Connection, name: &str) -> i64 {
        let s = session(conn, name);
        for t in 0..2 {
            let tid = turn(conn, s, t, true, &format!("{} 第 {} 轮的提问", name, t), Some("回答"));
            for a in 0..2 {
                action(conn, tid, a, true, "Bash", r#"{"command":"cargo test"}"#, Some("ok"));
            }
        }
        s
    }

    fn run(conn: &mut Connection, min_stale: usize) -> RefreshCounts {
        let tx = conn.transaction().unwrap();
        let counts = refresh_with(&tx, min_stale).unwrap();
        tx.commit().unwrap();
        counts
    }

    fn one(conn: &Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    fn body_of_turn(conn: &Connection, turn_id: i64) -> String {
        conn.query_row(
            "SELECT b.body FROM search_unit_bodies b JOIN search_units u ON u.id = b.id WHERE u.turn_id = ?1",
            [turn_id],
            |r| r.get(0),
        )
        .unwrap()
    }

    fn body_of_action(conn: &Connection, action_id: i64) -> String {
        conn.query_row(
            "SELECT b.body FROM search_unit_bodies b JOIN search_units u ON u.id = b.id WHERE u.action_id = ?1",
            [action_id],
            |r| r.get(0),
        )
        .unwrap()
    }

    fn matches(conn: &Connection, phrase: &str) -> i64 {
        conn.query_row("SELECT COUNT(*) FROM search_fts WHERE search_fts MATCH ?1", [format!("\"{}\"", phrase)], |r| r.get(0))
            .unwrap()
    }

    // D2：轮次的检索文本是用户文本加助手文本
    #[test]
    fn turn_body_is_user_and_assistant_text() {
        let dir = TempDir::new("si_turn_body");
        let mut conn = schema::open(&dir.db()).unwrap();
        let s = session(&conn, "a.jsonl");
        let t1 = turn(&conn, s, 0, true, "提问", Some("回答"));
        let t2 = turn(&conn, s, 1, true, "只有提问", None);
        run(&mut conn, REBUILD_MIN_STALE);
        assert_eq!(body_of_turn(&conn, t1), "提问\n回答");
        assert_eq!(body_of_turn(&conn, t2), "只有提问\n");
    }

    // D2：动作的检索文本是工具名、参数里的字符串值（反转义、按顺序、不含键名）和输出
    #[test]
    fn action_body_uses_unescaped_string_values_in_order() {
        let dir = TempDir::new("si_action_body");
        let mut conn = schema::open(&dir.db()).unwrap();
        let s = session(&conn, "a.jsonl");
        let t = turn(&conn, s, 0, true, "q", None);
        let input = r#"{"file_path":"D:\\proj\\src\\main.rs","command":"cargo test","n":5,"list":["x",{"k":"y"}],"flag":true}"#;
        let a1 = action(&conn, t, 0, true, "Read", input, Some("输出"));
        let a2 = action(&conn, t, 1, true, "Odd", "not json", None);
        run(&mut conn, REBUILD_MIN_STALE);
        let body = body_of_action(&conn, a1);
        assert_eq!(body, "Read\nD:\\proj\\src\\main.rs\ncargo test\nx\ny\n输出");
        assert!(!body.contains("file_path") && !body.contains("command"), "键名不应进检索文本");
        assert_eq!(body_of_action(&conn, a2), "Odd\nnot json\n");
        assert_eq!(matches(&conn, "D:\\proj\\src\\main.rs"), 1, "按单个反斜杠的路径应能搜到");
    }

    // D3：只有有效份有单元
    #[test]
    fn only_canonical_rows_get_units() {
        let dir = TempDir::new("si_canonical");
        let mut conn = schema::open(&dir.db()).unwrap();
        let s1 = session(&conn, "a.jsonl");
        let s2 = session(&conn, "b.jsonl");
        let valid = turn(&conn, s1, 0, true, "同一轮", None);
        let copy = turn(&conn, s2, 0, false, "同一轮", None);
        action(&conn, valid, 0, true, "Bash", "{}", None);
        action(&conn, copy, 0, false, "Bash", "{}", None);
        let counts = run(&mut conn, REBUILD_MIN_STALE);
        assert_eq!(counts, RefreshCounts { removed: 0, created: 2, rebuilt: false });
        assert_eq!(one(&conn, &format!("SELECT COUNT(*) FROM search_units WHERE turn_id = {}", copy)), 0);
        assert_eq!(matches(&conn, "同一轮"), 1);
        assert_index_consistent(&conn);
    }

    // D3：过期单元少时逐个删除；目标被删掉、目标变成非有效份都算过期
    #[test]
    fn few_stale_units_are_removed_one_by_one() {
        let dir = TempDir::new("si_stale_few");
        let mut conn = schema::open(&dir.db()).unwrap();
        let gone = small_session(&conn, "gone.jsonl");
        let kept = small_session(&conn, "kept.jsonl");
        for i in 0..4 {
            small_session(&conn, &format!("other{}.jsonl", i));
        }
        run(&mut conn, REBUILD_MIN_STALE);
        assert_index_consistent(&conn);
        let before = one(&conn, "SELECT COUNT(*) FROM search_units");

        conn.execute("DELETE FROM sessions WHERE id = ?1", [gone]).unwrap();
        let demoted: i64 = conn
            .query_row("SELECT id FROM turns WHERE session_id = ?1 AND idx = 0", [kept], |r| r.get(0))
            .unwrap();
        conn.execute("UPDATE turns SET is_canonical = 0 WHERE id = ?1", [demoted]).unwrap();

        let counts = run(&mut conn, REBUILD_MIN_STALE);
        assert_eq!(counts, RefreshCounts { removed: 7, created: 0, rebuilt: false }, "删掉的会话 6 个单元 + 降级的一轮");
        assert_eq!(one(&conn, "SELECT COUNT(*) FROM search_units"), before - 7);
        assert_eq!(matches(&conn, "gone.jsonl 第 0 轮"), 0);
        assert_eq!(matches(&conn, "kept.jsonl 第 0 轮"), 0);
        assert_eq!(matches(&conn, "kept.jsonl 第 1 轮"), 1);
        assert_index_consistent(&conn);
    }

    // D3：过期单元多时清空索引后整体重建
    #[test]
    fn many_stale_units_trigger_a_full_rebuild() {
        let dir = TempDir::new("si_stale_many");
        let mut conn = schema::open(&dir.db()).unwrap();
        let sessions: Vec<i64> = (0..4).map(|i| small_session(&conn, &format!("s{}.jsonl", i))).collect();
        run(&mut conn, REBUILD_MIN_STALE);
        // 删掉一半会话，再把它们重新写一遍（相当于重新采集，内容相同、id 不同）
        for (i, s) in sessions.iter().take(2).enumerate() {
            conn.execute("DELETE FROM source_files WHERE id = (SELECT file_id FROM sessions WHERE id = ?1)", [s]).unwrap();
            small_session(&conn, &format!("s{}.jsonl", i));
        }
        let counts = run(&mut conn, 1);
        assert!(counts.rebuilt, "{:?}", counts);
        assert_eq!((counts.removed, counts.created), (24, 24), "重建前的全部单元被清掉，再为全部有效份建单元");
        assert_eq!(matches(&conn, "s0.jsonl 第 1 轮"), 1, "重新写入的内容只出现一次");
        assert_index_consistent(&conn);
    }

    // D3：没有变化时不写库
    #[test]
    fn refresh_without_changes_writes_nothing() {
        let dir = TempDir::new("si_noop");
        let mut conn = schema::open(&dir.db()).unwrap();
        small_session(&conn, "a.jsonl");
        run(&mut conn, REBUILD_MIN_STALE);
        let _: (i64, i64, i64) = conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap();
        let counts = run(&mut conn, REBUILD_MIN_STALE);
        assert_eq!(counts, RefreshCounts::default());
        let (_, frames, _): (i64, i64, i64) = conn
            .query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap();
        assert_eq!(frames, 0, "没有变化时 WAL 里不应有新帧");
        assert_index_consistent(&conn);
    }
}
