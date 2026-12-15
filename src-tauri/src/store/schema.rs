//! 建库、版本检查、迁移与打开方式（N2 design.md D3、D4；N5b design.md D1、D2、D4、D8）。

use std::path::Path;

use rusqlite::Connection;

use super::path::canonical;
use super::StoreError;

/// 本应用写的库版本（`PRAGMA user_version`）。
pub const DB_VERSION: i64 = 4;

/// WAL 文件在 checkpoint 之后截回到的上限（字节）。
const JOURNAL_SIZE_LIMIT: i64 = 64 * 1024 * 1024;

/// 第 1 版的表、索引和视图（D4、D6）。枚举存 snake_case 字符串，时间是 UTC 毫秒。
const SCHEMA_V1: &str = "
CREATE TABLE source_files (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source TEXT NOT NULL,
    path TEXT NOT NULL UNIQUE,
    size INTEGER,
    mtime_ms INTEGER,
    parser_name TEXT,
    parser_version INTEGER,
    mask_version INTEGER,
    status TEXT NOT NULL,
    error TEXT,
    missing INTEGER NOT NULL DEFAULT 0,
    last_ingested_at_ms INTEGER,
    created_ms INTEGER
);

CREATE TABLE sessions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    file_id INTEGER NOT NULL UNIQUE REFERENCES source_files(id) ON DELETE CASCADE,
    source TEXT NOT NULL,
    source_session_id TEXT NOT NULL,
    parent_session_id TEXT,
    parent_tool_call_id TEXT,
    parent_agent_id TEXT,
    parent_agent_type TEXT,
    project_path TEXT,
    git_branch TEXT,
    title TEXT,
    started_at_ms INTEGER,
    ended_at_ms INTEGER,
    models TEXT NOT NULL,
    observed_session_ids TEXT NOT NULL,
    diagnostics TEXT NOT NULL,
    status_kind TEXT NOT NULL,
    status_reason TEXT,
    schema_version INTEGER NOT NULL,
    source_path TEXT NOT NULL
);

CREATE TABLE turns (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    source TEXT NOT NULL,
    idx INTEGER NOT NULL,
    kind TEXT NOT NULL,
    record_id TEXT,
    origin_session_id TEXT,
    is_copy INTEGER NOT NULL,
    is_canonical INTEGER NOT NULL,
    started_at_ms INTEGER,
    ended_at_ms INTEGER,
    user_text TEXT,
    image_count INTEGER NOT NULL,
    assistant_text TEXT,
    source_line INTEGER
);

CREATE TABLE actions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    turn_id INTEGER NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
    session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    source TEXT NOT NULL,
    idx INTEGER NOT NULL,
    call_id TEXT NOT NULL,
    record_id TEXT,
    origin_session_id TEXT,
    is_copy INTEGER NOT NULL,
    is_canonical INTEGER NOT NULL,
    kind TEXT NOT NULL,
    tool_name TEXT NOT NULL,
    input TEXT NOT NULL,
    output TEXT,
    output_has_non_text INTEGER NOT NULL,
    is_error INTEGER,
    started_at_ms INTEGER,
    completed_at_ms INTEGER,
    source_line INTEGER
);

CREATE TABLE file_touches (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    action_id INTEGER NOT NULL REFERENCES actions(id) ON DELETE CASCADE,
    idx INTEGER NOT NULL,
    path TEXT NOT NULL,
    access TEXT NOT NULL
);

-- 外键子列（级联删除靠它们找子行）；sessions(file_id) 由 UNIQUE 自带
CREATE INDEX idx_turns_session ON turns(session_id, idx);
CREATE INDEX idx_actions_turn ON actions(turn_id, idx);
CREATE INDEX idx_actions_session ON actions(session_id);
CREATE INDEX idx_file_touches_action ON file_touches(action_id, idx);

-- 跨文件身份（D6），不加唯一约束
CREATE INDEX idx_turns_identity ON turns(source, record_id);
CREATE INDEX idx_actions_identity ON actions(source, call_id);

-- 结构化查询
CREATE INDEX idx_sessions_project ON sessions(project_path);
CREATE INDEX idx_sessions_started ON sessions(started_at_ms);
CREATE INDEX idx_actions_kind ON actions(kind);
CREATE INDEX idx_file_touches_path ON file_touches(path);

-- 下游只读有效的那份（D6）
CREATE VIEW canonical_turns AS SELECT * FROM turns WHERE is_canonical = 1;
CREATE VIEW canonical_actions AS SELECT * FROM actions WHERE is_canonical = 1;
";

/// 第 2 版新增的检索对象（N5b D1、D2）。新库在第 1 版之后执行，第 1 版的库迁移时执行，两者结构相同。
///
/// - `search_units`：每个有效的轮次、动作一个检索单元。`turn_id`、`action_id` 不声明外键：
///   删除内容时不连带删除索引行，索引的增删集中在 `search_index::refresh`（FTS5 逐行删除很慢）。
///   内容表的主键是 AUTOINCREMENT、不复用，所以目标已删除的单元不会指到别的行。
/// - `search_fts`：不存原文的 trigram 索引，rowid 就是检索单元的 id。
/// - `search_unit_bodies`：检索文本的唯一定义，建索引、短词匹配、命中片段都从这里取。
///   动作参数取 JSON 里反转义后的字符串值（不含键名），Windows 路径能按原样搜到。
///   视图放在最后：迁移失败的测试靠它最后才建。
const SCHEMA_V2: &str = "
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

CREATE VIEW search_unit_bodies AS
SELECT u.id AS id,
       coalesce(t.user_text, '') || char(10) || coalesce(t.assistant_text, '') AS body
  FROM search_units u JOIN turns t ON t.id = u.turn_id
UNION ALL
SELECT u.id,
       a.tool_name || char(10) ||
       CASE WHEN json_valid(a.input)
            THEN coalesce((SELECT group_concat(j.value, char(10) ORDER BY j.id)
                             FROM json_tree(a.input) j WHERE j.type = 'text'), '')
            ELSE a.input END
       || char(10) || coalesce(a.output, '')
  FROM search_units u JOIN actions a ON a.id = u.action_id;
";

/// 把第 2 版的库降回第 1 版（N5b D8）。回退到旧版本应用之前执行，内容表不变。
/// 执行它的 SQLite 要支持 trigram 和 contentless_delete（3.43 及以上），否则删不掉虚拟表。
/// 回退时由人在 sqlite3 里执行；代码里只有测试和冒烟运行用它。
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) const DOWNGRADE_V2_TO_V1: &str = "
BEGIN;
DROP VIEW search_unit_bodies;
DROP TABLE search_fts;
DROP TABLE search_units;
PRAGMA user_version = 1;
COMMIT;
";

/// 第 3 版新增的项目授权表（N6 design D1）。一行就是一个已授权的项目，没有行是关闭。
/// 结构在这里定下后不再原地改动；要改就升到第 4 版。
const SCHEMA_V3: &str = "
CREATE TABLE project_access (
    project_path TEXT NOT NULL PRIMARY KEY CHECK (project_path <> ''),
    granted_at_ms INTEGER NOT NULL
);
";

/// 第 4 版（N5 设计 D2、D4）：会话与触达加比较键列，授权表按键，手动指定表与 `session_projects` 视图。
/// 这里只改结构；旧数据的键在迁移的下一步（任务 2.2）里重算，授权合并也在那里做。
/// 结构在这里定下后不再原地改动；要改就升到第 5 版。
const SCHEMA_V4: &str = "
ALTER TABLE sessions ADD COLUMN project_key TEXT;
ALTER TABLE file_touches ADD COLUMN path_key TEXT;
CREATE INDEX idx_sessions_project_key ON sessions(project_key);
CREATE INDEX idx_file_touches_path_key ON file_touches(path_key);
CREATE TABLE project_access_v4 (
    project_key TEXT NOT NULL PRIMARY KEY CHECK (project_key <> ''),
    project_path TEXT NOT NULL CHECK (project_path <> ''),
    granted_at_ms INTEGER NOT NULL
);
INSERT INTO project_access_v4 (project_key, project_path, granted_at_ms)
    SELECT project_path, project_path, granted_at_ms FROM project_access;
DROP TABLE project_access;
ALTER TABLE project_access_v4 RENAME TO project_access;
CREATE TABLE session_project_assignments (
    source TEXT NOT NULL,
    source_session_id TEXT NOT NULL,
    source_path TEXT NOT NULL,
    project_key TEXT NOT NULL CHECK (project_key <> ''),
    project_path TEXT NOT NULL CHECK (project_path <> ''),
    assigned_at_ms INTEGER NOT NULL,
    PRIMARY KEY (source, source_session_id, source_path)
);
CREATE VIEW session_projects AS
SELECT s.id AS session_id,
       s.source AS source,
       s.source_session_id AS source_session_id,
       s.source_path AS source_path,
       COALESCE(a.project_key, s.project_key) AS project_key,
       COALESCE(a.project_path, s.project_path) AS project_path
  FROM sessions s
  LEFT JOIN session_project_assignments a
    ON a.source = s.source AND a.source_session_id = s.source_session_id AND a.source_path = s.source_path;
";

/// 把第 4 版的库降回第 3 版（N5 设计 D7）。手动指定随表丢掉；授权按显示路径还原，
/// 同一项目的不同写法若已合并，降级后只剩显示路径那一行。
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) const DOWNGRADE_V4_TO_V3: &str = "
BEGIN;
DROP VIEW session_projects;
DROP TABLE session_project_assignments;
DROP INDEX idx_sessions_project_key;
DROP INDEX idx_file_touches_path_key;
ALTER TABLE sessions DROP COLUMN project_key;
ALTER TABLE file_touches DROP COLUMN path_key;
CREATE TABLE project_access_v3 (
    project_path TEXT NOT NULL PRIMARY KEY CHECK (project_path <> ''),
    granted_at_ms INTEGER NOT NULL
);
INSERT INTO project_access_v3 (project_path, granted_at_ms)
    SELECT project_path, granted_at_ms FROM project_access;
DROP TABLE project_access;
ALTER TABLE project_access_v3 RENAME TO project_access;
PRAGMA user_version = 3;
COMMIT;
";

/// 把第 3 版的库降回第 2 版（N6 D2）。授权记录随表一起丢掉，再升级后所有项目都是关闭的。
/// 回到第 1 版要先执行它，再执行 `DOWNGRADE_V2_TO_V1`。
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) const DOWNGRADE_V3_TO_V2: &str = "
BEGIN;
DROP TABLE project_access;
PRAGMA user_version = 2;
COMMIT;
";

/// 测试用：把新库或第 3 版的库按顺序降回第 1 版。
#[cfg(test)]
pub(crate) fn downgrade_to_v1(conn: &Connection) {
    conn.execute_batch(DOWNGRADE_V4_TO_V3).unwrap();
    conn.execute_batch(DOWNGRADE_V3_TO_V2).unwrap();
    conn.execute_batch(DOWNGRADE_V2_TO_V1).unwrap();
}

/// 打开库：先检查版本，再设置 WAL 等选项，新库建表，第 1 版的库原地迁移（D3、N5b D4）。
/// 版本比应用新时关闭连接并返回错误，不改动库文件。
pub fn open(path: &Path) -> Result<Connection, StoreError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| StoreError::Io(format!("无法创建库目录: {}", e)))?;
    }
    let conn = Connection::open(path)?;
    conn.busy_timeout(std::time::Duration::from_millis(5000))?;
    let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if version > DB_VERSION {
        drop(conn);
        return Err(StoreError::NewerVersion { found: version, supported: DB_VERSION });
    }
    let mode: String = conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0))?;
    if !mode.eq_ignore_ascii_case("wal") {
        return Err(StoreError::Io(format!("无法把库切换到 WAL 模式（当前为 {}）", mode)));
    }
    conn.pragma_update(None, "foreign_keys", true)?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "journal_size_limit", JOURNAL_SIZE_LIMIT)?;
    let mut conn = conn;
    match version {
        0 => {
            // 建表和写版本号在同一个事务里：中途失败时库仍是第 0 版，下次重建。
            // 立即事务并复查版本：别的连接刚建好时直接跳过。
            let tx = begin_immediate(&mut conn)?;
            if version_in(&tx)? == 0 {
                tx.execute_batch(SCHEMA_V1)?;
                tx.execute_batch(SCHEMA_V2)?;
                tx.execute_batch(SCHEMA_V3)?;
                tx.execute_batch(SCHEMA_V4)?;
                tx.pragma_update(None, "user_version", DB_VERSION)?;
            }
            tx.commit()?;
        }
        1 => {
            migrate_v1_to_v2(&mut conn)?;
            migrate_v2_to_v3(&mut conn)?;
            migrate_v3_to_v4(&mut conn)?;
        }
        V2 => {
            if !search_units_has_identity(&conn)? {
                repair_interim_v2(&mut conn)?;
            }
            migrate_v2_to_v3(&mut conn)?;
            migrate_v3_to_v4(&mut conn)?;
        }
        3 => migrate_v3_to_v4(&mut conn)?,
        _ => {}
    }
    Ok(conn)
}

/// 第 1 版迁移的目标版本；`DB_VERSION` 已是 3，这一步仍写 2，再由下一步迁移接着升。
const V2: i64 = 2;

/// 开一个立即事务（一开始就拿写锁）。迁移要先读版本再写：用默认的延迟事务时，别的连接在中间提交会让写入
/// 直接报 `database is locked`，忙等待也不起作用（N6 评审实验）。
fn begin_immediate(conn: &mut Connection) -> Result<rusqlite::Transaction<'_>, rusqlite::Error> {
    conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
}

/// 事务里读到的版本号：拿到写锁之后读，别的连接已经迁移过时能看出来。
fn version_in(tx: &rusqlite::Transaction<'_>) -> Result<i64, rusqlite::Error> {
    tx.pragma_query_value(None, "user_version", |r| r.get(0))
}

/// 检索单元表有没有 `ident` 列。开发中间版本写出的第 2 版库没有（N5b 任务 2.3 之前）。
fn search_units_has_identity(conn: &Connection) -> Result<bool, StoreError> {
    let n: i64 =
        conn.query_row("SELECT COUNT(*) FROM pragma_table_info('search_units') WHERE name = 'ident'", [], |r| r.get(0))?;
    Ok(n > 0)
}

/// 中间版本的第 2 版库：在一个事务里删掉三个检索对象、按现在的结构重建、重新建单元和索引。
/// 检索对象全由内容表派生，内容表不动；失败时回滚，库保持原样。
fn repair_interim_v2(conn: &mut Connection) -> Result<(), StoreError> {
    let failed = |e: rusqlite::Error| StoreError::MigrationFailed(e.to_string());
    let tx = begin_immediate(conn).map_err(failed)?;
    // 复查：别的连接已经修复过（或已迁走）时直接成功
    if version_in(&tx).map_err(failed)? != V2 || search_units_has_identity(&tx).map_err(|e| StoreError::MigrationFailed(e.to_string()))? {
        return Ok(());
    }
    tx.execute_batch("DROP VIEW search_unit_bodies; DROP TABLE search_fts; DROP TABLE search_units;").map_err(failed)?;
    tx.execute_batch(SCHEMA_V2).map_err(failed)?;
    super::search_index::refresh(&tx).map_err(|e| StoreError::MigrationFailed(e.to_string()))?;
    tx.commit().map_err(failed)
}

/// 第 1 版原地迁移到第 2 版（N5b D4）：建检索对象、为已有的有效份建单元和索引、写版本号，
/// 全部在一个事务里。任何一步失败都回滚，库仍是第 1 版、内容不变。
fn migrate_v1_to_v2(conn: &mut Connection) -> Result<(), StoreError> {
    let failed = |e: rusqlite::Error| StoreError::MigrationFailed(e.to_string());
    let tx = begin_immediate(conn).map_err(failed)?;
    if version_in(&tx).map_err(failed)? != 1 {
        return Ok(());
    }
    tx.execute_batch(SCHEMA_V2).map_err(failed)?;
    super::search_index::refresh(&tx).map_err(|e| StoreError::MigrationFailed(e.to_string()))?;
    tx.pragma_update(None, "user_version", V2).map_err(failed)?;
    tx.commit().map_err(failed)
}

/// 第 2 版迁移到第 3 版（N6 D2）：建授权表、写版本号，一个事务；失败回滚，库仍是第 2 版。
/// 迁移后所有项目都是未授权。立即事务加复查，并发打开时后到的一方等锁后跳过。
fn migrate_v2_to_v3(conn: &mut Connection) -> Result<(), StoreError> {
    let failed = |e: rusqlite::Error| StoreError::MigrationFailed(e.to_string());
    let tx = begin_immediate(conn).map_err(failed)?;
    if version_in(&tx).map_err(failed)? != V2 {
        return Ok(());
    }
    tx.execute_batch(SCHEMA_V3).map_err(failed)?;
    tx.pragma_update(None, "user_version", 3).map_err(failed)?;
    tx.commit().map_err(failed)
}

// 测试用：让下一次第 3 版到第 4 版的迁移在写版本号之前失败（验证整个事务回滚）。
#[cfg(test)]
thread_local! {
    pub(crate) static FAIL_V4_MIGRATION: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// 第 3 版迁移到第 4 版（N5 设计 D3）：结构、路径与键、授权合并、版本号，全部在一个立即事务里。
fn migrate_v3_to_v4(conn: &mut Connection) -> Result<(), StoreError> {
    let failed = |e: rusqlite::Error| StoreError::MigrationFailed(e.to_string());
    let tx = begin_immediate(conn).map_err(failed)?;
    if version_in(&tx).map_err(failed)? != 3 {
        return Ok(());
    }
    tx.execute_batch(SCHEMA_V4).map_err(failed)?;
    rewrite_paths_v4(&tx).map_err(failed)?;
    merge_grants_v4(&tx).map_err(failed)?;
    #[cfg(test)]
    if FAIL_V4_MIGRATION.with(|f| f.replace(false)) {
        return Err(StoreError::MigrationFailed("测试注入的失败".into()));
    }
    tx.pragma_update(None, "user_version", DB_VERSION).map_err(failed)?;
    tx.commit().map_err(failed)
}

/// 把会话的项目路径和文件触达的路径改成规范形式，并填上键。映射按不同的原始值算一次；
/// 规范化不做 IO，所以在事务里算不会长时间占写锁。空白路径没有项目：会话的路径和键置为空。
fn rewrite_paths_v4(tx: &rusqlite::Transaction<'_>) -> rusqlite::Result<()> {
    for raw in distinct_values(tx, "SELECT DISTINCT project_path FROM sessions WHERE project_path IS NOT NULL")? {
        match canonical(&raw) {
            Some(c) => tx.execute(
                "UPDATE sessions SET project_path = ?1, project_key = ?2 WHERE project_path = ?3",
                rusqlite::params![c.display, c.key, raw],
            )?,
            None => tx.execute("UPDATE sessions SET project_path = NULL, project_key = NULL WHERE project_path = ?1", [raw])?,
        };
    }
    for raw in distinct_values(tx, "SELECT DISTINCT path FROM file_touches")? {
        match canonical(&raw) {
            Some(c) => tx.execute(
                "UPDATE file_touches SET path = ?1, path_key = ?2 WHERE path = ?3",
                rusqlite::params![c.display, c.key, raw],
            )?,
            // 没有有效路径的触达保留原值，键为空，不参与按路径的查询
            None => tx.execute("UPDATE file_touches SET path_key = NULL WHERE path = ?1", [raw])?,
        };
    }
    Ok(())
}

/// 授权按键合并：同一个键的多行变成一行，授权取并集（行存在即授权），授予时间取最早的一行，
/// 显示路径取这一行的规范形式。键算不出来的行（无效路径）原样保留。
fn merge_grants_v4(tx: &rusqlite::Transaction<'_>) -> rusqlite::Result<()> {
    let rows: Vec<(String, i64)> = {
        let mut stmt = tx.prepare("SELECT project_path, granted_at_ms FROM project_access ORDER BY granted_at_ms, project_path")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut merged: std::collections::BTreeMap<String, (String, i64)> = std::collections::BTreeMap::new();
    for (raw, granted) in rows {
        let (key, display) = match canonical(&raw) {
            Some(c) => (c.key, c.display),
            None => (raw.clone(), raw),
        };
        // 行按授予时间升序读出，第一次出现的行就是最早的
        merged.entry(key).or_insert((display, granted));
    }
    tx.execute("DELETE FROM project_access", [])?;
    let mut ins = tx.prepare("INSERT INTO project_access (project_key, project_path, granted_at_ms) VALUES (?1, ?2, ?3)")?;
    for (key, (display, granted)) in merged {
        ins.execute(rusqlite::params![key, display, granted])?;
    }
    Ok(())
}

fn distinct_values(tx: &rusqlite::Transaction<'_>, sql: &str) -> rusqlite::Result<Vec<String>> {
    let mut stmt = tx.prepare(sql)?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    rows.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::test_util::TempDir;

    fn pragma_i64(conn: &Connection, name: &str) -> i64 {
        conn.pragma_query_value(None, name, |r| r.get(0)).unwrap()
    }

    #[test]
    fn new_db_uses_wal_current_version_and_foreign_keys() {
        let dir = TempDir::new("schema_new");
        let conn = open(&dir.db()).unwrap();
        let mode: String = conn.pragma_query_value(None, "journal_mode", |r| r.get(0)).unwrap();
        assert_eq!(mode, "wal");
        assert_eq!(pragma_i64(&conn, "user_version"), DB_VERSION);
        assert_eq!(pragma_i64(&conn, "foreign_keys"), 1);
        assert_eq!(pragma_i64(&conn, "busy_timeout"), 5000);
        assert!(pragma_i64(&conn, "journal_size_limit") > 0);
    }

    #[test]
    fn reopening_existing_db_keeps_tables() {
        let dir = TempDir::new("schema_reopen");
        {
            let conn = open(&dir.db()).unwrap();
            conn.execute(
                "INSERT INTO source_files (source, path, size, mtime_ms, parser_name, parser_version, mask_version, status, missing)
                 VALUES ('claude_code', 'a.jsonl', 1, 1, 'p', 1, 1, 'ok', 0)",
                [],
            )
            .unwrap();
        }
        let conn = open(&dir.db()).unwrap();
        let n: i64 = conn.query_row("SELECT COUNT(*) FROM source_files", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
        assert_eq!(pragma_i64(&conn, "user_version"), DB_VERSION);
    }

    #[test]
    fn newer_db_version_is_refused_without_changes() {
        let dir = TempDir::new("schema_newer");
        {
            let conn = Connection::open(dir.db()).unwrap();
            conn.pragma_update(None, "user_version", DB_VERSION + 1).unwrap();
        }
        match open(&dir.db()) {
            Err(StoreError::NewerVersion { found, supported }) if found == DB_VERSION + 1 && supported == DB_VERSION => {}
            other => panic!("应拒绝更新版本的库: {:?}", other.map(|_| ())),
        }
        let conn = Connection::open(dir.db()).unwrap();
        assert_eq!(pragma_i64(&conn, "user_version"), DB_VERSION + 1);
        let mode: String = conn.pragma_query_value(None, "journal_mode", |r| r.get(0)).unwrap();
        assert_eq!(mode, "delete", "被拒绝的库不应被改成 WAL");
        let tables: i64 = conn
            .query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(tables, 0);
    }

    #[test]
    fn every_foreign_key_child_column_is_indexed() {
        let dir = TempDir::new("schema_fk_index");
        let conn = open(&dir.db()).unwrap();
        let tables: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let mut fk_count = 0;
        for t in &tables {
            let fks: Vec<String> = conn
                .prepare("SELECT \"from\" FROM pragma_foreign_key_list(?1)")
                .unwrap()
                .query_map([t], |r| r.get(0))
                .unwrap()
                .map(Result::unwrap)
                .collect();
            // 每个索引的第一列
            let firsts: Vec<String> = conn
                .prepare(
                    "SELECT ii.name FROM pragma_index_list(?1) il
                     JOIN pragma_index_info(il.name) ii ON ii.seqno = 0",
                )
                .unwrap()
                .query_map([t], |r| r.get(0))
                .unwrap()
                .map(Result::unwrap)
                .collect();
            for col in fks {
                fk_count += 1;
                assert!(firsts.contains(&col), "{}.{} 是外键子列但没有以它开头的索引", t, col);
            }
        }
        assert_eq!(fk_count, 5, "sessions.file_id、turns.session_id、actions.turn_id、actions.session_id、file_touches.action_id");
    }

    #[test]
    fn canonical_views_exist() {
        let dir = TempDir::new("schema_views");
        let conn = open(&dir.db()).unwrap();
        for v in ["canonical_turns", "canonical_actions"] {
            let n: i64 = conn
                .query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'view' AND name = ?1", [v], |r| r.get(0))
                .unwrap();
            assert_eq!(n, 1, "{}", v);
        }
    }

    // 审查 W2：开发中间版本写出的第 2 版库（检索单元表没有 ident、body_hash），打开时重建检索对象
    #[test]
    fn intermediate_v2_database_is_repaired() {
        let dir = TempDir::new("schema_v2_interim");
        let db = v1_db_with_content(&dir);
        let old_v2 = SCHEMA_V2.replace("    ident TEXT,\n    body_hash INTEGER,\n", "");
        assert_ne!(old_v2, SCHEMA_V2, "中间版本的表结构应少两列");
        let before = {
            let conn = Connection::open(&db).unwrap();
            conn.execute_batch(&old_v2).unwrap();
            conn.pragma_update(None, "user_version", 2).unwrap();
            content_snapshot(&conn)
        };
        let conn = open(&db).unwrap();
        let fresh = {
            let d = TempDir::new("schema_v2_interim_ref");
            master(&open(&d.db()).unwrap())
        };
        assert_eq!(master(&conn), fresh, "修复后的结构与新建的第 2 版相同");
        assert_eq!(content_snapshot(&conn), before, "内容表不变");
        crate::store::search_index::assert_index_consistent(&conn);
        let units: i64 = conn.query_row("SELECT COUNT(*) FROM search_units", [], |r| r.get(0)).unwrap();
        assert!(units > 0);
        // 已修复的库再次打开不再重建：重建会删表，计数随之清零
        conn.execute("UPDATE sqlite_sequence SET seq = 100000 WHERE name = 'search_units'", []).unwrap();
        drop(conn);
        let conn = open(&db).unwrap();
        let seq: i64 = conn.query_row("SELECT seq FROM sqlite_sequence WHERE name = 'search_units'", [], |r| r.get(0)).unwrap();
        assert_eq!(seq, 100000, "第二次打开不应重建检索对象");
    }

    fn master(conn: &Connection) -> Vec<(String, String, String)> {
        conn.prepare("SELECT type, name, coalesce(sql, '') FROM sqlite_master ORDER BY type, name")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    fn object_exists(conn: &Connection, kind: &str, name: &str) -> bool {
        conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = ?1 AND name = ?2",
            [kind, name],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
            == 1
    }

    /// 只执行第 1 版建表语句的库，等价于旧版本应用新建的库。
    pub(crate) fn fresh_v1(path: &Path) -> Connection {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch(SCHEMA_V1).unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        conn
    }

    // trace-store「首次采集建库」：第 2 版带检索单元表、全文索引和检索文本视图
    #[test]
    fn new_db_has_search_objects() {
        let dir = TempDir::new("schema_v2_new");
        let conn = open(&dir.db()).unwrap();
        assert_eq!(pragma_i64(&conn, "user_version"), DB_VERSION);
        assert!(object_exists(&conn, "table", "search_units"));
        assert!(object_exists(&conn, "table", "search_fts"));
        assert!(object_exists(&conn, "view", "search_unit_bodies"));
    }

    // D8：降级后与新建的第 1 版库结构相同，id 计数被清掉
    #[test]
    fn downgrade_restores_the_v1_schema() {
        let dir = TempDir::new("schema_downgrade");
        let conn = open(&dir.db()).unwrap();
        conn.execute("INSERT INTO search_units (kind, turn_id) VALUES ('turn', 1)", []).unwrap();
        downgrade_to_v1(&conn);
        let v1 = fresh_v1(&dir.0.join("v1.db"));
        assert_eq!(master(&conn), master(&v1));
        assert_eq!(pragma_i64(&conn, "user_version"), 1);
        let seq: i64 = conn
            .query_row("SELECT COUNT(*) FROM sqlite_sequence WHERE name = 'search_units'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(seq, 0);
    }

    /// 只执行第 1、2 版建表语句的库，等价于 N5b 应用新建的库。
    fn fresh_v2(path: &Path) -> Connection {
        let conn = fresh_v1(path);
        conn.execute_batch(SCHEMA_V2).unwrap();
        conn.pragma_update(None, "user_version", 2).unwrap();
        conn
    }

    // N6 trace-store「首次采集建库」：第 3 版带空的授权表
    #[test]
    fn new_db_has_an_empty_project_access_table() {
        let dir = TempDir::new("schema_v3_new");
        let conn = open(&dir.db()).unwrap();
        assert_eq!(pragma_i64(&conn, "user_version"), 4);
        assert_eq!(DB_VERSION, 4);
        assert!(object_exists(&conn, "table", "project_access"));
        assert_eq!(one(&conn, "SELECT COUNT(*) FROM project_access"), 0);
    }

    // D1：表约束拒绝空串和 NULL，重复的键被主键拒绝（第 4 版按键授权）
    #[test]
    fn project_access_rejects_empty_null_and_duplicate_keys() {
        let dir = TempDir::new("schema_v3_constraints");
        let conn = open(&dir.db()).unwrap();
        let ins = |k: Option<&str>, p: &str| {
            conn.execute("INSERT INTO project_access (project_key, project_path, granted_at_ms) VALUES (?1, ?2, 1)", rusqlite::params![k, p])
        };
        assert!(ins(Some(""), "/p/a").is_err(), "空键应被拒绝");
        assert!(ins(None, "/p/a").is_err(), "NULL 键应被拒绝");
        assert!(ins(Some("/p/a"), "").is_err(), "空显示路径应被拒绝");
        assert!(ins(Some("/p/a"), "/p/a").is_ok());
        assert!(ins(Some("/p/a"), "/p/a").is_err(), "重复的键应被拒绝");
        assert!(ins(Some("/p/A"), "/p/A").is_ok(), "大小写不同的 Unix 路径是另一个键");
        assert_eq!(one(&conn, "SELECT COUNT(*) FROM project_access"), 2);
    }

    // D2：第 3 版降一级后与新建的第 2 版结构相同
    #[test]
    fn downgrade_v3_to_v2_restores_the_v2_schema() {
        let dir = TempDir::new("schema_downgrade_v3");
        let conn = open(&dir.db()).unwrap();
        conn.execute("INSERT INTO project_access (project_key, project_path, granted_at_ms) VALUES ('/p/a', '/p/a', 1)", []).unwrap();
        conn.execute_batch(DOWNGRADE_V4_TO_V3).unwrap();
        conn.execute_batch(DOWNGRADE_V3_TO_V2).unwrap();
        let v2 = fresh_v2(&dir.0.join("v2.db"));
        assert_eq!(master(&conn), master(&v2));
        assert_eq!(pragma_i64(&conn, "user_version"), 2);
    }

    const CONTENT_TABLES: [&str; 5] = ["source_files", "sessions", "turns", "actions", "file_touches"];

    /// 内容表的全部行，逐列转成文本，用来比较迁移前后是否相同。
    fn content_snapshot(conn: &Connection) -> Vec<Vec<String>> {
        let mut out = Vec::new();
        for t in CONTENT_TABLES {
            let mut stmt = conn.prepare(&format!("SELECT * FROM {} ORDER BY id", t)).unwrap();
            // 第 4 版给内容表加了键列（project_key、path_key）：内容快照只比较原有的列
            let keep: Vec<usize> = stmt
                .column_names()
                .iter()
                .enumerate()
                .filter(|(_, c)| !matches!(**c, "project_key" | "path_key"))
                .map(|(i, _)| i)
                .collect();
            let rows: Vec<Vec<String>> = stmt
                .query_map([], |r| {
                    keep.iter().map(|&i| r.get::<_, rusqlite::types::Value>(i).map(|v| format!("{:?}", v))).collect()
                })
                .unwrap()
                .map(Result::unwrap)
                .collect();
            assert!(!rows.is_empty() || t == "file_touches", "{} 应有数据", t);
            out.push(vec![t.to_string()]);
            out.extend(rows);
        }
        out
    }

    /// 用 N2 的采集写入 store 下的虚构会话（含续接会话复制来的轮次），再降成第 1 版。
    fn v1_db_with_content(dir: &TempDir) -> std::path::PathBuf {
        use crate::trace::claude_code::{SessionFile, SessionKind};
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_code/store");
        let files: Vec<SessionFile> = ["sess-orig.jsonl", "sess-resume.jsonl", "sess-fork-c.jsonl"]
            .iter()
            .map(|n| SessionFile { path: fixtures.join(n), kind: SessionKind::Main })
            .collect();
        let report = crate::store::ingest::ingest_files(&dir.db(), &files, 1_700_000_000_000);
        assert_eq!((report.error.as_deref(), report.files_failed), (None, 0));
        let conn = Connection::open(dir.db()).unwrap();
        downgrade_to_v1(&conn);
        assert_eq!(pragma_i64(&conn, "user_version"), 1);
        let copies: i64 = conn.query_row("SELECT COUNT(*) FROM turns WHERE is_canonical = 0", [], |r| r.get(0)).unwrap();
        assert!(copies > 0, "fixture 应含不是有效份的轮次");
        dir.db()
    }

    /// 采集虚构会话后只降一级：第 2 版的库，里面有内容、检索单元和索引。
    fn v2_db_with_content(dir: &TempDir) -> std::path::PathBuf {
        let db = v1_db_with_content(dir);
        // 先迁到第 3 版再降一级，得到带检索单元的第 2 版库
        let c = open(&db).unwrap();
        c.execute_batch(DOWNGRADE_V4_TO_V3).unwrap();
        c.execute_batch(DOWNGRADE_V3_TO_V2).unwrap();
        assert_eq!(pragma_i64(&Connection::open(&db).unwrap(), "user_version"), 2);
        db
    }

    fn index_snapshot(conn: &Connection) -> Vec<Vec<String>> {
        conn.prepare("SELECT id, kind, turn_id, action_id, ident, body_hash FROM search_units ORDER BY id")
            .unwrap()
            .query_map([], |r| (0..6).map(|i| r.get::<_, rusqlite::types::Value>(i).map(|v| format!("{:?}", v))).collect())
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    // N6 trace-store「第 2 版的库」：内容表、检索单元和索引不变，所有项目未授权
    #[test]
    fn v2_database_is_migrated_to_v3_without_touching_content() {
        let dir = TempDir::new("schema_v2_to_v3");
        let db = v2_db_with_content(&dir);
        let (content, units, docsize) = {
            let c = Connection::open(&db).unwrap();
            (content_snapshot(&c), index_snapshot(&c), one(&c, "SELECT COUNT(*) FROM search_fts_docsize"))
        };
        assert!(units.len() > 1);
        let conn = open(&db).unwrap();
        assert_eq!(pragma_i64(&conn, "user_version"), 4);
        assert_eq!(content_snapshot(&conn), content);
        assert_eq!(index_snapshot(&conn), units);
        assert_eq!(one(&conn, "SELECT COUNT(*) FROM search_fts_docsize"), docsize);
        assert_eq!(one(&conn, "SELECT COUNT(*) FROM project_access"), 0, "迁移后所有项目未授权");
        let fresh = open(&dir.0.join("fresh.db")).unwrap();
        assert_eq!(master(&conn), master(&fresh), "迁移出的库应与新建的库结构相同");
    }

    // 第 1 版一路迁到第 4 版：检索单元存在、授权表为空
    #[test]
    fn v1_database_is_migrated_through_to_v4() {
        let dir = TempDir::new("schema_v1_to_v4");
        let db = v1_db_with_content(&dir);
        let conn = open(&db).unwrap();
        assert_eq!(pragma_i64(&conn, "user_version"), 4);
        assert!(one(&conn, "SELECT COUNT(*) FROM search_units") > 0);
        assert_eq!(one(&conn, "SELECT COUNT(*) FROM project_access"), 0);
    }

    // N6 trace-store「迁移失败」：第 2 版的库里残留同名的表，库停在第 2 版，错误带对象名
    #[test]
    fn failed_v3_migration_leaves_the_v2_database_untouched() {
        let dir = TempDir::new("schema_v3_fail");
        let db = v2_db_with_content(&dir);
        let (before_master, before_content, before_units) = {
            let conn = Connection::open(&db).unwrap();
            conn.execute_batch("CREATE TABLE project_access (x INTEGER)").unwrap();
            (master(&conn), content_snapshot(&conn), index_snapshot(&conn))
        };
        match open(&db) {
            Err(e @ StoreError::MigrationFailed(_)) => {
                let text = e.to_string();
                assert!(text.contains("库升级失败") && text.contains("project_access"), "{}", text);
            }
            other => panic!("迁移应失败: {:?}", other.map(|_| ())),
        }
        let conn = Connection::open(&db).unwrap();
        assert_eq!(pragma_i64(&conn, "user_version"), 2);
        assert_eq!(master(&conn), before_master);
        assert_eq!(content_snapshot(&conn), before_content);
        assert_eq!(index_snapshot(&conn), before_units);
    }

    // 第 1 版迁移成功、第 2 到 3 步失败：库停在第 2 版，检索单元已建好
    #[test]
    fn v1_database_stops_at_v2_when_the_last_step_fails() {
        let dir = TempDir::new("schema_v1_stops_v2");
        let db = v1_db_with_content(&dir);
        Connection::open(&db).unwrap().execute_batch("CREATE TABLE project_access (x INTEGER)").unwrap();
        assert!(matches!(open(&db), Err(StoreError::MigrationFailed(_))));
        let conn = Connection::open(&db).unwrap();
        assert_eq!(pragma_i64(&conn, "user_version"), 2);
        assert!(one(&conn, "SELECT COUNT(*) FROM search_units") > 0);
    }

    // D2：别的连接刚迁移完，后到的连接在事务里复查版本，直接成功而不是重复建表
    #[test]
    fn a_stale_connection_skips_a_migration_that_already_happened() {
        let dir = TempDir::new("schema_stale");
        let db = v1_db_with_content(&dir);
        let mut stale = Connection::open(&db).unwrap();
        assert_eq!(pragma_i64(&stale, "user_version"), 1);
        drop(open(&db).unwrap()); // 另一个连接把库迁到第 3 版
        migrate_v1_to_v2(&mut stale).expect("已迁移过，应直接成功");
        migrate_v2_to_v3(&mut stale).expect("已迁移过，应直接成功");
        repair_interim_v2(&mut stale).expect("已修复/迁移过，应直接成功");
        assert_eq!(pragma_i64(&stale, "user_version"), 4);
        crate::store::search_index::assert_index_consistent(&stale);
    }

    // 两个线程同时打开同一个旧库：都成功，库只迁移一次
    #[test]
    fn concurrent_opens_of_an_old_database_both_succeed() {
        for round in 0..5 {
            let dir = TempDir::new(&format!("schema_concurrent_{}", round));
            let db = if round % 2 == 0 { v1_db_with_content(&dir) } else { v2_db_with_content(&dir) };
            let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
            let handles: Vec<_> = (0..2)
                .map(|_| {
                    let (db, b) = (db.clone(), barrier.clone());
                    std::thread::spawn(move || {
                        b.wait();
                        open(&db).map(|c| pragma_i64(&c, "user_version"))
                    })
                })
                .collect();
            for h in handles {
                assert_eq!(h.join().unwrap().expect("并发打开应成功"), 4);
            }
            let conn = Connection::open(&db).unwrap();
            crate::store::search_index::assert_index_consistent(&conn);
        }
    }

    fn one(conn: &Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    // trace-store「第 1 版的库」
    #[test]
    fn v1_database_is_migrated_in_place() {
        let dir = TempDir::new("schema_migrate");
        let db = v1_db_with_content(&dir);
        let before = content_snapshot(&Connection::open(&db).unwrap());

        let conn = open(&db).unwrap();
        assert_eq!(pragma_i64(&conn, "user_version"), DB_VERSION);
        assert_eq!(content_snapshot(&conn), before, "迁移不应改动内容表");
        let fresh = open(&dir.0.join("fresh.db")).unwrap();
        assert_eq!(master(&conn), master(&fresh), "迁移出的库应与新建的库结构相同");

        // 每个有效份都有单元和索引行，不是有效份的没有
        let canonical = one(&conn, "SELECT (SELECT COUNT(*) FROM turns WHERE is_canonical = 1) + (SELECT COUNT(*) FROM actions WHERE is_canonical = 1)");
        assert!(canonical > 0);
        assert_eq!(one(&conn, "SELECT COUNT(*) FROM search_units"), canonical);
        assert_eq!(one(&conn, "SELECT COUNT(*) FROM search_fts_docsize"), canonical);
        let wrong = one(
            &conn,
            "SELECT COUNT(*) FROM search_units u
              LEFT JOIN turns t ON t.id = u.turn_id LEFT JOIN actions a ON a.id = u.action_id
              WHERE coalesce(t.is_canonical, a.is_canonical, 0) <> 1",
        );
        assert_eq!(wrong, 0, "不是有效份的不应有单元");
        conn.execute("INSERT INTO search_fts (search_fts) VALUES ('integrity-check')", []).unwrap();

        // 迁移前就有的内容能搜到：取一个检索单元的检索文本的前 6 个字
        let text: String = conn
            .query_row(
                "SELECT body FROM search_unit_bodies WHERE length(body) >= 6 ORDER BY id LIMIT 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let phrase: String = text.chars().take(6).collect();
        let hits: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM search_fts WHERE search_fts MATCH ?1",
                [format!("\"{}\"", phrase.replace('"', "\"\""))],
                |r| r.get(0),
            )
            .unwrap();
        assert!(hits >= 1, "迁移前的内容应能搜到");
    }

    // trace-store「迁移失败」：预先占用视图的名字，让 SCHEMA_V2 在最后一步失败
    #[test]
    fn failed_migration_leaves_the_v1_database_untouched() {
        let dir = TempDir::new("schema_migrate_fail");
        let db = v1_db_with_content(&dir);
        let (before_master, before_content) = {
            let conn = Connection::open(&db).unwrap();
            conn.execute_batch("CREATE TABLE search_unit_bodies (x INTEGER)").unwrap();
            (master(&conn), content_snapshot(&conn))
        };
        match open(&db) {
            Err(e @ StoreError::MigrationFailed(_)) => assert!(e.to_string().contains("库升级失败"), "{}", e),
            other => panic!("迁移应失败: {:?}", other.map(|_| ())),
        }
        let conn = Connection::open(&db).unwrap();
        assert_eq!(pragma_i64(&conn, "user_version"), 1);
        assert_eq!(master(&conn), before_master, "失败后结构应与迁移前完全相同");
        assert_eq!(content_snapshot(&conn), before_content);
        assert_eq!(one(&conn, "SELECT COUNT(*) FROM sqlite_master WHERE name = 'search_units' OR name LIKE 'search_fts%'"), 0);
    }

    // 迁移只做一次：再次打开第 2 版的库不动检索单元
    #[test]
    fn migrated_database_is_not_migrated_again() {
        let dir = TempDir::new("schema_migrate_twice");
        let db = v1_db_with_content(&dir);
        let first = {
            let conn = open(&db).unwrap();
            (one(&conn, "SELECT COUNT(*) FROM search_units"), one(&conn, "SELECT max(id) FROM search_units"))
        };
        let conn = open(&db).unwrap();
        let second = (one(&conn, "SELECT COUNT(*) FROM search_units"), one(&conn, "SELECT max(id) FROM search_units"));
        assert_eq!(first, second);
    }

    #[test]
    fn opening_creates_missing_parent_directory() {
        let dir = TempDir::new("schema_parent");
        let db = dir.0.join("nested").join("trace.db");
        open(&db).unwrap();
        assert!(db.exists());
    }
}

#[cfg(test)]
mod v4_tests {
    use super::*;
    use crate::store::test_util::TempDir;

    fn pragma_i64(conn: &Connection, name: &str) -> i64 {
        conn.pragma_query_value(None, name, |r| r.get(0)).unwrap()
    }

    fn one(conn: &Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    fn has_object(conn: &Connection, kind: &str, name: &str) -> bool {
        one(conn, &format!("SELECT COUNT(*) FROM sqlite_master WHERE type = '{kind}' AND name = '{name}'")) == 1
    }

    fn has_column(conn: &Connection, table: &str, column: &str) -> bool {
        one(conn, &format!("SELECT COUNT(*) FROM pragma_table_info('{table}') WHERE name = '{column}'")) == 1
    }

    /// 只读取主键列（按主键顺序）。
    fn primary_key(conn: &Connection, table: &str) -> Vec<String> {
        let mut stmt = conn.prepare(&format!("SELECT name FROM pragma_table_info('{table}') WHERE pk > 0 ORDER BY pk")).unwrap();
        stmt.query_map([], |r| r.get::<_, String>(0)).unwrap().map(|r| r.unwrap()).collect()
    }

    #[test]
    fn version_constant_is_4() {
        assert_eq!(DB_VERSION, 4);
    }

    #[test]
    fn new_db_is_version_4_with_key_columns_and_indexes() {
        let dir = TempDir::new("v4_new");
        let conn = open(&dir.db()).unwrap();
        assert_eq!(pragma_i64(&conn, "user_version"), 4);
        assert!(has_column(&conn, "sessions", "project_key"));
        assert!(has_column(&conn, "file_touches", "path_key"));
        assert!(has_column(&conn, "project_access", "project_key"));
        assert!(has_column(&conn, "project_access", "project_path"));
        assert!(has_object(&conn, "index", "idx_sessions_project_key"));
        assert!(has_object(&conn, "index", "idx_file_touches_path_key"));
    }

    #[test]
    fn project_access_is_keyed_by_project_key() {
        let dir = TempDir::new("v4_pk");
        let conn = open(&dir.db()).unwrap();
        assert_eq!(primary_key(&conn, "project_access"), vec!["project_key".to_string()]);
    }

    #[test]
    fn assignment_table_has_a_session_identity_key() {
        let dir = TempDir::new("v4_assign");
        let conn = open(&dir.db()).unwrap();
        assert!(has_object(&conn, "table", "session_project_assignments"));
        assert_eq!(
            primary_key(&conn, "session_project_assignments"),
            vec!["source".to_string(), "source_session_id".to_string(), "source_path".to_string()]
        );
        for col in ["project_key", "project_path", "assigned_at_ms"] {
            assert!(has_column(&conn, "session_project_assignments", col), "缺少列 {col}");
        }
    }

    #[test]
    fn session_projects_view_exists_and_prefers_the_assignment() {
        let dir = TempDir::new("v4_view");
        let conn = open(&dir.db()).unwrap();
        assert!(has_object(&conn, "view", "session_projects"));
        // 没有手动指定时，视图给出会话自己的键；有指定时给出指定的键
        conn.execute_batch(
            "INSERT INTO source_files (source, path, status, created_ms) VALUES ('claude_code', 'a.jsonl', 'ok', 1);
             INSERT INTO sessions (file_id, source, source_session_id, project_path, project_key, started_at_ms, models, observed_session_ids, diagnostics, status_kind, schema_version, source_path)
                VALUES (last_insert_rowid(), 'claude_code', 's1', 'C:/Work/Demo', 'c:/work/demo', 1, '[]', '[]', '[]', 'full', 1, 'a.jsonl');
             INSERT INTO session_project_assignments (source, source_session_id, source_path, project_key, project_path, assigned_at_ms)
                VALUES ('claude_code', 's1', 'a.jsonl', 'c:/other', 'C:/Other', 1);",
        )
        .unwrap();
        let key: String = conn.query_row("SELECT project_key FROM session_projects", [], |r| r.get(0)).unwrap();
        assert_eq!(key, "c:/other");
    }

    #[test]
    fn migrating_a_version_3_database_keeps_its_content_and_grants() {
        let dir = TempDir::new("v4_from_v3");
        let db = dir.db();
        {
            // 手写一个第 3 版的库：有会话、有触达、有一条授权
            let conn = Connection::open(&db).unwrap();
            conn.pragma_update(None, "journal_mode", "WAL").unwrap();
            conn.execute_batch(SCHEMA_V1).unwrap();
            conn.execute_batch(SCHEMA_V2).unwrap();
            conn.execute_batch(SCHEMA_V3).unwrap();
            conn.pragma_update(None, "user_version", 3).unwrap();
            conn.execute_batch(
                "INSERT INTO source_files (source, path, status, created_ms) VALUES ('claude_code', 'a.jsonl', 'ok', 1);
                 INSERT INTO sessions (file_id, source, source_session_id, project_path, started_at_ms, models, observed_session_ids, diagnostics, status_kind, schema_version, source_path)
                    VALUES (last_insert_rowid(), 'claude_code', 's1', '/p/a', 1, '[]', '[]', '[]', 'full', 1, 'a.jsonl');
                 INSERT INTO project_access (project_path, granted_at_ms) VALUES ('/p/a', 7);",
            )
            .unwrap();
        }
        let conn = open(&db).unwrap();
        assert_eq!(pragma_i64(&conn, "user_version"), 4);
        assert_eq!(one(&conn, "SELECT COUNT(*) FROM sessions"), 1);
        assert_eq!(one(&conn, "SELECT COUNT(*) FROM project_access"), 1);
        let granted: i64 = conn.query_row("SELECT granted_at_ms FROM project_access", [], |r| r.get(0)).unwrap();
        assert_eq!(granted, 7);
        assert!(has_column(&conn, "sessions", "project_key"));
    }

    #[test]
    fn downgrade_v4_to_v3_removes_the_new_structure() {
        let dir = TempDir::new("v4_down");
        let conn = open(&dir.db()).unwrap();
        conn.execute_batch(DOWNGRADE_V4_TO_V3).unwrap();
        assert_eq!(pragma_i64(&conn, "user_version"), 3);
        assert!(!has_column(&conn, "sessions", "project_key"));
        assert!(!has_column(&conn, "file_touches", "path_key"));
        assert!(!has_object(&conn, "view", "session_projects"));
        assert!(!has_object(&conn, "table", "session_project_assignments"));
        assert_eq!(primary_key(&conn, "project_access"), vec!["project_path".to_string()]);
    }
}

#[cfg(test)]
mod v4_data_tests {
    use super::*;
    use crate::store::test_util::TempDir;

    fn one(conn: &Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    /// 手写一个第 3 版的库，并执行 `setup`（虚构数据）。
    fn version_3_db(dir: &TempDir, setup: &str) -> std::path::PathBuf {
        let db = dir.db();
        let conn = Connection::open(&db).unwrap();
        conn.pragma_update(None, "journal_mode", "WAL").unwrap();
        conn.execute_batch(SCHEMA_V1).unwrap();
        conn.execute_batch(SCHEMA_V2).unwrap();
        conn.execute_batch(SCHEMA_V3).unwrap();
        conn.pragma_update(None, "user_version", 3).unwrap();
        conn.execute_batch(setup).unwrap();
        db
    }

    /// 三个会话：两个写法不同的 Windows 路径，一个没有项目路径；每个会话有一个动作、写一个文件。
    const SESSIONS: &str = "
        INSERT INTO source_files (id, source, path, status, created_ms) VALUES
            (1, 'claude_code', 'a.jsonl', 'ok', 1), (2, 'claude_code', 'b.jsonl', 'ok', 1), (3, 'claude_code', 'c.jsonl', 'ok', 1);
        INSERT INTO sessions (id, file_id, source, source_session_id, project_path, started_at_ms, models, observed_session_ids, diagnostics, status_kind, schema_version, source_path) VALUES
            (1, 1, 'claude_code', 's1', 'C:\\Work\\Demo', 1, '[]', '[]', '[]', 'full', 1, 'a.jsonl'),
            (2, 2, 'claude_code', 's2', 'c:/work/demo', 2, '[]', '[]', '[]', 'full', 1, 'b.jsonl'),
            (3, 3, 'claude_code', 's3', NULL, 3, '[]', '[]', '[]', 'full', 1, 'c.jsonl');
        INSERT INTO turns (id, session_id, source, idx, kind, is_copy, is_canonical, image_count) VALUES
            (1, 1, 'claude_code', 0, 'user', 0, 1, 0), (2, 2, 'claude_code', 0, 'user', 0, 1, 0), (3, 3, 'claude_code', 0, 'user', 0, 1, 0);
        INSERT INTO actions (id, turn_id, session_id, source, idx, call_id, is_copy, is_canonical, kind, tool_name, input, output_has_non_text)
            VALUES (1, 1, 1, 'claude_code', 0, 'c1', 0, 1, 'edit', 'Edit', '{}', 0),
                   (2, 2, 2, 'claude_code', 0, 'c2', 0, 1, 'edit', 'Edit', '{}', 0),
                   (3, 3, 3, 'claude_code', 0, 'c3', 0, 1, 'edit', 'Edit', '{}', 0);
        INSERT INTO file_touches (action_id, idx, path, access) VALUES
            (1, 0, 'C:\\Work\\Demo\\src\\a.rs', 'write'),
            (2, 0, 'c:/work/demo/src/a.rs', 'write'),
            (3, 0, 'relative\\x.rs', 'write');
    ";

    #[test]
    fn migration_rewrites_session_paths_to_their_canonical_form_and_key() {
        let dir = TempDir::new("v4_rewrite");
        let db = version_3_db(&dir, SESSIONS);
        let conn = open(&db).unwrap();
        let row = |id: i64| -> (Option<String>, Option<String>) {
            conn.query_row("SELECT project_path, project_key FROM sessions WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
        };
        assert_eq!(row(1), (Some("C:/Work/Demo".into()), Some("c:/work/demo".into())));
        assert_eq!(row(2), (Some("C:/work/demo".into()), Some("c:/work/demo".into())), "显示路径是它自己的规范形式（盘符大写，其余保留）");
        assert_eq!(row(3), (None, None), "没有项目路径的会话保持没有项目");
        assert_eq!(one(&conn, "SELECT COUNT(DISTINCT project_key) FROM sessions WHERE project_key IS NOT NULL"), 1, "两个写法合并为一个键");
    }

    #[test]
    fn migration_rewrites_touched_paths_and_their_keys() {
        let dir = TempDir::new("v4_touch");
        let db = version_3_db(&dir, SESSIONS);
        let conn = open(&db).unwrap();
        let touch = |action: i64| -> (String, Option<String>) {
            conn.query_row("SELECT path, path_key FROM file_touches WHERE action_id = ?1", [action], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
        };
        assert_eq!(touch(1), ("C:/Work/Demo/src/a.rs".into(), Some("c:/work/demo/src/a.rs".into())));
        assert_eq!(touch(2), ("C:/work/demo/src/a.rs".into(), Some("c:/work/demo/src/a.rs".into())));
        assert_eq!(touch(3), ("relative/x.rs".into(), Some("relative/x.rs".into())), "相对路径保持相对");
    }

    #[test]
    fn migration_merges_grants_of_the_same_project_and_keeps_the_earliest_grant() {
        let dir = TempDir::new("v4_grants");
        let db = version_3_db(
            &dir,
            "INSERT INTO project_access (project_path, granted_at_ms) VALUES ('C:\\Work\\Demo', 50), ('c:/work/demo', 30), ('/p/unix', 9);",
        );
        let conn = open(&db).unwrap();
        assert_eq!(one(&conn, "SELECT COUNT(*) FROM project_access"), 2, "两行合并为一个键，Unix 路径一行");
        let (key, display, granted): (String, String, i64) = conn
            .query_row("SELECT project_key, project_path, granted_at_ms FROM project_access WHERE project_key = 'c:/work/demo'", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap();
        assert_eq!((key.as_str(), display.as_str(), granted), ("c:/work/demo", "C:/work/demo", 30), "显示路径取最早的授权行");
        assert_eq!(one(&conn, "SELECT granted_at_ms FROM project_access WHERE project_key = '/p/unix'"), 9);
    }

    #[test]
    fn migration_treats_a_blank_session_path_as_no_project() {
        let dir = TempDir::new("v4_blank");
        let db = version_3_db(
            &dir,
            "INSERT INTO source_files (id, source, path, status, created_ms) VALUES (1, 'claude_code', 'a.jsonl', 'ok', 1);
             INSERT INTO sessions (id, file_id, source, source_session_id, project_path, started_at_ms, models, observed_session_ids, diagnostics, status_kind, schema_version, source_path)
                VALUES (1, 1, 'claude_code', 's1', '   ', 1, '[]', '[]', '[]', 'full', 1, 'a.jsonl');",
        );
        let conn = open(&db).unwrap();
        let (path, key): (Option<String>, Option<String>) =
            conn.query_row("SELECT project_path, project_key FROM sessions WHERE id = 1", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((path, key), (None, None));
    }

    #[test]
    fn a_failed_migration_rolls_back_every_step_and_leaves_version_3() {
        let dir = TempDir::new("v4_rollback");
        let db = version_3_db(&dir, SESSIONS);
        let before = {
            let c = Connection::open(&db).unwrap();
            c.query_row("SELECT project_path FROM sessions WHERE id = 1", [], |r| r.get::<_, String>(0)).unwrap()
        };
        FAIL_V4_MIGRATION.with(|f| f.set(true));
        let err = match open(&db) {
            Ok(_) => panic!("注入的失败应让打开失败"),
            Err(e) => e,
        };
        assert!(matches!(err, StoreError::MigrationFailed(_)), "{err:?}");
        let c = Connection::open(&db).unwrap();
        assert_eq!(c.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0)).unwrap(), 3);
        assert_eq!(c.query_row("SELECT project_path FROM sessions WHERE id = 1", [], |r| r.get::<_, String>(0)).unwrap(), before);
        assert_eq!(one(&c, "SELECT COUNT(*) FROM pragma_table_info('sessions') WHERE name = 'project_key'"), 0, "新增的列也被回滚");
        // 下一次打开能完成迁移
        drop(c);
        let conn = open(&db).unwrap();
        assert_eq!(conn.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0)).unwrap(), 4);
    }
}
