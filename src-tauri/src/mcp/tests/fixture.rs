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
        "INSERT INTO sessions (file_id, source, source_session_id, project_path, project_key, models, observed_session_ids, diagnostics, status_kind, schema_version, source_path)
         VALUES (?1, 'claude_code', 'n1', NULL, NULL, '[]', '[]', '[]', 'complete', 1, 'n1.jsonl')",
        [fid],
    )
    .unwrap();
    let n1 = conn.last_insert_rowid();
    add_turn(&conn, n1, 0, 1, Some(DAY + 6 * HOUR), "无项目 needle", true);
    sync(&mut conn);
    set_project_access(&mut conn, ALPHA, true, 1).unwrap();
    conn.execute("INSERT INTO project_access (project_key, project_path, granted_at_ms) VALUES (?1, ?1, 1)", [EMPTY]).unwrap();
    drop(conn);
    (dir, db)
}

/// 重新打开库（带写权限），用于测试里撤销授权等。
pub fn writable(db: &std::path::Path) -> Connection {
    Connection::open(db).unwrap()
}

pub const BIG: &str = "/p/big";

/// 在 `build` 的库上再加项目 big（已授权）：会话 h1 有 14 个轮次——轮次 0 有 50 个动作，轮次 1 到 12 各有
/// 1 400 字符的文本，轮次 13 的文本和动作输出里全是需要转义的字符；会话标识都是 d1 的两个来源文件（`DUP_X`、`DUP_Y`）。
pub const DUP_X: &str = "d1-x.jsonl";
pub const DUP_Y: &str = "d1-y.jsonl";

pub fn add_big(db: &std::path::Path) {
    let mut conn = writable(db);
    let h1 = add_session(&conn, "h1.jsonl", "claude_code", BIG);
    conn.execute("UPDATE sessions SET source_session_id = 'h1', started_at_ms = ?2 WHERE id = ?1", rusqlite::params![h1, DAY]).unwrap();
    let t0 = add_turn(&conn, h1, 0, 1, Some(DAY), "大轮次", true);
    for i in 0..50 {
        add_action(&conn, t0, i, 2 + i, Some(DAY + i), "Bash", r#"{"command":"echo"}"#, "ok", &[]);
    }
    for i in 1..=12 {
        let t = add_turn(&conn, h1, i, 100 + i, Some(DAY + i * 1000), &format!("轮次{i} {}", "x".repeat(1400)), true);
        conn.execute("UPDATE turns SET assistant_text = ?2 WHERE id = ?1", rusqlite::params![t, "y".repeat(1400)]).unwrap();
    }
    let dense = "\"\\\n".repeat(500);
    let t13 = add_turn(&conn, h1, 13, 200, Some(DAY + 13_000), &dense, true);
    conn.execute("UPDATE turns SET assistant_text = ?2 WHERE id = ?1", rusqlite::params![t13, dense]).unwrap();
    for i in 0..3 {
        add_action(&conn, t13, i, 201 + i, Some(DAY + 13_000 + i), "Bash", &dense, &dense, &[]);
    }
    for (path, text) in [(DUP_X, "dup x"), (DUP_Y, "dup y")] {
        let d = add_session(&conn, path, "claude_code", BIG);
        conn.execute("UPDATE sessions SET source_session_id = 'd1' WHERE id = ?1", [d]).unwrap();
        add_turn(&conn, d, 0, 1, Some(DAY), text, true);
    }
    sync(&mut conn);
    conn.execute("INSERT INTO project_access (project_key, project_path, granted_at_ms) VALUES (?1, ?1, 1)", [BIG]).unwrap();
}

/// 边界会话（都在已授权项目里）：f1 有一个动作触达 20 个各 600 字符的文件；g1 的轮次序号不连续（0、5、9、10、11），
/// 每个轮次约 2 900 字符；l1 的项目路径有 2 000 字符。
pub fn long_project() -> String {
    format!("/p/{}", "L".repeat(2000))
}

pub fn add_edge(db: &std::path::Path) {
    let mut conn = writable(db);
    let f1 = add_session(&conn, "f1.jsonl", "claude_code", BIG);
    conn.execute("UPDATE sessions SET source_session_id = 'f1' WHERE id = ?1", [f1]).unwrap();
    let ft = add_turn(&conn, f1, 0, 1, Some(DAY), "很多文件", true);
    let files: Vec<String> = (0..20).map(|i| format!("{i:02}{}", "f".repeat(598))).collect();
    let refs: Vec<&str> = files.iter().map(String::as_str).collect();
    add_action(&conn, ft, 0, 2, Some(DAY), &"T".repeat(600), "{}", "ok", &refs);
    let g1 = add_session(&conn, "g1.jsonl", "claude_code", BIG);
    conn.execute("UPDATE sessions SET source_session_id = 'g1' WHERE id = ?1", [g1]).unwrap();
    for idx in [0, 5, 9, 10, 11] {
        let t = add_turn(&conn, g1, idx, 10 + idx, Some(DAY + idx), &format!("g{idx} {}", "x".repeat(1400)), true);
        conn.execute("UPDATE turns SET assistant_text = ?2 WHERE id = ?1", rusqlite::params![t, "y".repeat(1400)]).unwrap();
    }
    let long = long_project();
    let l1 = add_session(&conn, "l1.jsonl", "claude_code", &long);
    conn.execute("UPDATE sessions SET source_session_id = 'l1' WHERE id = ?1", [l1]).unwrap();
    for idx in 0..4 {
        let t = add_turn(&conn, l1, idx, 1 + idx, Some(DAY + idx), &format!("l{idx} {}", "x".repeat(1400)), true);
        conn.execute("UPDATE turns SET assistant_text = ?2 WHERE id = ?1", rusqlite::params![t, "y".repeat(1400)]).unwrap();
    }
    sync(&mut conn);
    conn.execute("INSERT INTO project_access (project_key, project_path, granted_at_ms) VALUES (?1, ?1, 1)", [&long]).unwrap();
}

/// 超长的工具名、会话标识、项目路径、来源文件路径（评审发现这几个字段原来没有截断）。
pub fn huge_project() -> String {
    format!("/p/{}", "H".repeat(30_000))
}

pub fn add_huge(db: &std::path::Path) {
    let mut conn = writable(db);
    let project = huge_project();
    let path = format!("{}.jsonl", "q".repeat(5_000));
    let s = add_session(&conn, &path, "claude_code", &project);
    let id = "i".repeat(9_000);
    conn.execute("UPDATE sessions SET source_session_id = ?2 WHERE id = ?1", rusqlite::params![s, id]).unwrap();
    let t = add_turn(&conn, s, 0, 1, Some(DAY), "hugeword 的一轮", true);
    add_action(&conn, t, 0, 2, Some(DAY), &"T".repeat(50_000), "{}", "hugeword", &["src/h.rs"]);
    for idx in 1..=8 {
        let t = add_turn(&conn, s, idx, 10 + idx, Some(DAY + idx), &format!("大轮次{idx} {}", "x".repeat(1400)), true);
        conn.execute("UPDATE turns SET assistant_text = ?2 WHERE id = ?1", rusqlite::params![t, "y".repeat(1400)]).unwrap();
    }
    sync(&mut conn);
    conn.execute("INSERT INTO project_access (project_key, project_path, granted_at_ms) VALUES (?1, ?1, 1)", [&project]).unwrap();
}
