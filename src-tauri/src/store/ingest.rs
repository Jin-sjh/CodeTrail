//! 采集：把解析器输出的会话写进库（design.md D4–D6）。

use std::collections::HashSet;
use std::path::Path;
use std::sync::Mutex;

use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::Serialize;

use super::mask::mask_session;
use super::path::canonical;
use super::{schema, IngestReport, StoreError, MASK_VERSION};
use crate::trace::claude_code::{
    discover_session_files_with_errors, parse_session_file, SessionFile, PARSER_NAME, PARSER_VERSION,
};
use crate::trace::model::{ParseStatus, SourceKind, TraceSession};

/// 采集会话根目录下的全部会话文件（D7）：根目录读不了时整次失败、库不变；
/// 遍历没有出错时，把库里有、这次没列出的文件标记为“来源已不存在”，内容保留。
pub fn ingest_root(db_path: &Path, root: &Path, now_ms: i64) -> IngestReport {
    let mut report = IngestReport { started_at_ms: now_ms, ..Default::default() };
    // 上次重建在换库之后、对账之前被中断时，先对账再采集（审查 F1）
    if let Err(e) = recover_swap(db_path) {
        report.error = Some(e.to_string());
        report.finished_at_ms = now_ms.max(super::now_ms());
        return report;
    }
    if let Err(e) = std::fs::read_dir(root) {
        report.error = Some(format!("无法读取会话目录: {}", e));
        report.finished_at_ms = now_ms.max(super::now_ms());
        return report;
    }
    let (files, walk_errors) = discover_session_files_with_errors(root);
    report.walk_errors = walk_errors;
    let present: HashSet<String> = files.iter().map(|f| f.path.to_string_lossy().into_owned()).collect();
    let run = (|| -> Result<(), StoreError> {
        let mut conn = ingest_files_into(db_path, &files, now_ms, &mut report)?;
        let tx = conn.transaction()?;
        report.files_newly_missing = mark_missing(&tx, &present, walk_errors)?;
        tx.commit()?;
        Ok(())
    })();
    if let Err(e) = run {
        report.error = Some(e.to_string());
    }
    report.finished_at_ms = now_ms.max(super::now_ms());
    report
}

/// 删除并重建库（D12）：先把会话根目录完整采集进同目录下的临时库，成功后才换下原来的库。
/// 任何一步失败都保留原来的库并返回错误；库的版本比应用新时拒绝。
///
/// `swap_lock` 是应用里管理授权的命令共用的锁（`IngestState::swap_lock`）：持有它的这一段，
/// 命令不会在换库的空档里打开库、也不会改授权。
pub fn rebuild_with_lock(db_path: &Path, root: &Path, now_ms: i64, swap_lock: &Mutex<()>) -> Result<IngestReport, StoreError> {
    rebuild_inner(db_path, root, now_ms, swap_lock, &|_| {})
}

/// 不带锁的重建（测试用）。
#[cfg(test)]
pub fn rebuild(db_path: &Path, root: &Path, now_ms: i64) -> Result<IngestReport, StoreError> {
    rebuild_with_lock(db_path, root, now_ms, &Mutex::new(()))
}

/// 重建过程中的节点。测试用 `hook` 在两步之间插入动作；生产里是空操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RebuildStep {
    /// 已从原库读出授权，还没写进新库。
    GrantsRead,
    /// 新库已换入，原库只剩备份，还没对账。
    Swapped,
}

pub(crate) fn rebuild_inner(
    db_path: &Path,
    root: &Path,
    now_ms: i64,
    swap_lock: &Mutex<()>,
    hook: &dyn Fn(RebuildStep),
) -> Result<IngestReport, StoreError> {
    let tmp = with_suffix(db_path, ".rebuild");
    let bak = with_suffix(db_path, ".bak");
    remove_db_files(&tmp);
    let report = ingest_root(&tmp, root, now_ms);
    if let Some(e) = &report.error {
        remove_db_files(&tmp);
        return Err(StoreError::Io(format!("重建失败，原来的库没有改动: {}", e)));
    }
    // 有文件读不了或遍历出错时，新库缺了这些会话，不能拿它换下原来的库
    if report.files_failed > 0 || report.walk_errors > 0 {
        remove_db_files(&tmp);
        return Err(StoreError::Io(format!(
            "重建失败，原来的库没有改动：有 {} 个文件读不了，列文件时出错 {} 次，请稍后再试",
            report.files_failed, report.walk_errors
        )));
    }
    // 从这里到换库完成、对账结束，不让管理授权的命令插进来
    let _swap = swap_lock.lock().unwrap_or_else(|e| e.into_inner());
    // 恢复被中断的换库也必须在锁内：锁外恢复会与另一个恢复、或与管理命令的读写交错（安全审查 N5）
    recover_swap(db_path)?;
    // 版本检查放在恢复之后：恢复回来的库才是要换下的那个
    if db_path.exists() {
        let version: i64 = Connection::open(db_path)?.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version > schema::DB_VERSION {
            remove_db_files(&tmp);
            return Err(StoreError::NewerVersion { found: version, supported: schema::DB_VERSION });
        }
    }
    // 把临时库的 WAL 并回主文件并改回普通日志模式，换入时只需移动一个文件
    let fold = (|| -> Result<(), StoreError> {
        // 授权是用户设置的，不能从来源文件重新得到：先把原库的授权带进新库；读不出或写不进，整次失败
        let grants = read_grants_from(db_path)
            .map_err(|e| StoreError::Io(format!("重建失败，原来的库没有改动：读不出原库里的授权: {}", e)))?;
        hook(RebuildStep::GrantsRead);
        write_grants_to(&tmp, &grants)
            .map_err(|e| StoreError::Io(format!("重建失败，原来的库没有改动：授权带不进新库: {}", e)))?;
        // 手动指定同样先读出、再写进新库（设计 D4）；第 3 版没有这张表，没有指定
        let assignments = read_assignments_from(db_path)
            .map_err(|e| StoreError::Io(format!("重建失败，原来的库没有改动：读不出原库里的手动指定: {}", e)))?;
        write_assignments_to(&tmp, &assignments)
            .map_err(|e| StoreError::Io(format!("重建失败，原来的库没有改动：手动指定带不进新库: {}", e)))?;
        let conn = Connection::open(&tmp)?;
        let _: String = conn.pragma_update_and_check(None, "journal_mode", "DELETE", |r| r.get(0))?;
        Ok(())
    })();
    if let Err(e) = fold {
        remove_db_files(&tmp);
        return Err(e);
    }
    // 换下原来的库：三个文件改名为备份，失败时把已改的改回去
    remove_db_files(&bak);
    let mut moved: Vec<(std::path::PathBuf, std::path::PathBuf)> = Vec::new();
    for suffix in ["", "-wal", "-shm"] {
        let from = with_suffix(db_path, suffix);
        if !from.exists() {
            continue;
        }
        let to = with_suffix(&bak, suffix);
        if let Err(e) = std::fs::rename(&from, &to) {
            let restored = roll_back(&moved);
            remove_db_files(&tmp);
            return Err(StoreError::Io(format!("无法换下原来的库（可能有其他程序打开着它）: {}{}", e, restored)));
        }
        moved.push((from, to));
    }
    if let Err(e) = std::fs::rename(&tmp, db_path) {
        let restored = roll_back(&moved);
        remove_db_files(&tmp);
        return Err(StoreError::Io(format!("无法换入重建的库: {}{}", e, restored)));
    }
    hook(RebuildStep::Swapped);
    // 换库之后再对账一次：读授权到换库之间被别处撤销的授权，在新库里也撤销（只删不加）
    reconcile_grants(db_path, &bak)?;
    remove_db_files(&bak);
    Ok(report)
}

/// 读出一个库里的授权；库不存在或没有授权表（第 2 版的库）时没有授权。
fn read_grants_from(db_path: &Path) -> Result<Vec<super::grants::Grant>, StoreError> {
    if !db_path.exists() {
        return Ok(Vec::new());
    }
    let conn = Connection::open(db_path)?;
    conn.busy_timeout(std::time::Duration::from_millis(5000))?;
    let exists: bool =
        conn.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name = 'project_access')", [], |r| r.get(0))?;
    if !exists {
        return Ok(Vec::new());
    }
    // 第 3 版的授权表没有键列：按显示路径读出，键的算法与迁移相同
    let has_key: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('project_access') WHERE name = 'project_key')",
        [],
        |r| r.get(0),
    )?;
    if has_key {
        super::grants::read_grants(&conn)
    } else {
        super::grants::read_grants_v3(&conn)
    }
}

/// 读出一个库里的手动指定；库不存在或没有这张表（第 3 版）时没有指定。
fn read_assignments_from(db_path: &Path) -> Result<Vec<super::assign::Assignment>, StoreError> {
    if !db_path.exists() {
        return Ok(Vec::new());
    }
    let conn = Connection::open(db_path)?;
    conn.busy_timeout(std::time::Duration::from_millis(5000))?;
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name = 'session_project_assignments')",
        [],
        |r| r.get(0),
    )?;
    if !exists {
        return Ok(Vec::new());
    }
    super::assign::read_assignments(&conn)
}

/// 把手动指定写进新库并核对行数。
fn write_assignments_to(tmp: &Path, list: &[super::assign::Assignment]) -> Result<(), StoreError> {
    let mut conn = Connection::open(tmp)?;
    let tx = conn.transaction()?;
    super::assign::write_assignments(&tx, list)?;
    tx.commit()?;
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM session_project_assignments", [], |r| r.get(0))?;
    if usize::try_from(n).ok() != Some(list.len()) {
        return Err(StoreError::Io(format!("手动指定写入新库后行数对不上（应有 {} 条，实际 {} 条）", list.len(), n)));
    }
    Ok(())
}

/// 把授权写进新库并核对行数；任何一步失败都返回错误，由调用方放弃这次重建。
fn write_grants_to(tmp: &Path, grants: &[super::grants::Grant]) -> Result<(), StoreError> {
    let mut conn = Connection::open(tmp)?;
    let tx = conn.transaction()?;
    super::grants::write_grants(&tx, grants)?;
    tx.commit()?;
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM project_access", [], |r| r.get(0))?;
    if usize::try_from(n).ok() != Some(grants.len()) {
        return Err(StoreError::Io(format!("授权写入新库后行数对不上（应有 {} 条，实际 {} 条）", grants.len(), n)));
    }
    Ok(())
}

/// 换库之后对账：新库里不在备份（旧库）里的授权删除，备份读不出来时清空新库的授权。
fn reconcile_grants(db_path: &Path, bak: &Path) -> Result<(), StoreError> {
    if !bak.exists() {
        return Ok(()); // 原来没有库，也就没有授权
    }
    let result = reconcile_grants_inner(db_path, bak);
    if result.is_err() {
        // 对账本身出错（打不开新库、事务失败）：尽力清空新库的授权，偏向关闭；备份保留，下次打开时再对账（审查 F7）
        if let Ok(conn) = Connection::open(db_path) {
            let _ = conn.busy_timeout(std::time::Duration::from_millis(5000));
            let _ = conn.execute("DELETE FROM project_access", []);
        }
    }
    result
}

fn reconcile_grants_inner(db_path: &Path, bak: &Path) -> Result<(), StoreError> {
    let fail = |e: StoreError| StoreError::Io(format!("重建已完成，但无法核对授权，请到设置里检查各项目的授权: {}", e));
    let mut conn = Connection::open(db_path).map_err(|e| fail(e.into()))?;
    conn.busy_timeout(std::time::Duration::from_millis(5000)).map_err(|e| fail(e.into()))?;
    let tx = conn.transaction().map_err(|e| fail(e.into()))?;
    match read_grants_from(bak) {
        Ok(kept) => {
            // 对账只比键（设计 D6）：显示路径在两次之间可能变化，不能作为判断依据
            let keep: HashSet<&str> = kept.iter().map(|g| g.project_key.as_str()).collect();
            let now = super::grants::read_grants(&tx).map_err(fail)?;
            for g in now.iter().filter(|g| !keep.contains(g.project_key.as_str())) {
                tx.execute("DELETE FROM project_access WHERE project_key = ?1", [&g.project_key]).map_err(|e| fail(e.into()))?;
            }
        }
        // 备份读不出来：宁可全部关闭，也不保留可能已被撤销的授权
        Err(_) => {
            tx.execute("DELETE FROM project_access", []).map_err(|e| fail(e.into()))?;
        }
    }
    tx.commit().map_err(|e| fail(e.into()))
}

/// 把已改名为备份的文件改回去；返回附在错误后面的说明。
fn roll_back(moved: &[(std::path::PathBuf, std::path::PathBuf)]) -> String {
    let failed = moved.iter().rev().filter(|(f, t)| std::fs::rename(t, f).is_err()).count();
    if failed == 0 {
        "；原来的库已恢复".to_string()
    } else {
        "；原来的库没能改回原名，留在同目录的 trace.db.bak，下次采集时会自动恢复".to_string()
    }
}

/// 恢复上次被中断的重建（审查 F1、F2）：
/// - 库文件不在而备份在：换库在两次改名之间被中断，把备份改回来；
/// - 库文件和备份都在：新库已换入、还没对账就被中断，补做对账（新库里不在备份里的授权删除），再删备份。
///   不补做的话，换库前后被别处撤销的授权会留在新库里、一直有效。
///
/// 打开库的入口（采集、重建、管理授权的命令）都先调用它：库文件不在时直接打开会建出空库，授权随之丢失。
pub fn recover_swap(db_path: &Path) -> Result<(), StoreError> {
    restore_interrupted_swap(db_path)?;
    let bak = with_suffix(db_path, ".bak");
    if db_path.exists() && bak.exists() {
        reconcile_grants(db_path, &bak)?;
        remove_db_files(&bak);
    }
    Ok(())
}

/// 换库在两次改名之间被中断时（进程被结束、断电），原来的库只剩在 `.bak` 里。
/// 库文件不在而备份在时，先把备份改回原名（D12）。
fn restore_interrupted_swap(db_path: &Path) -> Result<(), StoreError> {
    let bak = with_suffix(db_path, ".bak");
    if db_path.exists() || !bak.exists() {
        return Ok(());
    }
    for suffix in ["", "-wal", "-shm"] {
        let from = with_suffix(&bak, suffix);
        if from.exists() {
            std::fs::rename(&from, with_suffix(db_path, suffix))
                .map_err(|e| StoreError::Io(format!("无法恢复上次重建中断时留下的备份库: {}", e)))?;
        }
    }
    Ok(())
}

/// 同目录下、在文件名后加后缀的路径，如 `trace.db.rebuild`、`trace.db-wal`。
fn with_suffix(path: &Path, suffix: &str) -> std::path::PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

/// 删除一个库的主文件和 `-wal`、`-shm`；不存在的忽略。只用于重建的临时库和备份（D12）。
fn remove_db_files(path: &Path) {
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(with_suffix(path, suffix));
    }
}

/// 把 `present` 之外、还没标记的来源文件标记为“来源已不存在”，返回新标记数。
/// `walk_errors` 大于 0 时什么都不做：没列出来不代表不存在（D7）。
pub(crate) fn mark_missing(tx: &Transaction, present: &HashSet<String>, walk_errors: u32) -> Result<u32, StoreError> {
    if walk_errors > 0 {
        return Ok(0);
    }
    let known: Vec<(i64, String)> = tx
        .prepare("SELECT id, path FROM source_files WHERE missing = 0")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let mut marked = 0;
    for (id, path) in known {
        if !present.contains(&path) {
            tx.execute("UPDATE source_files SET missing = 1 WHERE id = ?1", [id])?;
            marked += 1;
        }
    }
    Ok(marked)
}

// 核心入口接受文件列表（D5），测试直接传入构造的列表；应用经 ingest_root 调用同一套流程
/// 采集一批来源文件（D5、D8）：没有变化的跳过，有变化、新出现或上次失败的整份重新解析并替换。
/// 每个文件一个事务；单个文件读取失败只记在它自己的行上。打不开库时整次失败，原因写进 `error`。
#[cfg_attr(not(test), allow(dead_code))]
pub fn ingest_files(db_path: &Path, files: &[SessionFile], now_ms: i64) -> IngestReport {
    let mut report = IngestReport { started_at_ms: now_ms, ..Default::default() };
    if let Err(e) = ingest_files_into(db_path, files, now_ms, &mut report) {
        report.error = Some(e.to_string());
    }
    report.finished_at_ms = now_ms.max(super::now_ms());
    report
}

/// 库里记下的一个来源文件的指纹（D5）。
struct Fingerprint {
    size: Option<i64>,
    mtime_ms: Option<i64>,
    parser_name: Option<String>,
    parser_version: Option<i64>,
    mask_version: Option<i64>,
    status: String,
    missing: bool,
}

fn ingest_files_into(
    db_path: &Path,
    files: &[SessionFile],
    now_ms: i64,
    report: &mut IngestReport,
) -> Result<Connection, StoreError> {
    restore_interrupted_swap(db_path)?;
    let mut conn = schema::open(db_path)?;
    let written = ingest_each(&mut conn, files, now_ms, report);
    // 循环中途出错时，已提交的文件也要参与重算，否则有效份视图里会有重复（D6）。
    // 检索单元与索引紧跟有效份同步，同一个事务（N5b D3）；重建走同一条路径，新库自然带完整索引。
    let tx = conn.transaction()?;
    report.duplicate_identities = recompute_canonical(&tx)?;
    super::search_index::refresh(&tx)?;
    tx.commit()?;
    written?;
    Ok(conn)
}

/// 逐个文件采集，每个文件一个事务（D5、D8）。
fn ingest_each(conn: &mut Connection, files: &[SessionFile], now_ms: i64, report: &mut IngestReport) -> Result<(), StoreError> {
    for file in files {
        report.files_total += 1;
        let path = file.path.to_string_lossy().into_owned();
        // 先 stat 后读：两者之间文件又被追加时，下次的大小会不同，自然再采一次（D5）。
        let stat = std::fs::metadata(&file.path).and_then(|m| {
            if m.is_file() {
                Ok((m.len() as i64, mtime_ms(&m), created_ms(&m)))
            } else {
                Err(std::io::Error::other("不是普通文件"))
            }
        });
        let (size, mtime, created) = match stat {
            Ok(v) => v,
            Err(e) => {
                record_failure(conn, &path, &format!("无法读取文件信息: {}", e))?;
                report.files_failed += 1;
                continue;
            }
        };
        if let Some(fp) = fingerprint(conn, &path)? {
            let unchanged = fp.size == Some(size)
                && fp.mtime_ms == Some(mtime)
                && fp.parser_name.as_deref() == Some(PARSER_NAME)
                && fp.parser_version == Some(PARSER_VERSION as i64)
                && fp.mask_version == Some(MASK_VERSION as i64)
                && fp.status != "failed"
                && !fp.missing;
            if unchanged {
                report.files_skipped += 1;
                continue;
            }
        }
        let mut session = match parse_session_file(&file.path, &file.kind) {
            Ok(s) => s,
            Err(e) => {
                record_failure(conn, &path, &format!("无法读取文件: {}", e))?;
                report.files_failed += 1;
                continue;
            }
        };
        // 写库之前遮蔽（D9）：入库后再遮蔽会在空闲页里留下明文
        report.masked += mask_session(&mut session);
        let status = match session.status {
            ParseStatus::Full => "ok",
            ParseStatus::MetadataOnly { .. } => "metadata_only",
        };
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO source_files (source, path, size, mtime_ms, parser_name, parser_version, mask_version,
                status, error, missing, last_ingested_at_ms, created_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, NULL, 0, ?9, ?10)
             ON CONFLICT(path) DO UPDATE SET
                source = excluded.source, size = excluded.size, mtime_ms = excluded.mtime_ms,
                parser_name = excluded.parser_name, parser_version = excluded.parser_version,
                mask_version = excluded.mask_version, status = excluded.status, error = NULL,
                missing = 0, last_ingested_at_ms = excluded.last_ingested_at_ms,
                created_ms = excluded.created_ms",
            params![
                enum_str(&session.source),
                path,
                size,
                mtime,
                PARSER_NAME,
                PARSER_VERSION,
                MASK_VERSION,
                status,
                now_ms,
                created
            ],
        )?;
        let file_id: i64 = tx.query_row("SELECT id FROM source_files WHERE path = ?1", [&path], |r| r.get(0))?;
        tx.execute("DELETE FROM sessions WHERE file_id = ?1", [file_id])?;
        let counts = write_session(&tx, file_id, &session)?;
        tx.commit()?;
        report.files_processed += 1;
        report.turns_written += counts.turns;
        report.actions_written += counts.actions;
    }
    Ok(())
}

/// 对全库重算每个身份的有效那份（D6），返回有不止一份的身份数。
pub(crate) fn recompute_canonical(tx: &Transaction) -> Result<u32, StoreError> {
    // 组内排序（D6）：不是复制来的优先；会话开始早的优先；开始时间相同时文件创建早的优先；
    // 来源路径小的优先；最后按主键只为让结果确定。取不到的时间排在后面。
    const ORDER: &str = "x.is_copy,
        s.started_at_ms IS NULL, s.started_at_ms,
        f.created_ms IS NULL, f.created_ms,
        s.source_path, x.id";
    for (table, key) in [("turns", "record_id"), ("actions", "call_id")] {
        // 只写值有变化的行：没有文件变化时一行都不改，不产生 WAL
        tx.execute(
            &format!(
                "UPDATE {t} SET is_canonical = n.v FROM (
                    SELECT x.id,
                        CASE WHEN x.{k} IS NULL THEN 1
                             WHEN ROW_NUMBER() OVER (PARTITION BY x.source, x.{k} ORDER BY {o}) = 1 THEN 1
                             ELSE 0 END AS v
                    FROM {t} x
                    JOIN sessions s ON s.id = x.session_id
                    JOIN source_files f ON f.id = s.file_id
                ) AS n
                WHERE {t}.id = n.id AND {t}.is_canonical IS NOT n.v",
                t = table,
                k = key,
                o = ORDER
            ),
            [],
        )?;
    }
    let dup: i64 = tx.query_row(
        "SELECT
            (SELECT COUNT(*) FROM (SELECT 1 FROM turns WHERE record_id IS NOT NULL
                GROUP BY source, record_id HAVING COUNT(*) > 1))
          + (SELECT COUNT(*) FROM (SELECT 1 FROM actions GROUP BY source, call_id HAVING COUNT(*) > 1))",
        [],
        |r| r.get(0),
    )?;
    Ok(dup as u32)
}

fn mtime_ms(m: &std::fs::Metadata) -> i64 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 文件的创建时间；平台或文件系统不提供时为空（D6 的平局判定排在后面）。
fn created_ms(m: &std::fs::Metadata) -> Option<i64> {
    m.created()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
}

fn fingerprint(conn: &Connection, path: &str) -> Result<Option<Fingerprint>, StoreError> {
    Ok(conn
        .query_row(
            "SELECT size, mtime_ms, parser_name, parser_version, mask_version, status, missing
             FROM source_files WHERE path = ?1",
            [path],
            |r| {
                Ok(Fingerprint {
                    size: r.get(0)?,
                    mtime_ms: r.get(1)?,
                    parser_name: r.get(2)?,
                    parser_version: r.get(3)?,
                    mask_version: r.get(4)?,
                    status: r.get(5)?,
                    missing: r.get(6)?,
                })
            },
        )
        .optional()?)
}

/// 读取失败（D8）：保留库里原有的内容和指纹，只标记失败并写原因，下次采集会重试。
fn record_failure(conn: &Connection, path: &str, error: &str) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO source_files (source, path, status, error, missing)
         VALUES (?1, ?2, 'failed', ?3, 0)
         ON CONFLICT(path) DO UPDATE SET status = 'failed', error = excluded.error, missing = 0",
        params![enum_str(&SourceKind::ClaudeCode), path, error],
    )?;
    Ok(())
}

/// 一次写入的行数。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct WriteCounts {
    pub turns: u32,
    pub actions: u32,
    pub file_touches: u32,
}

/// 枚举按 serde 的 snake_case 名字存成字符串。
pub(crate) fn enum_str<T: Serialize>(v: &T) -> String {
    match serde_json::to_value(v) {
        Ok(serde_json::Value::String(s)) => s,
        other => panic!("枚举应序列化为字符串: {:?}", other),
    }
}

/// 文件自己的会话标识（D6）：主会话是文件名，子 agent 是父会话标识。
pub(crate) fn own_session_id(s: &TraceSession) -> &str {
    match &s.parent {
        Some(p) => &p.session_id,
        None => &s.source_session_id,
    }
}

/// 轮次或动作是否复制自别的会话（D6）：原始会话标识存在且与文件自己的不同。
pub(crate) fn is_copy(origin: Option<&str>, own: &str) -> bool {
    matches!(origin, Some(o) if o != own)
}

/// 把一个会话写进库，挂在 `file_id` 这个来源文件下。调用方负责先删掉这个文件原来的会话。
/// `is_canonical` 先写 1，由每次采集结束时的重算改正（D6）。
pub(crate) fn write_session(tx: &Transaction, file_id: i64, s: &TraceSession) -> Result<WriteCounts, StoreError> {
    let source = enum_str(&s.source);
    let (status_kind, status_reason) = match &s.status {
        ParseStatus::Full => ("full", None),
        ParseStatus::MetadataOnly { reason } => ("metadata_only", Some(reason.as_str())),
    };
    let parent = s.parent.as_ref();
    // 项目路径写入规范形式和键（N5 设计 D8）；空白路径视为没有项目
    let project = s.project_path.as_deref().and_then(canonical);
    tx.execute(
        "INSERT INTO sessions (file_id, source, source_session_id,
            parent_session_id, parent_tool_call_id, parent_agent_id, parent_agent_type,
            project_path, git_branch, title, started_at_ms, ended_at_ms,
            models, observed_session_ids, diagnostics, status_kind, status_reason, schema_version, source_path, project_key)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20)",
        params![
            file_id,
            source,
            s.source_session_id,
            parent.map(|p| &p.session_id),
            parent.and_then(|p| p.tool_call_id.as_ref()),
            parent.and_then(|p| p.agent_id.as_ref()),
            parent.and_then(|p| p.agent_type.as_ref()),
            project.as_ref().map(|c| c.display.as_str()),
            s.git_branch,
            s.title,
            s.started_at_ms,
            s.ended_at_ms,
            to_json(&s.models),
            to_json(&s.observed_session_ids),
            to_json(&s.diagnostics),
            status_kind,
            status_reason,
            s.schema_version,
            s.source_ref.path,
            project.as_ref().map(|c| c.key.as_str()),
        ],
    )?;
    let session_id = tx.last_insert_rowid();
    let own = own_session_id(s);
    let mut counts = WriteCounts::default();
    let mut turn_stmt = tx.prepare_cached(
        "INSERT INTO turns (session_id, source, idx, kind, record_id, origin_session_id, is_copy, is_canonical,
            started_at_ms, ended_at_ms, user_text, image_count, assistant_text, source_line)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, ?8, ?9, ?10, ?11, ?12, ?13)",
    )?;
    let mut action_stmt = tx.prepare_cached(
        "INSERT INTO actions (turn_id, session_id, source, idx, call_id, record_id, origin_session_id, is_copy, is_canonical,
            kind, tool_name, input, output, output_has_non_text, is_error, started_at_ms, completed_at_ms, source_line)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
    )?;
    let mut touch_stmt =
        tx.prepare_cached("INSERT INTO file_touches (action_id, idx, path, path_key, access) VALUES (?1, ?2, ?3, ?4, ?5)")?;
    for turn in &s.turns {
        turn_stmt.execute(params![
            session_id,
            source,
            turn.index,
            enum_str(&turn.kind),
            turn.record_id,
            turn.origin_session_id,
            is_copy(turn.origin_session_id.as_deref(), own),
            turn.started_at_ms,
            turn.ended_at_ms,
            turn.user_text,
            turn.image_count,
            turn.assistant_text,
            turn.source_ref.line,
        ])?;
        let turn_id = tx.last_insert_rowid();
        counts.turns += 1;
        for (ai, a) in turn.actions.iter().enumerate() {
            action_stmt.execute(params![
                turn_id,
                session_id,
                source,
                ai as i64,
                a.call_id,
                a.record_id,
                a.origin_session_id,
                is_copy(a.origin_session_id.as_deref(), own),
                enum_str(&a.kind),
                a.tool_name,
                to_json(&a.input),
                a.output,
                a.output_has_non_text,
                a.is_error,
                a.started_at_ms,
                a.completed_at_ms,
                a.source_ref.line,
            ])?;
            let action_id = tx.last_insert_rowid();
            counts.actions += 1;
            for (fi, t) in a.file_touches.iter().enumerate() {
                // 无效路径（规范化为空）保留原值，键为空
                let (path, key) = match canonical(&t.path) {
                    Some(c) => (c.display, Some(c.key)),
                    None => (t.path.clone(), None),
                };
                touch_stmt.execute(params![action_id, fi as i64, path, key, enum_str(&t.access)])?;
                counts.file_touches += 1;
            }
        }
    }
    Ok(counts)
}

fn to_json<T: Serialize>(v: &T) -> String {
    serde_json::to_string(v).expect("模型类型总能序列化")
}

/// 测试用：把库里的会话读回成模型，便于与解析器输出整体比较（不含库内主键）。
#[cfg(test)]
pub(crate) mod read_back {
    use rusqlite::{params, Connection, OptionalExtension};
    use serde::de::DeserializeOwned;

    use crate::trace::model::*;

    fn enum_from<T: DeserializeOwned>(s: String) -> T {
        serde_json::from_value(serde_json::Value::String(s)).unwrap()
    }

    fn json<T: DeserializeOwned>(s: String) -> T {
        serde_json::from_str(&s).unwrap()
    }

    /// 按来源路径读回会话；没有这个文件的会话时返回 `None`。
    pub fn session_by_path(conn: &Connection, path: &str) -> Option<TraceSession> {
        let row = conn
            .query_row(
                "SELECT s.id, s.source, s.source_session_id, s.parent_session_id, s.parent_tool_call_id,
                        s.parent_agent_id, s.parent_agent_type, s.project_path, s.git_branch, s.title,
                        s.started_at_ms, s.ended_at_ms, s.models, s.observed_session_ids, s.diagnostics,
                        s.status_kind, s.status_reason, s.schema_version, s.source_path,
                        f.parser_name, f.parser_version
                 FROM sessions s JOIN source_files f ON f.id = s.file_id WHERE f.path = ?1",
                [path],
                |r| {
                    let id: i64 = r.get(0)?;
                    let parent_session: Option<String> = r.get(3)?;
                    let status_kind: String = r.get(15)?;
                    let status_reason: Option<String> = r.get(16)?;
                    Ok((
                        id,
                        TraceSession {
                            schema_version: r.get(17)?,
                            parser: ParserInfo { name: r.get(19)?, version: r.get(20)? },
                            source: enum_from(r.get(1)?),
                            source_session_id: r.get(2)?,
                            observed_session_ids: json(r.get(13)?),
                            project_path: r.get(7)?,
                            git_branch: r.get(8)?,
                            title: r.get(9)?,
                            started_at_ms: r.get(10)?,
                            ended_at_ms: r.get(11)?,
                            parent: match parent_session {
                                Some(session_id) => Some(ParentLink {
                                    session_id,
                                    tool_call_id: r.get(4)?,
                                    agent_id: r.get(5)?,
                                    agent_type: r.get(6)?,
                                }),
                                None => None,
                            },
                            models: json(r.get(12)?),
                            turns: Vec::new(),
                            status: match status_kind.as_str() {
                                "full" => ParseStatus::Full,
                                _ => ParseStatus::MetadataOnly { reason: status_reason.unwrap_or_default() },
                            },
                            diagnostics: json(r.get(14)?),
                            source_ref: SourceRef { path: r.get(18)?, line: None },
                        },
                    ))
                },
            )
            .optional()
            .unwrap();
        let (session_id, mut session) = row?;
        let path = session.source_ref.path.clone();
        let mut turns_stmt = conn
            .prepare(
                "SELECT id, idx, kind, record_id, origin_session_id, started_at_ms, ended_at_ms,
                        user_text, image_count, assistant_text, source_line
                 FROM turns WHERE session_id = ?1 ORDER BY idx",
            )
            .unwrap();
        let turns: Vec<(i64, Turn)> = turns_stmt
            .query_map([session_id], |r| {
                Ok((
                    r.get(0)?,
                    Turn {
                        index: r.get(1)?,
                        kind: enum_from(r.get(2)?),
                        record_id: r.get(3)?,
                        origin_session_id: r.get(4)?,
                        started_at_ms: r.get(5)?,
                        ended_at_ms: r.get(6)?,
                        user_text: r.get(7)?,
                        image_count: r.get(8)?,
                        assistant_text: r.get(9)?,
                        actions: Vec::new(),
                        source_ref: SourceRef { path: path.clone(), line: r.get(10)? },
                    },
                ))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let mut action_stmt = conn
            .prepare(
                "SELECT id, call_id, record_id, origin_session_id, kind, tool_name, input, output,
                        output_has_non_text, is_error, started_at_ms, completed_at_ms, source_line
                 FROM actions WHERE turn_id = ?1 ORDER BY idx",
            )
            .unwrap();
        let mut touch_stmt =
            conn.prepare("SELECT path, access FROM file_touches WHERE action_id = ?1 ORDER BY idx").unwrap();
        for (turn_id, mut turn) in turns {
            let actions: Vec<(i64, Action)> = action_stmt
                .query_map(params![turn_id], |r| {
                    Ok((
                        r.get(0)?,
                        Action {
                            call_id: r.get(1)?,
                            record_id: r.get(2)?,
                            origin_session_id: r.get(3)?,
                            kind: enum_from(r.get(4)?),
                            tool_name: r.get(5)?,
                            input: json(r.get(6)?),
                            output: r.get(7)?,
                            output_has_non_text: r.get(8)?,
                            is_error: r.get(9)?,
                            started_at_ms: r.get(10)?,
                            completed_at_ms: r.get(11)?,
                            file_touches: Vec::new(),
                            source_ref: SourceRef { path: path.clone(), line: r.get(12)? },
                        },
                    ))
                })
                .unwrap()
                .map(Result::unwrap)
                .collect();
            for (action_id, mut action) in actions {
                action.file_touches = touch_stmt
                    .query_map([action_id], |r| {
                        Ok(FileTouch { path: r.get(0)?, access: enum_from(r.get(1)?) })
                    })
                    .unwrap()
                    .map(Result::unwrap)
                    .collect();
                turn.actions.push(action);
            }
            session.turns.push(turn);
        }
        Some(session)
    }
}

#[cfg(test)]
mod tests {

    /// 解析器的输出按“写入时的规则”改成库里的样子：项目路径与触达路径取规范形式（N5 设计 D8）。
    /// 圆整比较时，库里读回的会话应等于它。
    fn as_stored(mut s: TraceSession) -> TraceSession {
        s.project_path = s.project_path.as_deref().and_then(crate::store::path::canonical).map(|c| c.display);
        for turn in s.turns.iter_mut() {
            for action in turn.actions.iter_mut() {
                for ft in action.file_touches.iter_mut() {
                    if let Some(c) = crate::store::path::canonical(&ft.path) {
                        ft.path = c.display;
                    }
                }
            }
        }
        s
    }
    use std::path::{Path, PathBuf};

    use rusqlite::Connection;

    use super::read_back::session_by_path;
    use super::*;
    use crate::store::schema;
    use crate::store::test_util::TempDir;
    use crate::trace::claude_code::{parse_session_file, SessionKind};

    fn fixture(relative: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_code").join(relative)
    }

    fn subagent(name: &str) -> (PathBuf, SessionKind) {
        let dir = fixture("main/demo-session-0001/subagents");
        let meta = dir.join(format!("{}.meta.json", name));
        (
            dir.join(format!("{}.jsonl", name)),
            SessionKind::Subagent {
                parent_session_id: "demo-session-0001".into(),
                meta_path: meta.exists().then_some(meta),
            },
        )
    }

    /// 登记来源文件并写入会话，返回写入的行数。
    fn store(conn: &mut Connection, s: &TraceSession) -> WriteCounts {
        let tx = conn.transaction().unwrap();
        tx.execute(
            "INSERT INTO source_files (source, path, size, mtime_ms, parser_name, parser_version, mask_version, status, missing)
             VALUES (?1, ?2, 0, 0, ?3, ?4, 1, 'ok', 0)",
            params![enum_str(&s.source), s.source_ref.path, s.parser.name, s.parser.version],
        )
        .unwrap();
        let file_id = tx.last_insert_rowid();
        let counts = write_session(&tx, file_id, s).unwrap();
        tx.commit().unwrap();
        counts
    }

    fn all_fixture_sessions() -> Vec<TraceSession> {
        let mut out = vec![parse_session_file(&fixture("main/demo-session-0001.jsonl"), &SessionKind::Main).unwrap()];
        for name in ["agent-a1", "agent-a2", "agent-a3"] {
            let (p, k) = subagent(name);
            out.push(parse_session_file(&p, &k).unwrap());
        }
        for name in ["degraded/empty.jsonl", "degraded/unknown-format.jsonl"] {
            out.push(parse_session_file(&fixture(name), &SessionKind::Main).unwrap());
        }
        out
    }

    // 规格 trace-store「读回与解析结果一致」
    #[test]
    fn stored_sessions_read_back_equal_to_parser_output() {
        let dir = TempDir::new("ingest_roundtrip");
        let mut conn = schema::open(&dir.db()).unwrap();
        let sessions = all_fixture_sessions();
        for s in &sessions {
            let c = store(&mut conn, s);
            let actions: usize = s.turns.iter().map(|t| t.actions.len()).sum();
            assert_eq!((c.turns as usize, c.actions as usize), (s.turns.len(), actions));
        }
        for s in &sessions {
            let back = session_by_path(&conn, &s.source_ref.path).expect("读回会话");
            assert_eq!(back, as_stored(s.clone()), "{}", s.source_ref.path);
        }
        // 确认 fixture 覆盖了要比较的字段：父链接、降级、文件触达、复制来的轮次
        assert!(sessions.iter().any(|s| s.parent.is_some()));
        assert!(sessions.iter().any(|s| matches!(s.status, ParseStatus::MetadataOnly { .. })));
        assert!(sessions[0].turns.iter().flat_map(|t| &t.actions).any(|a| !a.file_touches.is_empty()));
    }

    #[test]
    fn copied_turns_and_actions_are_marked_as_copies() {
        let dir = TempDir::new("ingest_is_copy");
        let mut conn = schema::open(&dir.db()).unwrap();
        for s in all_fixture_sessions() {
            store(&mut conn, &s);
        }
        let copied_turns: Vec<String> = conn
            .prepare("SELECT record_id FROM turns WHERE is_copy = 1 ORDER BY record_id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(copied_turns, vec!["u-016"]);
        let copied_actions: Vec<String> = conn
            .prepare("SELECT call_id FROM actions WHERE is_copy = 1 ORDER BY call_id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(copied_actions, vec!["call-grep-1"]);
        // 子 agent 的轮次自带的是父会话标识，不算复制
        let sub_copies: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM turns t JOIN sessions s ON s.id = t.session_id
                 WHERE s.parent_session_id IS NOT NULL AND t.is_copy = 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(sub_copies, 0);
        let sub_turns: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM turns t JOIN sessions s ON s.id = t.session_id WHERE s.parent_session_id IS NOT NULL",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(sub_turns > 0);
    }

    // ── 任务 1.4：按文件增量采集 ──

    use crate::trace::claude_code::SessionFile;

    const NOW: i64 = 1_800_000_000_000;

    /// 把主会话和 agent-a1 复制进临时目录，返回两个来源文件。
    fn copy_fixtures(dir: &TempDir) -> Vec<SessionFile> {
        let root = dir.0.join("projects").join("demo");
        let sub = root.join("demo-session-0001").join("subagents");
        std::fs::create_dir_all(&sub).unwrap();
        let main = root.join("demo-session-0001.jsonl");
        std::fs::copy(fixture("main/demo-session-0001.jsonl"), &main).unwrap();
        let agent = sub.join("agent-a1.jsonl");
        let (src, _) = subagent("agent-a1");
        std::fs::copy(src, &agent).unwrap();
        let meta = sub.join("agent-a1.meta.json");
        std::fs::copy(fixture("main/demo-session-0001/subagents/agent-a1.meta.json"), &meta).unwrap();
        vec![
            SessionFile { path: main, kind: SessionKind::Main },
            SessionFile {
                path: agent,
                kind: SessionKind::Subagent { parent_session_id: "demo-session-0001".into(), meta_path: Some(meta) },
            },
        ]
    }

    fn count(conn: &Connection, table: &str) -> i64 {
        conn.query_row(&format!("SELECT COUNT(*) FROM {}", table), [], |r| r.get(0)).unwrap()
    }

    fn table_counts(db: &Path) -> [i64; 4] {
        let conn = Connection::open(db).unwrap();
        ["sessions", "turns", "actions", "file_touches"].map(|t| count(&conn, t))
    }

    fn path_str(p: &Path) -> String {
        p.to_string_lossy().into_owned()
    }

    fn file_row(db: &Path, path: &Path) -> (String, Option<String>, Option<i64>) {
        let conn = Connection::open(db).unwrap();
        conn.query_row(
            "SELECT status, error, size FROM source_files WHERE path = ?1",
            [path_str(path)],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
    }

    fn turn_count(db: &Path, path: &Path) -> usize {
        session_by_path(&Connection::open(db).unwrap(), &path_str(path)).unwrap().turns.len()
    }

    // 规格 trace-store「重复采集」
    #[test]
    fn second_ingest_skips_unchanged_files() {
        let dir = TempDir::new("ingest_repeat");
        let files = copy_fixtures(&dir);
        let first = ingest_files(&dir.db(), &files, NOW);
        assert_eq!(first.error, None);
        assert_eq!((first.files_total, first.files_processed, first.files_skipped, first.files_failed), (2, 2, 0, 0));
        assert!(first.turns_written > 0 && first.actions_written > 0);
        let before = table_counts(&dir.db());
        assert!(before[0] == 2 && before[1] > 0 && before[2] > 0 && before[3] > 0, "{:?}", before);
        let second = ingest_files(&dir.db(), &files, NOW + 1);
        assert_eq!((second.files_processed, second.files_skipped, second.turns_written), (0, 2, 0));
        assert_eq!(table_counts(&dir.db()), before);
    }

    // 规格 trace-store「文件追加了内容」
    #[test]
    fn appended_file_is_reprocessed_without_duplicates() {
        let dir = TempDir::new("ingest_append");
        let files = copy_fixtures(&dir);
        ingest_files(&dir.db(), &files, NOW);
        let main = &files[0].path;
        let turns_before = turn_count(&dir.db(), main);
        let record = concat!(
            r#"{"parentUuid":"u-023","isSidechain":false,"type":"user","uuid":"u-900","#,
            r#""timestamp":"2026-03-01T10:01:00.000Z","sessionId":"demo-session-0001","#,
            r#""message":{"role":"user","content":"追加的问题"}}"#,
            "\n"
        );
        let mut content = std::fs::read_to_string(main).unwrap();
        content.push_str(record);
        std::fs::write(main, content).unwrap();
        let r = ingest_files(&dir.db(), &files, NOW + 1);
        assert_eq!((r.files_processed, r.files_skipped), (1, 1));
        let conn = Connection::open(dir.db()).unwrap();
        let back = session_by_path(&conn, &path_str(main)).unwrap();
        assert_eq!(back.turns.len(), turns_before + 1);
        assert_eq!(back.turns.last().unwrap().user_text.as_deref(), Some("追加的问题"));
        assert_eq!(count(&conn, "sessions"), 2, "整份替换，不重复");
        let dup: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM (SELECT record_id FROM turns WHERE record_id IS NOT NULL
                 GROUP BY session_id, record_id HAVING COUNT(*) > 1)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(dup, 0);
    }

    // 规格 trace-store「解析器版本变化」；遮蔽规则版本同理（D5）
    #[test]
    fn parser_or_mask_version_change_reprocesses() {
        let dir = TempDir::new("ingest_version");
        let files = copy_fixtures(&dir);
        ingest_files(&dir.db(), &files, NOW);
        let conn = Connection::open(dir.db()).unwrap();
        conn.execute(
            "UPDATE source_files SET parser_version = parser_version - 1 WHERE path = ?1",
            [path_str(&files[0].path)],
        )
        .unwrap();
        let r = ingest_files(&dir.db(), &files, NOW + 1);
        assert_eq!((r.files_processed, r.files_skipped), (1, 1));
        conn.execute(
            "UPDATE source_files SET mask_version = mask_version - 1 WHERE path = ?1",
            [path_str(&files[1].path)],
        )
        .unwrap();
        let r = ingest_files(&dir.db(), &files, NOW + 2);
        assert_eq!((r.files_processed, r.files_skipped), (1, 1));
        let r = ingest_files(&dir.db(), &files, NOW + 3);
        assert_eq!((r.files_processed, r.files_skipped), (0, 2), "重采后指纹已更新");
    }

    // 规格 trace-store「上次失败的文件」
    #[test]
    fn failed_file_is_retried_and_flag_cleared() {
        let dir = TempDir::new("ingest_retry");
        let path = dir.0.join("x.jsonl");
        std::fs::create_dir_all(&path).unwrap(); // 同名目录：读取失败
        let files = vec![SessionFile { path: path.clone(), kind: SessionKind::Main }];
        let r = ingest_files(&dir.db(), &files, NOW);
        assert_eq!((r.files_processed, r.files_failed), (0, 1));
        let (status, error, size) = file_row(&dir.db(), &path);
        assert_eq!(status, "failed");
        assert!(error.is_some());
        assert_eq!(size, None, "失败时不记录大小");
        std::fs::remove_dir(&path).unwrap();
        std::fs::copy(fixture("main/demo-session-0001.jsonl"), &path).unwrap();
        let r = ingest_files(&dir.db(), &files, NOW + 1);
        assert_eq!((r.files_processed, r.files_failed), (1, 0));
        let (status, error, _) = file_row(&dir.db(), &path);
        assert_eq!((status.as_str(), error), ("ok", None));
    }

    // D5：上次失败的文件即使大小和修改时间都没变也重试
    #[test]
    fn failed_status_alone_forces_retry() {
        let dir = TempDir::new("ingest_failed_flag");
        let files = copy_fixtures(&dir);
        ingest_files(&dir.db(), &files, NOW);
        let conn = Connection::open(dir.db()).unwrap();
        conn.execute(
            "UPDATE source_files SET status = 'failed', error = 'x' WHERE path = ?1",
            [path_str(&files[0].path)],
        )
        .unwrap();
        let r = ingest_files(&dir.db(), &files, NOW + 1);
        assert_eq!((r.files_processed, r.files_skipped), (1, 1));
        assert_eq!(file_row(&dir.db(), &files[0].path).0, "ok");
    }

    // 规格 trace-store「一个文件读不了」：原有内容保留，指纹不更新
    #[test]
    fn read_failure_keeps_previous_content() {
        let dir = TempDir::new("ingest_keep");
        let files = copy_fixtures(&dir);
        ingest_files(&dir.db(), &files, NOW);
        let main = &files[0].path;
        let (_, _, size_before) = file_row(&dir.db(), main);
        let turns_before = turn_count(&dir.db(), main);
        std::fs::remove_file(main).unwrap();
        std::fs::create_dir(main).unwrap();
        let r = ingest_files(&dir.db(), &files, NOW + 1);
        assert_eq!((r.files_failed, r.files_skipped), (1, 1));
        let (status, error, size) = file_row(&dir.db(), main);
        assert_eq!(status, "failed");
        assert!(error.is_some());
        assert_eq!(size, size_before);
        assert_eq!(turn_count(&dir.db(), main), turns_before);
    }

    // D8：打不开库属于整次失败
    #[test]
    fn unopenable_db_fails_the_whole_run() {
        let dir = TempDir::new("ingest_bad_db");
        let files = copy_fixtures(&dir);
        let blocker = dir.0.join("not-a-dir");
        std::fs::write(&blocker, "x").unwrap();
        let r = ingest_files(&blocker.join("trace.db"), &files, NOW);
        assert!(r.error.is_some());
        assert_eq!((r.files_processed, r.files_failed), (0, 0));
    }

    // ── 任务 2.1：跨文件有效份的重算 ──
    //
    // fixture（store/ 下，全部虚构）：
    //   sess-orig   原会话 A，轮次 o1、o2、o3
    //   sess-resume 续接 B，复制 A 的 o1、o2（带 A 的会话标识），再有自己的 b1
    //   sess-fork-c 分叉 C，复制 A 的 o2 并改写会话标识，开始得比 A 晚
    //   sess-fork-e 分叉 E，复制 A 的 o1 并改写会话标识，与 A 同时开始，路径排在 A 前面
    //   sess-pure   纯复制 D，内容全部来自 A

    /// 按给定顺序把 store fixture 新建进临时目录（逐个新建，创建时间依次变晚）。
    fn stage(dir: &TempDir, names: &[&str]) -> Vec<SessionFile> {
        let root = dir.0.join("projects").join("demo");
        std::fs::create_dir_all(&root).unwrap();
        names
            .iter()
            .map(|n| {
                let dst = root.join(format!("{}.jsonl", n));
                let bytes = std::fs::read(fixture(&format!("store/{}.jsonl", n))).unwrap();
                std::fs::write(&dst, bytes).unwrap();
                std::thread::sleep(std::time::Duration::from_millis(30));
                SessionFile { path: dst, kind: SessionKind::Main }
            })
            .collect()
    }

    /// 有效的那份所在的会话（文件名），按身份查；每个身份必须恰好一份有效。
    fn turn_owner(db: &Path, record_id: &str) -> String {
        owners(db, "canonical_turns", "record_id", record_id)
    }

    fn action_owner(db: &Path, call_id: &str) -> String {
        owners(db, "canonical_actions", "call_id", call_id)
    }

    fn owners(db: &Path, view: &str, col: &str, id: &str) -> String {
        let conn = Connection::open(db).unwrap();
        let v: Vec<String> = conn
            .prepare(&format!(
                "SELECT s.source_session_id FROM {} x JOIN sessions s ON s.id = x.session_id WHERE x.{} = ?1",
                view, col
            ))
            .unwrap()
            .query_map([id], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(v.len(), 1, "{} 应恰好一份有效: {:?}", id, v);
        v.into_iter().next().unwrap()
    }

    fn canonical_set(db: &Path) -> Vec<(String, String, i64)> {
        let conn = Connection::open(db).unwrap();
        let mut out: Vec<(String, String, i64)> = conn
            .prepare(
                "SELECT s.source_session_id, COALESCE(t.record_id, ''), t.idx FROM canonical_turns t
                 JOIN sessions s ON s.id = t.session_id
                 UNION ALL
                 SELECT s.source_session_id, a.call_id, a.idx FROM canonical_actions a
                 JOIN sessions s ON s.id = a.session_id",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        out.sort();
        out
    }

    fn index_is_consistent(db: &Path) {
        crate::store::search_index::assert_index_consistent(&Connection::open(db).unwrap());
    }

    /// 这个记录标识的轮次，有检索单元的那些在哪个会话下。
    fn unit_owners(db: &Path, record_id: &str) -> Vec<String> {
        let conn = Connection::open(db).unwrap();
        let mut v: Vec<String> = conn
            .prepare(
                "SELECT s.source_session_id FROM search_units u JOIN turns t ON t.id = u.turn_id
                 JOIN sessions s ON s.id = t.session_id WHERE t.record_id = ?1",
            )
            .unwrap()
            .query_map([record_id], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        v.sort();
        v
    }

    /// 检索单元按自然键（来源文件名、行号、类型、动作位置）列出，不含库内主键。
    /// 只取文件名，不同临时目录里的同一组 fixture 也能比较。
    fn unit_keys(db: &Path) -> Vec<(String, Option<i64>, String, Option<i64>)> {
        let conn = Connection::open(db).unwrap();
        let mut v: Vec<(String, Option<i64>, String, Option<i64>)> = conn
            .prepare(
                "SELECT s.source_path, t.source_line, 'turn', NULL FROM search_units u
                   JOIN turns t ON t.id = u.turn_id JOIN sessions s ON s.id = t.session_id
                 UNION ALL
                 SELECT s.source_path, a.source_line, 'action', a.idx FROM search_units u
                   JOIN actions a ON a.id = u.action_id JOIN sessions s ON s.id = a.session_id",
            )
            .unwrap()
            .query_map([], |r| {
                let path: String = r.get(0)?;
                let name = Path::new(&path).file_name().unwrap().to_string_lossy().into_owned();
                Ok((name, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        v.sort();
        v
    }

    /// 有身份的单元的 id（没有记录标识的轮次每次重采都换新单元）。
    fn unit_ids(db: &Path) -> std::collections::BTreeSet<i64> {
        Connection::open(db)
            .unwrap()
            .prepare("SELECT id FROM search_units WHERE ident IS NOT NULL")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    fn turn_unit_id(db: &Path, record_id: &str) -> i64 {
        Connection::open(db)
            .unwrap()
            .query_row(
                "SELECT u.id FROM search_units u JOIN turns t ON t.id = u.turn_id WHERE t.record_id = ?1",
                [record_id],
                |r| r.get(0),
            )
            .unwrap()
    }

    fn phrase_hits(db: &Path, phrase: &str) -> i64 {
        Connection::open(db)
            .unwrap()
            .query_row("SELECT COUNT(*) FROM search_fts WHERE search_fts MATCH ?1", [format!("\"{}\"", phrase)], |r| r.get(0))
            .unwrap()
    }

    // trace-search「新采集的内容可以搜到」「文件被改写」
    #[test]
    fn index_follows_new_and_rewritten_files() {
        let dir = TempDir::new("index_rewrite");
        let files = copy_fixtures(&dir);
        ingest_files(&dir.db(), &files, NOW);
        index_is_consistent(&dir.db());
        assert!(count(&Connection::open(dir.db()).unwrap(), "search_units") > 0);
        let first = unit_ids(&dir.db());

        let main = &files[0].path;
        let original = std::fs::read_to_string(main).unwrap();
        let record = concat!(
            r#"{"parentUuid":"u-023","isSidechain":false,"type":"user","uuid":"u-900","#,
            r#""timestamp":"2026-03-01T10:01:00.000Z","sessionId":"demo-session-0001","#,
            r#""message":{"role":"user","content":"追加的一个问题"}}"#,
            "\n"
        );
        std::fs::write(main, format!("{}{}", original, record)).unwrap();
        ingest_files(&dir.db(), &files, NOW + 1);
        index_is_consistent(&dir.db());
        assert_eq!(phrase_hits(&dir.db(), "追加的一个问题"), 1);
        // trace-search「会话追加内容后再采集」：原来的单元都保留
        let appended = unit_ids(&dir.db());
        assert!(first.is_subset(&appended), "追加一轮后原来有身份的单元应都保留");
        assert_eq!(appended.len(), first.len() + 1);

        // 去掉这一轮（文件变短、修改时间变化）再采集
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(main, &original).unwrap();
        ingest_files(&dir.db(), &files, NOW + 2);
        index_is_consistent(&dir.db());
        assert_eq!(phrase_hits(&dir.db(), "追加的一个问题"), 0, "去掉的那一轮不应再搜到");
        assert_eq!(unit_ids(&dir.db()), first, "去掉追加的一轮后剩下原来有身份的单元");
    }

    // trace-search「大量内容重新采集」：规则版本升级，全部文件重采
    #[test]
    fn index_survives_reingesting_everything() {
        let dir = TempDir::new("index_reingest_all");
        let files = stage(&dir, &["sess-orig", "sess-resume", "sess-fork-c", "sess-pure"]);
        ingest_files(&dir.db(), &files, NOW);
        let before = unit_keys(&dir.db());
        let before_ids = unit_ids(&dir.db());
        Connection::open(dir.db()).unwrap().execute("UPDATE source_files SET mask_version = mask_version - 1", []).unwrap();
        let r = ingest_files(&dir.db(), &files, NOW + 1);
        assert_eq!(r.files_processed, 4);
        index_is_consistent(&dir.db());
        assert_eq!(unit_keys(&dir.db()), before);
        // 遮蔽结果没变，有身份的单元全部复用
        assert_eq!(unit_ids(&dir.db()), before_ids);
    }

    // trace-search「没有变化时索引不变」
    #[test]
    fn unchanged_ingest_leaves_the_index_alone() {
        let dir = TempDir::new("index_quiet");
        let files = stage(&dir, &["sess-orig", "sess-resume"]);
        ingest_files(&dir.db(), &files, NOW);
        let snapshot = |db: &Path| -> (i64, i64, i64) {
            let c = Connection::open(db).unwrap();
            c.query_row(
                "SELECT (SELECT COUNT(*) FROM search_units), (SELECT coalesce(max(id), 0) FROM search_units),
                        (SELECT COUNT(*) FROM search_fts_docsize)",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap()
        };
        let before = snapshot(&dir.db());
        assert!(before.0 > 0);
        let wal = |mode: &str| -> i64 {
            Connection::open(dir.db())
                .unwrap()
                .query_row(&format!("PRAGMA wal_checkpoint({})", mode), [], |r| r.get(1))
                .unwrap()
        };
        wal("TRUNCATE");
        let r = ingest_files(&dir.db(), &files, NOW + 1);
        assert_eq!(r.files_skipped, 2);
        assert_eq!(snapshot(&dir.db()), before);
        assert_eq!(wal("PASSIVE"), 0, "没有变化的采集不应写库（重算和同步都不写）");
    }

    // trace-search「来源已不存在的会话」：内容还在库里，单元也在
    #[test]
    fn units_of_a_deleted_source_stay() {
        let dir = TempDir::new("index_missing");
        let files = stage(&dir, &["sess-orig", "sess-pure"]);
        let root = dir.0.join("projects");
        ingest_root(&dir.db(), &root, NOW);
        let before = unit_keys(&dir.db());
        std::fs::remove_file(&files[1].path).unwrap();
        let r = ingest_root(&dir.db(), &root, NOW + 1);
        assert_eq!(r.files_newly_missing, 1);
        index_is_consistent(&dir.db());
        assert_eq!(unit_keys(&dir.db()), before);
    }

    // trace-store「重建后内容一致」：新库带完整索引，单元集合按自然键相同
    #[test]
    fn rebuild_carries_the_same_index() {
        let dir = TempDir::new("index_rebuild");
        stage(&dir, &["sess-orig", "sess-resume", "sess-fork-c"]);
        let root = dir.0.join("projects");
        ingest_root(&dir.db(), &root, NOW);
        let before = unit_keys(&dir.db());
        assert!(!before.is_empty());
        rebuild(&dir.db(), &root, NOW + 1).unwrap();
        index_is_consistent(&dir.db());
        assert_eq!(unit_keys(&dir.db()), before);
    }

    // 规格 trace-store「续接会话复制了原会话的历史」
    #[test]
    fn resumed_session_copies_are_valid_under_the_original_in_either_order() {
        let d1 = TempDir::new("canon_order1");
        let f1 = stage(&d1, &["sess-orig", "sess-resume"]);
        let r = ingest_files(&d1.db(), &f1, NOW);
        assert_eq!(r.duplicate_identities, 4, "o1、o2 两轮和两个调用");
        let d2 = TempDir::new("canon_order2");
        let mut f2 = stage(&d2, &["sess-orig", "sess-resume"]);
        f2.reverse();
        ingest_files(&d2.db(), &f2, NOW);
        assert_eq!(canonical_set(&d1.db()), canonical_set(&d2.db()));
        index_is_consistent(&d1.db());
        index_is_consistent(&d2.db());
        assert_eq!(unit_keys(&d1.db()), unit_keys(&d2.db()));
        for id in ["u-o1", "u-o2"] {
            assert_eq!(turn_owner(&d1.db(), id), "sess-orig");
        }
        for id in ["call-o1", "call-o2"] {
            assert_eq!(action_owner(&d1.db(), id), "sess-orig");
        }
        assert_eq!(turn_owner(&d1.db(), "u-b1"), "sess-resume");
    }

    // 规格 trace-store「原会话后来才出现」
    #[test]
    fn original_arriving_later_takes_over() {
        let dir = TempDir::new("canon_later");
        // B 先创建：只有“不是复制来的优先”能让 A 胜出（两者同时开始，B 创建得早）
        let files = stage(&dir, &["sess-resume", "sess-orig"]);
        ingest_files(&dir.db(), &files[..1], NOW);
        assert_eq!(turn_owner(&dir.db(), "u-o1"), "sess-resume");
        let conn = Connection::open(dir.db()).unwrap();
        let copy: i64 =
            conn.query_row("SELECT is_copy FROM canonical_turns WHERE record_id = 'u-o1'", [], |r| r.get(0)).unwrap();
        assert_eq!(copy, 1);
        index_is_consistent(&dir.db());
        assert_eq!(unit_owners(&dir.db(), "u-o1"), vec!["sess-resume".to_string()]);
        let unit_before = turn_unit_id(&dir.db(), "u-o1");
        ingest_files(&dir.db(), &files, NOW + 1);
        assert_eq!(turn_owner(&dir.db(), "u-o1"), "sess-orig");
        assert_eq!(action_owner(&dir.db(), "call-o2"), "sess-orig");
        // trace-search「有效份换了」：检索单元跟着有效份换到原会话下
        index_is_consistent(&dir.db());
        assert_eq!(unit_owners(&dir.db(), "u-o1"), vec!["sess-orig".to_string()]);
        // 两份的检索文本相同，单元复用，只是改指到原会话的那份
        assert_eq!(turn_unit_id(&dir.db(), "u-o1"), unit_before);
    }

    // 规格 trace-store「分叉改写了会话标识」
    #[test]
    fn rewritten_fork_that_starts_later_is_not_valid() {
        let dir = TempDir::new("canon_fork_c");
        let files = stage(&dir, &["sess-fork-c", "sess-orig"]);
        ingest_files(&dir.db(), &files, NOW);
        assert_eq!(turn_owner(&dir.db(), "u-o2"), "sess-orig");
        assert_eq!(action_owner(&dir.db(), "call-o2"), "sess-orig");
        assert_eq!(turn_owner(&dir.db(), "u-c1"), "sess-fork-c");
    }

    // 规格 trace-store「分叉与原会话同时开始」
    #[test]
    fn fork_with_the_same_start_loses_on_creation_time() {
        let dir = TempDir::new("canon_fork_e");
        let files = stage(&dir, &["sess-orig", "sess-fork-e"]); // E 后创建
        assert!(files[1].path < files[0].path, "E 的路径排在 A 前面，路径规则会选错");
        ingest_files(&dir.db(), &files, NOW);
        let conn = Connection::open(dir.db()).unwrap();
        let starts: Vec<i64> = conn
            .prepare("SELECT started_at_ms FROM sessions ORDER BY source_session_id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(starts[0], starts[1], "两个会话同时开始");
        let created: i64 = conn.query_row("SELECT COUNT(created_ms) FROM source_files", [], |r| r.get(0)).unwrap();
        assert_eq!(created, 2, "本机能取到创建时间");
        assert_eq!(turn_owner(&dir.db(), "u-o1"), "sess-orig");
        assert_eq!(action_owner(&dir.db(), "call-o1"), "sess-orig");
    }

    // 规格 trace-store「有效的那份消失」
    #[test]
    fn when_the_valid_copy_disappears_another_takes_over() {
        let dir = TempDir::new("canon_vanish");
        let files = stage(&dir, &["sess-orig", "sess-resume"]);
        ingest_files(&dir.db(), &files, NOW);
        assert_eq!(turn_owner(&dir.db(), "u-o1"), "sess-orig");
        // 改写 A：去掉 o1 那一轮的 4 条记录
        let a = std::fs::read_to_string(&files[0].path).unwrap();
        let rest: String = a.split_inclusive('\n').skip(4).collect();
        std::fs::write(&files[0].path, rest).unwrap();
        ingest_files(&dir.db(), &files, NOW + 1);
        assert_eq!(turn_owner(&dir.db(), "u-o1"), "sess-resume");
        assert_eq!(action_owner(&dir.db(), "call-o1"), "sess-resume");
        assert_eq!(turn_owner(&dir.db(), "u-o2"), "sess-orig");
    }

    // 规格 trace-store「文件只含复制来的内容」
    #[test]
    fn pure_copy_file_has_nothing_valid() {
        let dir = TempDir::new("canon_pure");
        let files = stage(&dir, &["sess-pure", "sess-orig"]);
        ingest_files(&dir.db(), &files, NOW);
        let conn = Connection::open(dir.db()).unwrap();
        for view in ["canonical_turns", "canonical_actions"] {
            let n: i64 = conn
                .query_row(
                    &format!(
                        "SELECT COUNT(*) FROM {} x JOIN sessions s ON s.id = x.session_id
                         WHERE s.source_session_id = 'sess-pure'",
                        view
                    ),
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(n, 0, "{}", view);
        }
        for id in ["u-o1", "u-o2", "u-o3"] {
            assert_eq!(turn_owner(&dir.db(), id), "sess-orig");
        }
    }

    // 规格 trace-store「没有记录标识的轮次」
    #[test]
    fn turns_without_record_id_are_always_valid() {
        let dir = TempDir::new("canon_implicit");
        let root = dir.0.join("p");
        std::fs::create_dir_all(&root).unwrap();
        let files: Vec<SessionFile> = ["one", "two"]
            .iter()
            .map(|n| {
                let p = root.join(format!("{}.jsonl", n));
                std::fs::copy(fixture("main/demo-session-0001.jsonl"), &p).unwrap();
                SessionFile { path: p, kind: SessionKind::Main }
            })
            .collect();
        ingest_files(&dir.db(), &files, NOW);
        let conn = Connection::open(dir.db()).unwrap();
        let (total, valid): (i64, i64) = conn
            .query_row(
                "SELECT COUNT(*), SUM(is_canonical) FROM turns WHERE record_id IS NULL",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert!(total >= 2, "两份文件里都有隐式轮次");
        assert_eq!(valid, total);
    }

    // ── 任务 2.2：发现文件与来源已不存在 ──

    fn missing_flag(db: &Path, path: &Path) -> bool {
        Connection::open(db)
            .unwrap()
            .query_row("SELECT missing FROM source_files WHERE path = ?1", [path_str(path)], |r| r.get(0))
            .unwrap()
    }

    // 规格 trace-store「来源文件被删除」「来源文件重新出现」
    #[test]
    fn deleted_source_is_kept_and_marked_then_cleared_when_it_returns() {
        let dir = TempDir::new("missing_cycle");
        let files = copy_fixtures(&dir);
        let root = dir.0.join("projects");
        let r = ingest_root(&dir.db(), &root, NOW);
        assert_eq!((r.error.as_deref(), r.files_total, r.files_processed, r.walk_errors), (None, 2, 2, 0));
        let agent = &files[1].path;
        let saved = std::fs::read(agent).unwrap();
        let turns_before = turn_count(&dir.db(), agent);
        std::fs::remove_file(agent).unwrap();
        let r = ingest_root(&dir.db(), &root, NOW + 1);
        assert_eq!((r.files_total, r.files_skipped, r.files_newly_missing), (1, 1, 1));
        assert!(missing_flag(&dir.db(), agent));
        assert_eq!(turn_count(&dir.db(), agent), turns_before, "内容保留");
        let valid: i64 = Connection::open(dir.db())
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM canonical_turns t JOIN sessions s ON s.id = t.session_id
                 JOIN source_files f ON f.id = s.file_id WHERE f.missing = 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(valid > 0, "不存在的来源照常参与有效份");
        let r = ingest_root(&dir.db(), &root, NOW + 2);
        assert_eq!(r.files_newly_missing, 0, "已标记的不重复计数");
        std::fs::write(agent, saved).unwrap();
        let r = ingest_root(&dir.db(), &root, NOW + 3);
        assert_eq!((r.files_processed, r.files_skipped), (1, 1));
        assert!(!missing_flag(&dir.db(), agent));
    }

    // 规格 trace-store「会话根目录读不了」
    #[test]
    fn unreadable_root_fails_without_marking_anything() {
        let dir = TempDir::new("missing_root");
        copy_fixtures(&dir);
        ingest_root(&dir.db(), &dir.0.join("projects"), NOW);
        let r = ingest_root(&dir.db(), &dir.0.join("no-such-root"), NOW + 1);
        let err = r.error.expect("整次失败");
        assert!(err.contains("会话目录"), "{}", err);
        assert_eq!(r.files_total, 0);
        let marked: i64 = Connection::open(dir.db())
            .unwrap()
            .query_row("SELECT COUNT(*) FROM source_files WHERE missing = 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(marked, 0);
    }

    // D7：遍历出错时不做“不存在”标记
    #[test]
    fn walk_errors_suppress_missing_marks() {
        let dir = TempDir::new("missing_walk");
        let files = copy_fixtures(&dir);
        ingest_files(&dir.db(), &files, NOW);
        let mut conn = schema::open(&dir.db()).unwrap();
        let tx = conn.transaction().unwrap();
        assert_eq!(mark_missing(&tx, &HashSet::new(), 1).unwrap(), 0);
        let n: i64 = tx.query_row("SELECT COUNT(*) FROM source_files WHERE missing = 1", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
        assert_eq!(mark_missing(&tx, &HashSet::new(), 0).unwrap(), 2);
    }

    // ── 任务 2.3：单个文件的失败不影响其他文件 ──

    // 规格 trace-store「一个文件读不了」「一个文件整体无法识别」
    #[test]
    fn one_bad_file_does_not_affect_the_batch() {
        let dir = TempDir::new("batch_mixed");
        let mut files = copy_fixtures(&dir);
        let unreadable = dir.0.join("projects").join("demo").join("locked.jsonl");
        std::fs::create_dir_all(&unreadable).unwrap();
        let unknown = dir.0.join("projects").join("demo").join("unknown.jsonl");
        std::fs::copy(fixture("degraded/unknown-format.jsonl"), &unknown).unwrap();
        files.insert(1, SessionFile { path: unreadable.clone(), kind: SessionKind::Main });
        files.push(SessionFile { path: unknown.clone(), kind: SessionKind::Main });
        let r = ingest_files(&dir.db(), &files, NOW);
        assert_eq!(r.error, None);
        assert_eq!((r.files_total, r.files_processed, r.files_failed), (4, 3, 1));
        // 正常的两个完整入库
        for f in [&files[0], &files[2]] {
            let parsed = parse_session_file(&f.path, &f.kind).unwrap();
            let back = session_by_path(&Connection::open(dir.db()).unwrap(), &path_str(&f.path)).unwrap();
            assert_eq!(back, as_stored(parsed));
        }
        // 读不了的记下原因，没有会话
        let (status, error, _) = file_row(&dir.db(), &unreadable);
        assert_eq!(status, "failed");
        assert!(error.unwrap().contains("无法读取"));
        assert!(session_by_path(&Connection::open(dir.db()).unwrap(), &path_str(&unreadable)).is_none());
        // 无法识别的以仅元信息入库并带原因
        assert_eq!(file_row(&dir.db(), &unknown).0, "metadata_only");
        let back = session_by_path(&Connection::open(dir.db()).unwrap(), &path_str(&unknown)).unwrap();
        match back.status {
            ParseStatus::MetadataOnly { reason } => assert!(!reason.is_empty()),
            ParseStatus::Full => panic!("应为仅元信息"),
        }
    }

    // 能 stat、读不了：Windows 上被别的程序独占打开的文件（D5 说的文件锁）
    #[cfg(windows)]
    #[test]
    fn locked_file_fails_alone_and_is_retried_after_unlock() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = TempDir::new("batch_locked");
        let files = copy_fixtures(&dir);
        let lock = std::fs::OpenOptions::new().read(true).share_mode(0).open(&files[0].path).unwrap();
        let r = ingest_files(&dir.db(), &files, NOW);
        assert_eq!((r.files_processed, r.files_failed), (1, 1));
        let (status, error, size) = file_row(&dir.db(), &files[0].path);
        assert_eq!((status.as_str(), size), ("failed", None));
        assert!(error.unwrap().contains("无法读取文件"));
        drop(lock);
        let r = ingest_files(&dir.db(), &files, NOW + 1);
        assert_eq!((r.files_processed, r.files_failed, r.files_skipped), (1, 0, 1));
    }

    // ── 任务 2.4：入库遮蔽 ──

    /// 运行时拼出的虚构密钥（源码里不出现完整形态）；每个都只出现在测试生成的会话文件里。
    struct Secrets {
        token: String,
        cmd_value: String,
        out_value: String,
        param_value: String,
        env_value: String,
        url_pass: String,
    }

    fn secrets() -> Secrets {
        Secrets {
            token: format!("gh{}_{}{}", "p", "abcdefghijklmnopqrstuvwxyz", "0123"),
            cmd_value: format!("cmd{}{}", "plain", "secret731"),
            out_value: format!("out{}{}", "plain", "secret642"),
            param_value: format!("param{}{}", "plain", "secret553"),
            env_value: format!("env{}{}", "plain", "secret464"),
            url_pass: format!("url{}{}", "plain", "secret375"),
        }
    }

    /// 写一个含虚构密钥的会话文件：标题、用户文本、助手文本、命令参数与输出、MCP 参数、读 .env 与读 .ts。
    fn write_secret_session(path: &Path, s: &Secrets) {
        use serde_json::json;
        let sid = "sess-secret";
        let rec = |uuid: &str, typ: &str, sec: u32, message: serde_json::Value| {
            json!({ "isSidechain": false, "type": typ, "uuid": uuid, "sessionId": sid,
                    "timestamp": format!("2026-03-03T10:00:{:02}.000Z", sec), "message": message })
        };
        let call = |id: &str, name: &str, input: serde_json::Value| {
            json!({ "role": "assistant", "model": "claude-demo-1",
                    "content": [{ "type": "tool_use", "id": id, "name": name, "input": input }] })
        };
        let result = |id: &str, content: String| {
            json!({ "role": "user", "content": [{ "type": "tool_result", "tool_use_id": id, "content": content }] })
        };
        let lines = vec![
            json!({ "type": "custom-title", "customTitle": format!("排查 {}", s.token), "sessionId": sid }),
            rec("u-1", "user", 0, json!({ "role": "user", "content": format!("我的令牌是 {}", s.token) })),
            rec("a-1", "assistant", 1, call("c-bash", "Bash", json!({ "command": format!("export API_TOKEN={} && run", s.cmd_value) }))),
            rec("r-1", "user", 2, result("c-bash", format!("DB_PASSWORD={}\nok", s.out_value))),
            rec("a-2", "assistant", 3, call("c-mcp", "mcp__demo__login", json!({ "user": "demo", "password": s.param_value }))),
            rec("r-2", "user", 4, result("c-mcp", "done".into())),
            rec("a-3", "assistant", 5, call("c-env", "Read", json!({ "file_path": "/work/demo/.env" }))),
            rec("r-3", "user", 6, result("c-env", format!("API_KEY={}\n", s.env_value))),
            rec("a-4", "assistant", 7, call("c-ts", "Read", json!({ "file_path": "/work/demo/a.ts" }))),
            rec("r-4", "user", 8, result("c-ts", "const token = loadToken();\n".into())),
            rec("t-1", "assistant", 9, json!({ "role": "assistant", "model": "claude-demo-1",
                "content": [{ "type": "text", "text": format!("连接串 postgres://u:{}@h:5432/db", s.url_pass) }] })),
        ];
        let body: String = lines.iter().map(|l| format!("{}\n", l)).collect();
        std::fs::write(path, body).unwrap();
    }

    // 规格 trace-store「各处的密钥都被遮蔽」「参数里的敏感键名」
    #[test]
    fn secrets_never_reach_the_database_in_plain_text() {
        let dir = TempDir::new("mask_db");
        let s = secrets();
        let path = dir.0.join("sess-secret.jsonl");
        write_secret_session(&path, &s);
        let r = ingest_files(&dir.db(), &[SessionFile { path: path.clone(), kind: SessionKind::Main }], NOW);
        assert_eq!((r.error.as_deref(), r.files_processed), (None, 1));
        assert!(r.masked > 0);
        let all = [&s.token, &s.cmd_value, &s.out_value, &s.param_value, &s.env_value, &s.url_pass];
        let conn = Connection::open(dir.db()).unwrap();
        // trace-search「搜密钥原文」：检索文本里没有，按引号短语也搜不到。
        // 放在逐列检查之前：库文件字节对 trigram 索引没有证明力（词项按 3 字符切分、前缀压缩），要单独查。
        let units: i64 = conn.query_row("SELECT COUNT(*) FROM search_units", [], |r| r.get(0)).unwrap();
        assert!(units > 0, "这个会话应有检索单元");
        for secret in all {
            assert!(secret.chars().count() >= 3, "密钥都超过 3 个字，能走全文索引");
            let in_body: i64 = conn
                .query_row("SELECT COUNT(*) FROM search_unit_bodies WHERE instr(body, ?1) > 0", [secret], |r| r.get(0))
                .unwrap();
            assert_eq!(in_body, 0, "检索文本里有明文");
            let hits: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM search_fts WHERE search_fts MATCH ?1",
                    [format!("\"{}\"", secret)],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(hits, 0, "按密钥原文能搜到");
        }
        // 每张表的每个 TEXT 列
        let tables: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let mut columns_checked = 0;
        for t in &tables {
            let cols: Vec<String> = conn
                .prepare("SELECT name FROM pragma_table_info(?1) WHERE type = 'TEXT'")
                .unwrap()
                .query_map([t], |r| r.get(0))
                .unwrap()
                .map(Result::unwrap)
                .collect();
            for c in cols {
                columns_checked += 1;
                for secret in all {
                    let n: i64 = conn
                        .query_row(&format!("SELECT COUNT(*) FROM {} WHERE instr({}, ?1) > 0", t, c), [secret], |r| r.get(0))
                        .unwrap();
                    assert_eq!(n, 0, "{}.{} 含有明文", t, c);
                }
            }
        }
        assert!(columns_checked > 20);
        // 库文件和 WAL 的原始字节
        conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).unwrap();
        drop(conn);
        for f in ["trace.db", "trace.db-wal"] {
            if let Ok(bytes) = std::fs::read(dir.0.join(f)) {
                for secret in all {
                    assert!(!bytes.windows(secret.len()).any(|w| w == secret.as_bytes()), "{} 的字节里有明文", f);
                }
            }
        }
        // 参数仍是有效 JSON，敏感键名的值被整个替换
        let conn = Connection::open(dir.db()).unwrap();
        let input: String =
            conn.query_row("SELECT input FROM actions WHERE call_id = 'c-mcp'", [], |r| r.get(0)).unwrap();
        let v: serde_json::Value = serde_json::from_str(&input).unwrap();
        assert_eq!(v["password"], serde_json::json!(crate::security::MASK));
        assert_eq!(v["user"], serde_json::json!("demo"));
        // 读 .ts：与工具页一致，源代码不启用按键名遮蔽
        let ts: String = conn.query_row("SELECT output FROM actions WHERE call_id = 'c-ts'", [], |r| r.get(0)).unwrap();
        assert_eq!(ts, "const token = loadToken();\n");
    }

    // N6 project-access「搜密钥原文」：已授权项目的授权查询，搜密钥原文没有结果，结果和片段里也没有原文
    #[test]
    fn scoped_queries_never_return_secrets() {
        use crate::store::access;
        use crate::store::grants::set_project_access;
        use crate::store::search::{Page, SearchFilter, SearchOrder, MAX_PAGE};
        let dir = TempDir::new("mask_scoped");
        let s = secrets();
        let path = dir.0.join("sess-secret.jsonl");
        write_secret_session(&path, &s);
        let r = ingest_files(&dir.db(), &[SessionFile { path: path.clone(), kind: SessionKind::Main }], NOW);
        assert_eq!((r.error.as_deref(), r.files_processed), (None, 1));
        let mut conn = schema::open(&dir.db()).unwrap();
        // 虚构会话没有项目路径：给它一个，再授权
        conn.execute("UPDATE sessions SET project_path = '/work/demo', project_key = '/work/demo'", []).unwrap();
        // 授权之前什么都查不到（对照在下面）
        let first = Page::first(MAX_PAGE);
        assert!(access::list(&conn, &SearchFilter::default(), SearchOrder::Newest, first).unwrap().hits.is_empty());
        set_project_access(&mut conn, "/work/demo", true, 1).unwrap();
        let everything = access::list(&conn, &SearchFilter::default(), SearchOrder::Oldest, first).unwrap();
        assert!(everything.hits.len() >= 3, "授权之后看得到这个会话的内容（{} 条）", everything.hits.len());
        let json = serde_json::to_string(&everything).unwrap();
        let ok = access::search(&conn, "令牌是", &SearchFilter::default(), SearchOrder::Newest, first).unwrap();
        assert_eq!(ok.hits.len(), 1, "对照：没被遮蔽的词能搜到");
        for secret in [&s.token, &s.cmd_value, &s.out_value, &s.param_value, &s.env_value, &s.url_pass] {
            assert!(!json.contains(secret.as_str()), "列出的结果里有明文");
            let hit = access::search(&conn, secret, &SearchFilter::default(), SearchOrder::Newest, first).unwrap();
            assert!(hit.hits.is_empty(), "按密钥原文能搜到");
            assert!(!serde_json::to_string(&ok).unwrap().contains(secret.as_str()));
        }
    }

    // 1.3 的读回比较在启用遮蔽后仍成立：fixture 里没有会被遮蔽的内容
    #[test]
    fn fixtures_are_unchanged_by_masking() {
        let dir = TempDir::new("mask_fixtures");
        let files = copy_fixtures(&dir);
        let r = ingest_files(&dir.db(), &files, NOW);
        assert_eq!(r.masked, 0);
        for f in &files {
            let parsed = parse_session_file(&f.path, &f.kind).unwrap();
            let back = session_by_path(&Connection::open(dir.db()).unwrap(), &path_str(&f.path)).unwrap();
            assert_eq!(back, as_stored(parsed));
        }
    }

    // ── 任务 2.5：删除并重建 ──

    /// 四张内容表的可比较内容：按来源路径、行号、标识和字段值，不含库内主键和采集时间。
    fn snapshot(db: &Path) -> Vec<String> {
        let conn = Connection::open(db).unwrap();
        let queries = [
            "SELECT 'S', source_path, source_session_id, parent_session_id, project_path, title, started_at_ms,
                    ended_at_ms, models, diagnostics, status_kind, status_reason
             FROM sessions",
            "SELECT 'T', s.source_path, t.idx, t.kind, t.record_id, t.origin_session_id, t.is_copy, t.is_canonical,
                    t.started_at_ms, t.user_text, t.assistant_text, t.image_count, t.source_line
             FROM turns t JOIN sessions s ON s.id = t.session_id",
            "SELECT 'A', s.source_path, t.idx, a.idx, a.call_id, a.kind, a.tool_name, a.input, a.output, a.is_error,
                    a.is_copy, a.is_canonical, a.source_line
             FROM actions a JOIN turns t ON t.id = a.turn_id JOIN sessions s ON s.id = a.session_id",
            "SELECT 'F', s.source_path, a.call_id, f.idx, f.path, f.access
             FROM file_touches f JOIN actions a ON a.id = f.action_id JOIN sessions s ON s.id = a.session_id",
        ];
        let mut out = Vec::new();
        for q in queries {
            let mut stmt = conn.prepare(q).unwrap();
            let n = stmt.column_count();
            let rows = stmt
                .query_map([], |r| {
                    let mut cols = Vec::new();
                    for i in 0..n {
                        let v: rusqlite::types::Value = r.get(i)?;
                        cols.push(format!("{:?}", v));
                    }
                    Ok(cols.join("|"))
                })
                .unwrap();
            out.extend(rows.map(Result::unwrap));
        }
        out.sort();
        out
    }

    fn leftovers(dir: &TempDir) -> Vec<String> {
        std::fs::read_dir(&dir.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains(".rebuild") || n.contains(".bak"))
            .collect()
    }

    // 规格 trace-store「重建后内容一致」
    #[test]
    fn rebuild_reproduces_the_same_content() {
        let dir = TempDir::new("rebuild_same");
        copy_fixtures(&dir);
        let root = dir.0.join("projects");
        ingest_root(&dir.db(), &root, NOW);
        let before = snapshot(&dir.db());
        assert!(before.len() > 20);
        let r = rebuild(&dir.db(), &root, NOW + 1).unwrap();
        assert_eq!((r.error, r.files_processed), (None, 2));
        assert_eq!(snapshot(&dir.db()), before);
        assert!(leftovers(&dir).is_empty(), "{:?}", leftovers(&dir));
        // 重建后的库照常可用
        let again = ingest_root(&dir.db(), &root, NOW + 2);
        assert_eq!((again.files_processed, again.files_skipped), (0, 2));
    }

    // ---- N6：重建带过授权 ----

    /// 采集夹具后，给库里的项目授权，再加一条没有会话的授权。返回（项目路径，授权记录）。
    fn ingest_and_grant(dir: &TempDir) -> (std::path::PathBuf, Vec<String>) {
        use crate::store::grants::set_project_access;
        copy_fixtures(dir);
        let root = dir.0.join("projects");
        assert_eq!(ingest_root(&dir.db(), &root, NOW).error, None);
        let mut conn = schema::open(&dir.db()).unwrap();
        let projects: Vec<String> = conn
            .prepare("SELECT DISTINCT project_path FROM sessions WHERE project_path IS NOT NULL ORDER BY 1")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert!(!projects.is_empty(), "夹具里应有带项目路径的会话");
        for p in &projects {
            set_project_access(&mut conn, p, true, 111).unwrap();
        }
        // 没有会话的授权：来源已清理的项目
        conn.execute("INSERT INTO project_access (project_key, project_path, granted_at_ms) VALUES ('/p/orphan', '/p/orphan', 222)", []).unwrap();
        let mut all = projects;
        all.push("/p/orphan".to_string());
        (root, all)
    }

    fn grant_rows(db: &Path) -> Vec<(String, i64)> {
        let conn = Connection::open(db).unwrap();
        let mut stmt = conn.prepare("SELECT project_path, granted_at_ms FROM project_access ORDER BY 1").unwrap();
        let rows: Vec<(String, i64)> =
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect();
        rows
    }

    fn no_lock() -> Mutex<()> {
        Mutex::new(())
    }

    // trace-store「重建保留授权」：已授权的仍已授权，授权时间不变；来源已清理的项目的授权也保留
    #[test]
    fn rebuild_keeps_grants_including_projects_without_sessions() {
        let dir = TempDir::new("rebuild_grants");
        let (root, paths) = ingest_and_grant(&dir);
        let before = grant_rows(&dir.db());
        assert_eq!(before.len(), paths.len());
        rebuild(&dir.db(), &root, NOW + 1).unwrap();
        assert_eq!(grant_rows(&dir.db()), before);
        assert!(leftovers(&dir).is_empty(), "{:?}", leftovers(&dir));
    }

    // 对照：没有授权的重建之后仍然没有（重建不会凭空授权）
    #[test]
    fn rebuild_does_not_invent_grants() {
        let dir = TempDir::new("rebuild_no_grants");
        copy_fixtures(&dir);
        let root = dir.0.join("projects");
        ingest_root(&dir.db(), &root, NOW);
        rebuild(&dir.db(), &root, NOW + 1).unwrap();
        assert!(grant_rows(&dir.db()).is_empty());
    }

    // trace-store「授权带不过去」：原库里的授权读不出来，整次重建失败，原库不变
    #[test]
    fn rebuild_fails_and_keeps_the_old_database_when_grants_cannot_be_read() {
        let dir = TempDir::new("rebuild_grants_unreadable");
        let (root, _) = ingest_and_grant(&dir);
        {
            let conn = Connection::open(dir.db()).unwrap();
            conn.execute_batch("DROP TABLE project_access; CREATE VIEW project_access AS SELECT * FROM no_such_table;").unwrap();
        }
        let before = snapshot(&dir.db());
        let err = rebuild(&dir.db(), &root, NOW + 1).unwrap_err();
        assert!(err.to_string().contains("授权"), "{}", err);
        assert_eq!(snapshot(&dir.db()), before);
        let conn = Connection::open(dir.db()).unwrap();
        let kind: String = conn.query_row("SELECT type FROM sqlite_master WHERE name = 'project_access'", [], |r| r.get(0)).unwrap();
        assert_eq!(kind, "view", "原库没有被换掉");
        assert!(leftovers(&dir).is_empty(), "{:?}", leftovers(&dir));
    }

    // 授权写不进新库（原库的表没有约束、里面有空串）：整次失败，原库和它的授权不变
    #[test]
    fn rebuild_fails_and_keeps_the_old_database_when_grants_cannot_be_written() {
        let dir = TempDir::new("rebuild_grants_unwritable");
        let (root, _) = ingest_and_grant(&dir);
        {
            let conn = Connection::open(dir.db()).unwrap();
            conn.execute_batch(
                "DROP TABLE project_access;
                 CREATE TABLE project_access (project_path TEXT, granted_at_ms INTEGER);
                 INSERT INTO project_access VALUES ('/p/a', 1);
                 INSERT INTO project_access VALUES ('', 2);",
            )
            .unwrap();
        }
        let before = (snapshot(&dir.db()), grant_rows(&dir.db()));
        assert!(rebuild(&dir.db(), &root, NOW + 1).is_err());
        assert_eq!((snapshot(&dir.db()), grant_rows(&dir.db())), before);
        assert!(leftovers(&dir).is_empty(), "{:?}", leftovers(&dir));
    }

    // 「重建期间被撤销的授权」：读授权之后、换库之前，原库里撤销了一个；新库里也没有它，其余保留；
    // 同一时间原库里新增的授权不会被带过去（只减不增）
    #[test]
    fn grants_revoked_or_added_during_rebuild_are_reconciled_after_the_swap() {
        let dir = TempDir::new("rebuild_reconcile");
        let (root, paths) = ingest_and_grant(&dir);
        let revoked = paths[0].clone();
        let db = dir.db();
        let hook = |step: RebuildStep| {
            if step == RebuildStep::GrantsRead {
                let conn = Connection::open(&db).unwrap();
                conn.execute("DELETE FROM project_access WHERE project_path = ?1", [&revoked]).unwrap();
                conn.execute("INSERT INTO project_access (project_key, project_path, granted_at_ms) VALUES ('/p/added-late', '/p/added-late', 9)", []).unwrap();
            }
        };
        rebuild_inner(&dir.db(), &root, NOW + 1, &no_lock(), &hook).unwrap();
        let after: Vec<String> = grant_rows(&dir.db()).into_iter().map(|(p, _)| p).collect();
        let mut expected: Vec<String> = paths.iter().filter(|p| **p != revoked).cloned().collect();
        expected.sort();
        assert_eq!(after, expected);
        assert!(leftovers(&dir).is_empty(), "{:?}", leftovers(&dir));
    }

    // 审查 F1：新库换入之后、对账之前进程被中断。之后任何一次采集（或重建、命令）先补做对账，被撤销的授权不会复活
    #[test]
    fn a_crash_between_the_swap_and_the_reconcile_is_repaired_on_the_next_open() {
        let dir = TempDir::new("rebuild_crash_after_swap");
        let (root, paths) = ingest_and_grant(&dir);
        let revoked = paths[0].clone();
        let db = dir.db();
        let hook = |step: RebuildStep| match step {
            RebuildStep::GrantsRead => {
                Connection::open(&db).unwrap().execute("DELETE FROM project_access WHERE project_path = ?1", [&revoked]).unwrap();
            }
            RebuildStep::Swapped => panic!("模拟进程在换库之后被结束"),
        };
        let crashed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = rebuild_inner(&dir.db(), &root, NOW + 1, &no_lock(), &hook);
        }));
        assert!(crashed.is_err());
        // 崩溃后的状态：新库里还有已被撤销的授权，旧库留在备份里
        assert!(grant_rows(&dir.db()).iter().any(|(p, _)| *p == revoked));
        assert!(dir.0.join("trace.db.bak").exists());
        // 之后第一次采集就补做对账
        let r = ingest_root(&dir.db(), &root, NOW + 2);
        assert_eq!(r.error, None);
        assert!(!grant_rows(&dir.db()).iter().any(|(p, _)| *p == revoked), "已撤销的授权不应复活");
        assert_eq!(grant_rows(&dir.db()).len(), paths.len() - 1);
        assert!(leftovers(&dir).is_empty(), "{:?}", leftovers(&dir));
    }

    // 审查 F2：重建在两次改名之间被中断（库只剩备份）。恢复之后授权仍在，不会被建出的空库顶掉
    #[test]
    fn recovery_restores_the_backup_with_its_grants_instead_of_creating_an_empty_database() {
        let dir = TempDir::new("recover_backup");
        let (_root, paths) = ingest_and_grant(&dir);
        for suffix in ["", "-wal", "-shm"] {
            let from = dir.0.join(format!("trace.db{}", suffix));
            if from.exists() {
                std::fs::rename(&from, dir.0.join(format!("trace.db.bak{}", suffix))).unwrap();
            }
        }
        assert!(!dir.db().exists());
        recover_swap(&dir.db()).unwrap();
        assert_eq!(grant_rows(&dir.db()).len(), paths.len());
        assert!(leftovers(&dir).is_empty(), "{:?}", leftovers(&dir));
    }

    // 「对账读不出备份」：新库的授权全部清空（偏向关闭），重建仍然成功
    #[test]
    fn unreadable_backup_clears_all_grants_but_the_rebuild_succeeds() {
        let dir = TempDir::new("rebuild_bak_unreadable");
        let (root, _) = ingest_and_grant(&dir);
        let bak = dir.0.join("trace.db.bak");
        let hook = |step: RebuildStep| {
            if step == RebuildStep::Swapped {
                assert!(bak.exists(), "换库之后原库只剩备份");
                std::fs::write(&bak, b"this is not a database file at all, just text").unwrap();
            }
        };
        rebuild_inner(&dir.db(), &root, NOW + 1, &no_lock(), &hook).unwrap();
        assert!(grant_rows(&dir.db()).is_empty());
        assert!(leftovers(&dir).is_empty(), "{:?}", leftovers(&dir));
        assert_eq!(Connection::open(dir.db()).unwrap().pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0)).unwrap(), 4);
    }

    // 原库是第 2 版（没有授权表）：重建成功，没有授权，新库是第 4 版
    #[test]
    fn rebuild_from_a_v2_database_succeeds_without_grants() {
        let dir = TempDir::new("rebuild_from_v2");
        copy_fixtures(&dir);
        let root = dir.0.join("projects");
        ingest_root(&dir.db(), &root, NOW);
        {
            let c = Connection::open(dir.db()).unwrap();
            c.execute_batch(schema::DOWNGRADE_V4_TO_V3).unwrap();
            c.execute_batch(schema::DOWNGRADE_V3_TO_V2).unwrap();
        }
        rebuild(&dir.db(), &root, NOW + 1).unwrap();
        let conn = Connection::open(dir.db()).unwrap();
        assert_eq!(conn.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0)).unwrap(), 4);
        assert!(grant_rows(&dir.db()).is_empty());
    }

    // 重建在读授权、换库、对账的整段持有换库锁，结束后放开；锁被别处占着时重建等待
    #[test]
    fn rebuild_holds_the_swap_lock_from_reading_grants_to_reconciling() {
        let dir = TempDir::new("rebuild_lock");
        let (root, paths) = ingest_and_grant(&dir);
        let lock = Mutex::new(());
        let seen = std::cell::RefCell::new(Vec::new());
        let hook = |step: RebuildStep| seen.borrow_mut().push((step, lock.try_lock().is_err()));
        rebuild_inner(&dir.db(), &root, NOW + 1, &lock, &hook).unwrap();
        assert_eq!(*seen.borrow(), vec![(RebuildStep::GrantsRead, true), (RebuildStep::Swapped, true)], "两个节点上锁都被重建持有");
        assert!(lock.try_lock().is_ok(), "重建结束后锁已放开");
        assert_eq!(grant_rows(&dir.db()).len(), paths.len());
        // 锁被别处占着：重建在读授权之前等待，放锁后才继续
        let lock = std::sync::Arc::new(Mutex::new(()));
        let held = lock.lock().unwrap();
        let (db, l2, root2) = (dir.db(), lock.clone(), root.clone());
        let started = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let s2 = started.clone();
        let t = std::thread::spawn(move || {
            let hook = |step: RebuildStep| {
                if step == RebuildStep::GrantsRead {
                    s2.store(true, std::sync::atomic::Ordering::SeqCst);
                }
            };
            rebuild_inner(&db, &root2, NOW + 2, &l2, &hook).map(|_| ())
        });
        std::thread::sleep(std::time::Duration::from_millis(1500));
        assert!(!started.load(std::sync::atomic::Ordering::SeqCst), "锁被占着，重建不应读授权");
        drop(held);
        t.join().unwrap().unwrap();
        assert!(started.load(std::sync::atomic::Ordering::SeqCst));
    }

    // 规格 trace-store「重建失败」
    #[test]
    fn failed_rebuild_keeps_the_old_database() {
        let dir = TempDir::new("rebuild_fail");
        copy_fixtures(&dir);
        ingest_root(&dir.db(), &dir.0.join("projects"), NOW);
        let before = snapshot(&dir.db());
        let err = rebuild(&dir.db(), &dir.0.join("no-such-root"), NOW + 1).unwrap_err();
        assert!(err.to_string().contains("会话目录"), "{}", err);
        assert_eq!(snapshot(&dir.db()), before);
        assert!(leftovers(&dir).is_empty(), "{:?}", leftovers(&dir));
    }

    // 规格 trace-store「来源已清理的历史」
    #[test]
    fn rebuild_drops_sessions_whose_source_is_gone() {
        let dir = TempDir::new("rebuild_gone");
        let files = copy_fixtures(&dir);
        let root = dir.0.join("projects");
        ingest_root(&dir.db(), &root, NOW);
        std::fs::remove_file(&files[1].path).unwrap();
        ingest_root(&dir.db(), &root, NOW + 1);
        assert!(missing_flag(&dir.db(), &files[1].path));
        rebuild(&dir.db(), &root, NOW + 2).unwrap();
        let conn = Connection::open(dir.db()).unwrap();
        assert!(session_by_path(&conn, &path_str(&files[1].path)).is_none());
        assert!(session_by_path(&conn, &path_str(&files[0].path)).is_some());
    }

    // D12：库的版本比应用新时拒绝重建，库不变
    #[test]
    fn rebuild_refuses_a_newer_database() {
        let dir = TempDir::new("rebuild_newer");
        copy_fixtures(&dir);
        ingest_root(&dir.db(), &dir.0.join("projects"), NOW);
        let newer = schema::DB_VERSION + 1;
        Connection::open(dir.db()).unwrap().pragma_update(None, "user_version", newer).unwrap();
        match rebuild(&dir.db(), &dir.0.join("projects"), NOW + 1) {
            Err(StoreError::NewerVersion { found, .. }) if found == newer => {}
            other => panic!("应拒绝: {:?}", other.map(|_| ())),
        }
        let v: i64 = Connection::open(dir.db()).unwrap().pragma_query_value(None, "user_version", |r| r.get(0)).unwrap();
        assert_eq!(v, newer);
        assert!(leftovers(&dir).is_empty());
    }

    // D12：别的程序开着库时换不下来，原来的库保留（Windows 上打开的文件不能改名）
    #[cfg(windows)]
    #[test]
    fn rebuild_while_database_is_open_keeps_it() {
        let dir = TempDir::new("rebuild_open");
        copy_fixtures(&dir);
        let root = dir.0.join("projects");
        ingest_root(&dir.db(), &root, NOW);
        let before = snapshot(&dir.db());
        let holder = Connection::open(dir.db()).unwrap();
        let _: i64 = holder.query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get(0)).unwrap();
        let err = rebuild(&dir.db(), &root, NOW + 1).unwrap_err();
        assert!(err.to_string().contains("无法换下"), "{}", err);
        drop(holder);
        assert_eq!(snapshot(&dir.db()), before);
        assert!(leftovers(&dir).is_empty(), "{:?}", leftovers(&dir));
    }

    // 还没有库时重建等于第一次采集
    #[test]
    fn rebuild_without_an_existing_database() {
        let dir = TempDir::new("rebuild_fresh");
        copy_fixtures(&dir);
        let r = rebuild(&dir.db(), &dir.0.join("projects"), NOW).unwrap();
        assert_eq!(r.files_processed, 2);
        assert!(dir.db().exists());
        assert!(leftovers(&dir).is_empty());
    }

    // ── 阶段 5 审查 ──

    // 审查 1：重建时有文件读不了，不算“完整采集”，原来的库不换
    #[cfg(windows)]
    #[test]
    fn rebuild_with_an_unreadable_file_keeps_the_old_database() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = TempDir::new("rebuild_locked");
        let files = copy_fixtures(&dir);
        let root = dir.0.join("projects");
        ingest_root(&dir.db(), &root, NOW);
        let before = snapshot(&dir.db());
        let lock = std::fs::OpenOptions::new().read(true).share_mode(0).open(&files[0].path).unwrap();
        let err = rebuild(&dir.db(), &root, NOW + 1).unwrap_err();
        drop(lock);
        assert!(err.to_string().contains("1 个文件读不了"), "{}", err);
        assert_eq!(snapshot(&dir.db()), before);
        assert!(leftovers(&dir).is_empty(), "{:?}", leftovers(&dir));
    }

    // 审查 2：采集中途库写入出错，已提交的文件之间仍然只有一份有效
    #[test]
    fn database_error_midway_still_leaves_one_valid_copy() {
        let dir = TempDir::new("midway_error");
        let files = stage(&dir, &["sess-orig", "sess-resume", "sess-pure"]);
        schema::open(&dir.db())
            .unwrap()
            .execute_batch(
                "CREATE TRIGGER fail_pure BEFORE INSERT ON sessions WHEN NEW.source_session_id = 'sess-pure'
                 BEGIN SELECT RAISE(ABORT, 'injected'); END;",
            )
            .unwrap();
        let r = ingest_files(&dir.db(), &files, NOW);
        assert!(r.error.unwrap().contains("injected"));
        assert_eq!(r.files_processed, 2);
        for id in ["u-o1", "u-o2"] {
            assert_eq!(turn_owner(&dir.db(), id), "sess-orig");
        }
        canonical_counts_are_consistent(&dir.db());
        index_is_consistent(&dir.db());
        assert!(count(&Connection::open(dir.db()).unwrap(), "search_units") > 0);
    }

    /// 模拟换库时被中断：原来的库只剩在 `.bak` 里。
    fn interrupt_swap(db: &Path) {
        for suffix in ["", "-wal", "-shm"] {
            let from = with_suffix(db, suffix);
            if from.exists() {
                std::fs::rename(&from, with_suffix(&with_suffix(db, ".bak"), suffix)).unwrap();
            }
        }
    }

    // 审查 3：换库中断后，下一次采集先把 .bak 恢复回来，来源已清理的历史还在
    #[test]
    fn interrupted_swap_is_restored_before_ingest() {
        let dir = TempDir::new("swap_restore");
        let files = copy_fixtures(&dir);
        let root = dir.0.join("projects");
        ingest_root(&dir.db(), &root, NOW);
        interrupt_swap(&dir.db());
        std::fs::remove_file(&files[1].path).unwrap();
        let r = ingest_root(&dir.db(), &root, NOW + 1);
        assert_eq!((r.error, r.files_newly_missing), (None, 1));
        let conn = Connection::open(dir.db()).unwrap();
        assert!(session_by_path(&conn, &path_str(&files[1].path)).is_some());
        assert!(leftovers(&dir).is_empty(), "{:?}", leftovers(&dir));
    }

    // 审查 3：重建开始时也先恢复，不把 .bak 当作过期文件删掉
    #[test]
    fn interrupted_swap_is_restored_before_rebuild() {
        let dir = TempDir::new("swap_restore_rebuild");
        copy_fixtures(&dir);
        let root = dir.0.join("projects");
        ingest_root(&dir.db(), &root, NOW);
        let newer = schema::DB_VERSION + 1;
        Connection::open(dir.db()).unwrap().pragma_update(None, "user_version", newer).unwrap();
        interrupt_swap(&dir.db());
        // 恢复回来的是版本更新的库，所以重建会被拒绝，说明它确实被恢复了
        assert!(matches!(rebuild(&dir.db(), &root, NOW + 1), Err(StoreError::NewerVersion { found, .. }) if found == newer));
        assert!(dir.db().exists());
        assert!(leftovers(&dir).is_empty(), "{:?}", leftovers(&dir));
    }

    // 审查 4：重算只改值有变化的行；没有变化时一行都不写
    #[test]
    fn recompute_without_changes_writes_no_rows() {
        let dir = TempDir::new("recompute_quiet");
        let files = stage(&dir, &["sess-orig", "sess-resume", "sess-fork-c", "sess-pure"]);
        ingest_files(&dir.db(), &files, NOW);
        let before = canonical_set(&dir.db());
        let mut conn = Connection::open(dir.db()).unwrap();
        conn.execute_batch(
            "CREATE TEMP TABLE hits (n INTEGER);
             CREATE TEMP TRIGGER hit_turns AFTER UPDATE OF is_canonical ON turns BEGIN INSERT INTO hits VALUES (1); END;
             CREATE TEMP TRIGGER hit_actions AFTER UPDATE OF is_canonical ON actions BEGIN INSERT INTO hits VALUES (1); END;",
        )
        .unwrap();
        let tx = conn.transaction().unwrap();
        recompute_canonical(&tx).unwrap();
        tx.commit().unwrap();
        let hits: i64 = conn.query_row("SELECT COUNT(*) FROM hits", [], |r| r.get(0)).unwrap();
        assert_eq!(hits, 0);
        drop(conn);
        assert_eq!(canonical_set(&dir.db()), before);
    }

    // ── 任务 4.1：端到端 ──

    /// 有效份视图的行数，应当等于不同身份的个数加上没有身份的隐式轮次数。
    fn canonical_counts_are_consistent(db: &Path) -> (i64, i64) {
        let conn = Connection::open(db).unwrap();
        let q = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
        let turns = q("SELECT COUNT(*) FROM canonical_turns");
        let actions = q("SELECT COUNT(*) FROM canonical_actions");
        let expected_turns = q("SELECT COUNT(DISTINCT source || char(0) || record_id) FROM turns WHERE record_id IS NOT NULL")
            + q("SELECT COUNT(*) FROM turns WHERE record_id IS NULL");
        let expected_actions = q("SELECT COUNT(DISTINCT source || char(0) || call_id) FROM actions");
        assert_eq!((turns, actions), (expected_turns, expected_actions));
        (turns, actions)
    }

    #[test]
    fn end_to_end_ingest_repeat_delete_and_rebuild() {
        let dir = TempDir::new("e2e");
        // 整个 claude_code fixture 目录当作会话根目录：main/、degraded/、store/ 是三个项目目录
        let root = dir.0.join("projects");
        let source = fixture("");
        for entry in walkdir::WalkDir::new(&source).into_iter().map(Result::unwrap) {
            let target = root.join(entry.path().strip_prefix(&source).unwrap());
            if entry.file_type().is_dir() {
                std::fs::create_dir_all(&target).unwrap();
            } else {
                std::fs::copy(entry.path(), &target).unwrap();
            }
        }

        // 第一次：1 个主会话 + 3 个子 agent + 2 个降级 + 5 个跨文件场景
        let r1 = ingest_root(&dir.db(), &root, NOW);
        assert_eq!(r1.error, None);
        assert_eq!((r1.files_total, r1.files_processed, r1.files_failed, r1.walk_errors), (11, 11, 0, 0));
        assert!(r1.duplicate_identities > 0);
        let c1 = canonical_counts_are_consistent(&dir.db());

        // 第二次：全部跳过，有效份不变
        let r2 = ingest_root(&dir.db(), &root, NOW + 1);
        assert_eq!((r2.files_processed, r2.files_skipped, r2.duplicate_identities), (0, 11, r1.duplicate_identities));
        assert_eq!(canonical_counts_are_consistent(&dir.db()), c1);

        // 删除原会话：内容保留、标记不存在，有效份不变
        let orig = root.join("store").join("sess-orig.jsonl");
        std::fs::remove_file(&orig).unwrap();
        let r3 = ingest_root(&dir.db(), &root, NOW + 2);
        assert_eq!((r3.files_total, r3.files_newly_missing), (10, 1));
        assert_eq!(canonical_counts_are_consistent(&dir.db()), c1);
        assert_eq!(turn_owner(&dir.db(), "u-o3"), "sess-orig");

        // 重建：原会话的历史只剩复制来的几份，有效的那份换到别的会话下
        let r4 = rebuild(&dir.db(), &root, NOW + 3).unwrap();
        assert_eq!((r4.files_total, r4.files_processed), (10, 10));
        assert!(session_by_path(&Connection::open(dir.db()).unwrap(), &path_str(&orig)).is_none());
        canonical_counts_are_consistent(&dir.db());
        assert_eq!(turn_owner(&dir.db(), "u-o3"), "sess-pure");
        assert_eq!(turn_owner(&dir.db(), "u-o1"), "sess-fork-e", "不是复制来的那份优先");
        assert_eq!(turn_owner(&dir.db(), "u-o2"), "sess-fork-c");
        assert!(leftovers(&dir).is_empty());
    }

    // ── 任务 3.4：真实数据冒烟运行 ──

    /// 冒烟运行（design.md D11，proposal 验收第 12 条）：把本机的 Claude Code 会话目录采集进临时库，连续两次。
    ///
    /// 这是“测试不读用户真实数据”这条项目规则的例外，经用户在 N2 阶段 1 同意，限制与 N3 的冒烟测试相同：
    /// 默认跳过（`#[ignore]`，并且要设 `CODETRAIL_SMOKE=1`）；只打印汇总数字，
    /// 不打印路径、内容或任何 `Debug` 输出；CI 里不运行；临时库跑完即删。
    ///
    /// 运行：`CODETRAIL_SMOKE=1 cargo test smoke_ingest_real_sessions -- --ignored --nocapture`
    #[test]
    #[ignore = "读取本机真实会话目录，需要 CODETRAIL_SMOKE=1"]
    fn smoke_ingest_real_sessions() {
        if std::env::var("CODETRAIL_SMOKE").as_deref() != Ok("1") {
            return;
        }
        let Some(root) = crate::store::claude_projects_root() else {
            println!("smoke: 找不到用户主目录");
            return;
        };
        let dir = TempDir::new("smoke");
        let db = dir.db();
        let stat = |p: &str| {
            std::fs::metadata(p).ok().filter(|m| m.is_file()).map(|m| (m.len() as i64, mtime_ms(&m)))
        };

        let t = std::time::Instant::now();
        let first = ingest_root(&db, &root, NOW);
        let first_secs = t.elapsed().as_secs_f64();
        assert_eq!(first.error, None, "第一次采集整次失败");

        // 第一次记下的指纹，以及每个文件的行数
        let conn = Connection::open(&db).unwrap();
        let rows_per_file = |conn: &Connection| -> std::collections::HashMap<String, (i64, i64, Option<i64>)> {
            conn.prepare(
                "SELECT f.path,
                        (SELECT COUNT(*) FROM turns t JOIN sessions s ON s.id = t.session_id WHERE s.file_id = f.id),
                        (SELECT COUNT(*) FROM actions a JOIN sessions s ON s.id = a.session_id WHERE s.file_id = f.id),
                        f.last_ingested_at_ms
                 FROM source_files f",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?))))
            .unwrap()
            .map(Result::unwrap)
            .collect()
        };
        let fingerprints: Vec<(String, Option<i64>, Option<i64>)> = conn
            .prepare("SELECT path, size, mtime_ms FROM source_files")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let before_rows = rows_per_file(&conn);
        drop(conn);
        let before_stat: std::collections::HashMap<String, Option<(i64, i64)>> =
            fingerprints.iter().map(|(p, _, _)| (p.clone(), stat(p))).collect();

        let t = std::time::Instant::now();
        let second = ingest_root(&db, &root, NOW + 1);
        let second_secs = t.elapsed().as_secs_f64();
        assert_eq!(second.error, None, "第二次采集整次失败");

        // 两次之间没有变化的文件：第一次的指纹、第二次开始前、第二次结束后，三者一致
        let conn = Connection::open(&db).unwrap();
        let after_rows = rows_per_file(&conn);
        let (mut unchanged, mut unchanged_reprocessed, mut unchanged_row_delta) = (0u32, 0u32, 0i64);
        for (path, size, mtime) in &fingerprints {
            let (Some(size), Some(mtime)) = (size, mtime) else { continue };
            let fp = Some((*size, *mtime));
            if before_stat.get(path).copied().flatten() != fp || stat(path) != fp {
                continue;
            }
            unchanged += 1;
            let (bt, ba, bl) = before_rows[path];
            let (at, aa, al) = after_rows[path];
            unchanged_reprocessed += u32::from(al != bl);
            unchanged_row_delta += (at - bt) + (aa - ba);
        }

        let count = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
        let sessions = count("SELECT COUNT(*) FROM sessions");
        let turns = count("SELECT COUNT(*) FROM turns");
        let actions = count("SELECT COUNT(*) FROM actions");
        let touches = count("SELECT COUNT(*) FROM file_touches");
        let turn_copies = count("SELECT COUNT(*) FROM turns WHERE is_copy = 1");
        let turn_valid = count("SELECT COUNT(*) FROM turns WHERE is_canonical = 1");
        let action_copies = count("SELECT COUNT(*) FROM actions WHERE is_copy = 1");
        let action_valid = count("SELECT COUNT(*) FROM actions WHERE is_canonical = 1");
        let copy_but_valid = count("SELECT COUNT(*) FROM turns WHERE is_copy = 1 AND is_canonical = 1");
        let metadata_only = count("SELECT COUNT(*) FROM source_files WHERE status = 'metadata_only'");
        conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).unwrap();
        drop(conn);
        let size = |f: &str| std::fs::metadata(dir.0.join(f)).map(|m| m.len()).unwrap_or(0);
        let mib = |b: u64| b as f64 / (1024.0 * 1024.0);

        println!("smoke-store: 第一次 {:.1} 秒：文件 {}，处理 {}，失败 {}，遍历出错 {}，写入轮次 {}、动作 {}，遮蔽 {} 处",
            first_secs, first.files_total, first.files_processed, first.files_failed, first.walk_errors,
            first.turns_written, first.actions_written, first.masked);
        println!("smoke-store: 第二次 {:.1} 秒：文件 {}，处理 {}，跳过 {}，失败 {}",
            second_secs, second.files_total, second.files_processed, second.files_skipped, second.files_failed);
        println!("smoke-store: 两次之间没有变化的文件 {}，其中被重新处理 {}，新增行 {}",
            unchanged, unchanged_reprocessed, unchanged_row_delta);
        println!("smoke-store: 会话 {}（仅元信息 {}），轮次 {}（复制 {}、有效 {}、复制且有效 {}），动作 {}（复制 {}、有效 {}），文件触达 {}",
            sessions, metadata_only, turns, turn_copies, turn_valid, copy_but_valid, actions, action_copies, action_valid, touches);
        println!("smoke-store: 跨文件重复的身份 {}", second.duplicate_identities);
        println!("smoke-store: 库文件 {:.1} MiB，-wal {:.1} MiB（checkpoint 之后）", mib(size("trace.db")), mib(size("trace.db-wal")));

        assert_eq!((first.files_failed, second.files_failed), (0, 0));
        assert_eq!(unchanged_reprocessed, 0);
        assert_eq!(unchanged_row_delta, 0);
    }

    #[test]
    fn is_copy_rule() {
        assert!(!is_copy(None, "a"));
        assert!(!is_copy(Some("a"), "a"));
        assert!(is_copy(Some("b"), "a"));
    }
}

#[cfg(test)]
mod canonical_write_tests {
    use super::*;
    use crate::store::test_util::TempDir;
    use crate::trace::claude_code::{SessionFile, SessionKind};

    const NOW: i64 = 1_800_000_000_000;

    /// 复制 `sess-orig.jsonl`，把所有 `cwd` 和一处文件路径换成另一种写法（虚构）。
    fn respelled(dir: &TempDir, name: &str, cwd_json: &str, file_json: &str) -> SessionFile {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_code/store/sess-orig.jsonl");
        let text = std::fs::read_to_string(src).unwrap();
        let text = text.replace("\"cwd\":\"/work/demo\"", &format!("\"cwd\":\"{cwd_json}\""));
        let text = text.replace("\"file_path\":\"/work/demo/o1.txt\"", &format!("\"file_path\":\"{file_json}\""));
        let path = dir.0.join(name);
        std::fs::write(&path, text).unwrap();
        SessionFile { path, kind: SessionKind::Main }
    }

    #[test]
    fn two_spellings_of_a_project_are_stored_with_one_key() {
        let dir = TempDir::new("canon_write");
        // JSON 里的反斜杠要转义：文本里写 `C:\\Work\\Demo`
        let a = respelled(&dir, "a.jsonl", "C:\\\\Work\\\\Demo", "C:\\\\Work\\\\Demo\\\\o1.txt");
        let b = respelled(&dir, "b.jsonl", "c:/work/demo", "c:/work/demo/o1.txt");
        let db = dir.db();
        let report = ingest_files(&db, &[a, b], NOW);
        assert_eq!((report.error.as_deref(), report.files_failed), (None, 0), "{report:?}");

        let conn = Connection::open(&db).unwrap();
        let mut stmt = conn.prepare("SELECT project_path, project_key FROM sessions ORDER BY project_path").unwrap();
        let rows: Vec<(String, String)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            rows,
            vec![
                ("C:/Work/Demo".to_string(), "c:/work/demo".to_string()),
                ("C:/work/demo".to_string(), "c:/work/demo".to_string()),
            ],
            "显示路径是各自的规范形式，键相同"
        );
    }

    #[test]
    fn two_spellings_of_a_touched_file_get_the_same_path_key() {
        let dir = TempDir::new("canon_write_touch");
        let a = respelled(&dir, "a.jsonl", "C:\\\\Work\\\\Demo", "C:\\\\Work\\\\Demo\\\\o1.txt");
        let b = respelled(&dir, "b.jsonl", "c:/work/demo", "c:/work/demo/o1.txt");
        let db = dir.db();
        ingest_files(&db, &[a, b], NOW);

        let conn = Connection::open(&db).unwrap();
        let mut stmt = conn.prepare("SELECT path, path_key FROM file_touches WHERE path LIKE '%o1.txt' ORDER BY path").unwrap();
        let rows: Vec<(String, Option<String>)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert!(rows.len() >= 2, "两个会话各自触达了 o1.txt: {rows:?}");
        for (path, key) in &rows {
            assert_eq!(key.as_deref(), Some("c:/work/demo/o1.txt"), "{path}");
        }
        let paths: std::collections::BTreeSet<&str> = rows.iter().map(|(p, _)| p.as_str()).collect();
        assert!(paths.contains("C:/Work/Demo/o1.txt") && paths.contains("C:/work/demo/o1.txt"), "{paths:?}");
    }
}

#[cfg(test)]
mod key_rebuild_tests {
    use super::*;
    use crate::store::grants::set_project_access;
    use crate::store::test_util::TempDir;

    const NOW: i64 = 1_800_000_000_000;

    /// 把 `sess-orig.jsonl` 的 cwd 与一处文件路径换成另一种写法（虚构数据）。
    fn write_spelled(root: &Path, name: &str, cwd: &str, file: &str) {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_code/store/sess-orig.jsonl");
        let text = std::fs::read_to_string(src).unwrap();
        let text = text.replace("\"cwd\":\"/work/demo\"", &format!("\"cwd\":\"{cwd}\""));
        let text = text.replace("\"file_path\":\"/work/demo/o1.txt\"", &format!("\"file_path\":\"{file}\""));
        let dir = root.join("demo");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), text).unwrap();
    }

    /// 两种写法的同一项目加一个别的项目；授权只给前者。
    fn setup(dir: &TempDir) -> std::path::PathBuf {
        let root = dir.0.join("projects");
        write_spelled(&root, "a.jsonl", "C:\\\\Work\\\\Demo", "C:\\\\Work\\\\Demo\\\\o1.txt");
        write_spelled(&root, "b.jsonl", "c:/work/demo", "c:/work/demo/o1.txt");
        write_spelled(&root, "p.jsonl", "/p/other", "/p/other/o1.txt");
        assert_eq!(ingest_root(&dir.db(), &root, NOW).error, None);
        let mut conn = schema::open(&dir.db()).unwrap();
        set_project_access(&mut conn, "C:/Work/Demo", true, 1).unwrap();
        root
    }

    fn grant_keys(db: &Path) -> Vec<String> {
        let conn = Connection::open(db).unwrap();
        let mut stmt = conn.prepare("SELECT project_key FROM project_access ORDER BY 1").unwrap();
        stmt.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    }

    // 重建前后已授权的键集合相同（不论会话用哪种写法）
    #[test]
    fn authorized_keys_are_identical_before_and_after_a_rebuild() {
        let dir = TempDir::new("keys_rebuild");
        let root = setup(&dir);
        let before = grant_keys(&dir.db());
        assert_eq!(before, vec!["c:/work/demo".to_string()]);
        rebuild(&dir.db(), &root, NOW + 1).unwrap();
        assert_eq!(grant_keys(&dir.db()), before);
    }

    // 源文件换了写法，显示路径变了、键没变：授权保留，并且经新写法仍然已授权
    #[test]
    fn a_changed_display_spelling_does_not_drop_the_grant() {
        let dir = TempDir::new("keys_display");
        let root = setup(&dir);
        write_spelled(&root, "a.jsonl", "c:/work/demo", "c:/work/demo/o1.txt");
        rebuild(&dir.db(), &root, NOW + 1).unwrap();
        assert_eq!(grant_keys(&dir.db()), vec!["c:/work/demo".to_string()]);
        let conn = Connection::open(dir.db()).unwrap();
        assert!(crate::store::access::is_project_allowed(&conn, "C:\\Work\\Demo").unwrap());
    }

    // 重建保留手动指定，键按新规则重算（设计 D4）
    #[test]
    fn rebuild_keeps_manual_assignments_with_recomputed_keys() {
        let dir = TempDir::new("assign_rebuild");
        let root = setup(&dir);
        let (source, sid, spath) = {
            let conn = schema::open(&dir.db()).unwrap();
            conn.query_row(
                "SELECT source, source_session_id, source_path FROM sessions WHERE source_path LIKE '%a.jsonl'",
                [],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)),
            )
            .unwrap()
        };
        crate::store::assign::assign_session_project(&Connection::open(dir.db()).unwrap(), &source, &sid, &spath, "C:\\Target", 7).unwrap();
        rebuild(&dir.db(), &root, NOW + 1).unwrap();
        let conn = Connection::open(dir.db()).unwrap();
        let (key, shown): (String, String) = conn
            .query_row("SELECT project_key, project_path FROM session_projects WHERE source_session_id = ?1", [&sid], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!((key.as_str(), shown.as_str()), ("c:/target", "C:/Target"), "指定保留，键按新规则算");
        let n: i64 = conn.query_row("SELECT COUNT(*) FROM session_project_assignments", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
    }

    // 安全审查 N5：换库被中断留下的备份，只能在拿到换库锁之后才恢复；锁被占着时重建等待，库文件仍不在
    #[test]
    fn recovery_waits_for_the_swap_lock() {
        let dir = TempDir::new("keys_recover_lock");
        let root = setup(&dir);
        let db = dir.db();
        std::fs::rename(&db, with_suffix(&db, ".bak")).unwrap();
        let lock = std::sync::Arc::new(Mutex::new(()));
        let held = lock.lock().unwrap();
        let (db2, l2, r2) = (db.clone(), lock.clone(), root.clone());
        let t = std::thread::spawn(move || rebuild_with_lock(&db2, &r2, NOW + 1, &l2).map(|_| ()));
        std::thread::sleep(std::time::Duration::from_millis(800));
        assert!(!db.exists(), "锁被占着时不应恢复备份");
        drop(held);
        t.join().unwrap().unwrap();
        assert_eq!(grant_keys(&db), vec!["c:/work/demo".to_string()]);
    }

    // 第 3 版的库（授权按显示路径，没有键列）重建：授权按迁移的同一规则得到键，不丢失
    #[test]
    fn rebuild_from_a_v3_database_keeps_grants_by_key() {
        let dir = TempDir::new("keys_from_v3");
        let root = setup(&dir);
        Connection::open(dir.db()).unwrap().execute_batch(schema::DOWNGRADE_V4_TO_V3).unwrap();
        rebuild(&dir.db(), &root, NOW + 1).unwrap();
        assert_eq!(grant_keys(&dir.db()), vec!["c:/work/demo".to_string()]);
        let conn = Connection::open(dir.db()).unwrap();
        assert_eq!(conn.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0)).unwrap(), 4);
    }

    // 对账只比键：备份里同一个键、显示路径不同，新库里的授权保留；备份里没有这个键，新库里的删除
    #[test]
    fn reconciliation_compares_keys_not_display_paths() {
        let dir = TempDir::new("keys_reconcile");
        let db = dir.0.join("new.db");
        let bak = dir.0.join("old.db");
        for (path, key, shown) in [(&db, "c:/work/demo", "C:/Work/Demo"), (&bak, "c:/work/demo", "c:/work/demo")] {
            let conn = schema::open(path).unwrap();
            conn.execute("INSERT INTO project_access (project_key, project_path, granted_at_ms) VALUES (?1, ?2, 1)", rusqlite::params![key, shown]).unwrap();
        }
        reconcile_grants(&db, &bak).unwrap();
        assert_eq!(grant_keys(&db), vec!["c:/work/demo".to_string()], "同一个键，显示路径不同，仍保留");

        let gone = dir.0.join("gone.db");
        {
            let conn = schema::open(&gone).unwrap();
            conn.execute("INSERT INTO project_access (project_key, project_path, granted_at_ms) VALUES ('/p/gone', '/p/gone', 1)", []).unwrap();
        }
        reconcile_grants(&db, &gone).unwrap();
        assert!(grant_keys(&db).is_empty(), "备份里没有的键，新库里删除");
    }
}
