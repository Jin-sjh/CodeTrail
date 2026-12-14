//! 测试夹具：在临时目录里建库。要写库，所以放在不受源码白名单扫描的 `tests/` 目录（只在测试里编译）。

use rusqlite::Connection;

use crate::store::grants::set_project_access;
use crate::store::schema;
use crate::store::search::tests::{add_action, add_session, add_turn, sync};
use crate::store::test_util::TempDir;

/// 2026-12-14 00:00:00 UTC，毫秒。
pub const DAY: i64 = 1_797_206_400_000;
pub const HOUR: i64 = 3_600_000;

pub const ALPHA: &str = "/p/alpha";
pub const BETA: &str = "/p/beta";
pub const EMPTY: &str = "/p/empty";

/// 项目 alpha（已授权）：claude_code 会话 a1（三个轮次、有写入和读取动作）、cursor 会话 a2；
/// 项目 beta（未授权）：会话 b1；项目 empty（已授权、没有会话）；一个没有项目路径的会话。
/// 每个会话的文本里都有关键词 `needle`，用来证明搜索只在已授权项目里命中。
pub fn build(name: &str) -> (TempDir, std::path::PathBuf) {
    let dir = TempDir::new(name);
    let db = dir.db();
    let mut conn = schema::open(&db).unwrap();
    let a1 = add_session(&conn, "a1.jsonl", "claude_code", ALPHA);
    conn.execute("UPDATE sessions SET source_session_id = 'a1', started_at_ms = ?2, ended_at_ms = ?3 WHERE id = ?1", rusqlite::params![a1, DAY, DAY + 4 * HOUR + 1000]).unwrap();
    let t0 = add_turn(&conn, a1, 0, 1, Some(DAY), "alpha 第一轮 needle", true);
    add_action(&conn, t0, 0, 2, Some(DAY + 1000), "Edit", r#"{"file_path":"src/a.rs"}"#, "ok", &["src/a.rs"]);
    let t1 = add_turn(&conn, a1, 1, 3, Some(DAY + 2 * HOUR), "alpha 第二轮 needle", true);
    add_action(&conn, t1, 0, 4, Some(DAY + 2 * HOUR + 1000), "Read", r#"{"file_path":"src/a.rs"}"#, "needle 内容", &["src/a.rs"]);
    conn.execute("UPDATE file_touches SET access = 'read' WHERE action_id = (SELECT id FROM actions WHERE tool_name = 'Read')", []).unwrap();
    let bad = add_action(&conn, t1, 1, 5, Some(DAY + 2 * HOUR + 2000), "Write", r#"{"file_path":"src/a.rs"}"#, "boom", &["src/a.rs"]);
    conn.execute("UPDATE actions SET is_error = 1 WHERE id = ?1", [bad]).unwrap();
    let t2 = add_turn(&conn, a1, 2, 6, Some(DAY + 4 * HOUR), "alpha 第三轮 needle", true);
    add_action(&conn, t2, 0, 7, Some(DAY + 4 * HOUR + 1000), "Write", r#"{"file_path":"src/a.rs"}"#, "ok", &["src/a.rs"]);
    let a2 = add_session(&conn, "a2.jsonl", "cursor", ALPHA);
    conn.execute("UPDATE sessions SET source_session_id = 'a2', started_at_ms = ?2 WHERE id = ?1", rusqlite::params![a2, DAY + 3 * HOUR]).unwrap();
    add_turn(&conn, a2, 0, 1, Some(DAY + 3 * HOUR), "cursor 的一轮 needle", true);
    let b1 = add_session(&conn, "b1.jsonl", "claude_code", BETA);
    conn.execute("UPDATE sessions SET source_session_id = 'b1' WHERE id = ?1", [b1]).unwrap();
    let bt = add_turn(&conn, b1, 0, 1, Some(DAY + 5 * HOUR), "beta 的机密 needle", true);
    add_action(&conn, bt, 0, 2, Some(DAY + 5 * HOUR + 1000), "Edit", r#"{"file_path":"src/a.rs"}"#, "ok", &["src/a.rs"]);
    conn.execute("INSERT INTO source_files (source, path, status, missing) VALUES ('claude_code', 'n1.jsonl', 'ok', 0)", []).unwrap();
    let fid = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO sessions (file_id, source, source_session_id, project_path, models, observed_session_ids, diagnostics, status_kind, schema_version, source_path)
         VALUES (?1, 'claude_code', 'n1', NULL, '[]', '[]', '[]', 'complete', 1, 'n1.jsonl')",
        [fid],
    )
    .unwrap();
    let n1 = conn.last_insert_rowid();
    add_turn(&conn, n1, 0, 1, Some(DAY + 6 * HOUR), "无项目 needle", true);
    sync(&mut conn);
    set_project_access(&mut conn, ALPHA, true, 1).unwrap();
    conn.execute("INSERT INTO project_access (project_path, granted_at_ms) VALUES (?1, 1)", [EMPTY]).unwrap();
    drop(conn);
    (dir, db)
}

/// 重新打开库（带写权限），用于测试里撤销授权等。
pub fn writable(db: &std::path::Path) -> Connection {
    Connection::open(db).unwrap()
}
