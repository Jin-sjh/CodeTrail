//! 本地 Trace 库：把解析器的输出存进应用本地数据目录下的 SQLite 库（N2）。
//!
//! 这里的函数只接受路径参数，不依赖 Tauri；应用在 `main.rs` 里取目录后调用。

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

pub mod access;
pub mod assign;
pub mod grants;
pub mod ingest;
pub mod mask;
pub mod path;
pub mod schema;
pub mod search;
pub(crate) mod search_index;

/// 应用的 identifier，必须与 `tauri.conf.json` 一致（有测试核对）。
/// 不经过 Tauri 的程序（N7）用它算出库的位置。
#[allow(dead_code)] // N7 使用；应用里经 Tauri 的 app_local_data_dir 取目录
pub const IDENTIFIER: &str = "com.codetrail.app";
/// 库文件名。
pub const DB_FILE_NAME: &str = "trace.db";
/// 入库遮蔽规则的版本（D9）。规则改变时加一，现存的来源文件会全部重新采集。
pub const MASK_VERSION: u32 = 1;

/// 采集是怎么触发的（D10）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IngestTrigger {
    /// 应用启动时的后台采集。
    Startup,
    /// 设置页的“立即采集”。
    #[default]
    Manual,
    /// 设置页的“删除并重建库”。
    Rebuild,
}

/// 一次采集的结果（D10）。返回给前端，字段与 `src/types.ts` 的 `IngestReport` 对应。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IngestReport {
    pub trigger: IngestTrigger,
    pub started_at_ms: i64,
    pub finished_at_ms: i64,
    /// 本次涉及的来源文件数。
    pub files_total: u32,
    /// 重新解析并写入的文件数。
    pub files_processed: u32,
    /// 没有变化而跳过的文件数。
    pub files_skipped: u32,
    /// 读取失败的文件数。
    pub files_failed: u32,
    /// 这次新标记为“来源已不存在”的文件数（D7）。
    pub files_newly_missing: u32,
    /// 列文件时遍历出错的次数；大于 0 时这次不做“不存在”标记（D7）。
    pub walk_errors: u32,
    pub turns_written: u32,
    pub actions_written: u32,
    /// 采集后库里有不止一份的身份数（轮次按记录标识、动作按调用标识，D6）。
    pub duplicate_identities: u32,
    /// 入库前遮蔽的处数（D9）。
    pub masked: u32,
    /// 整次采集失败时的原因（打不开库、库的版本更新、会话根目录读不了）。
    pub error: Option<String>,
}

/// 采集状态（D10）：同一时间只运行一次采集，并记下最近一次的结果。由 Tauri 管理，
/// 但不依赖 Tauri，并发行为直接单测。最近一次结果只在内存里。
#[derive(Default, Clone)]
pub struct IngestState {
    inner: Arc<StateInner>,
}

#[derive(Default)]
struct StateInner {
    running: AtomicBool,
    last: Mutex<Option<IngestReport>>,
    /// 重建从读授权到换库、对账结束的这一段，以及管理授权的命令打开库的时候持有（N6 design D5）。
    /// 普通采集不取这把锁，所以采集进行时可以设置授权。
    swap: Mutex<()>,
}

/// 已有采集在进行。
#[derive(Debug, PartialEq, Eq)]
pub struct Busy;

impl fmt::Display for Busy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "采集正在进行，请稍后再试")
    }
}

/// 占用“正在采集”标记的守卫。被丢弃时复位标记，包括采集过程中 panic 的情况。
/// 持有 `Arc`，可以移进后台线程。
pub struct IngestGuard {
    inner: Arc<StateInner>,
}

/// 返回给前端的采集状态，字段与 `src/types.ts` 的 `IngestStatus` 对应。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IngestStatus {
    pub running: bool,
    pub last: Option<IngestReport>,
}

impl IngestState {
    /// 原子地占用标记；已有采集在进行时返回 `Busy`。
    pub fn try_begin(&self) -> Result<IngestGuard, Busy> {
        self.inner
            .running
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| IngestGuard { inner: self.inner.clone() })
            .map_err(|_| Busy)
    }

    /// 换库锁：管理授权的命令打开库之前先取它，避开重建换库的空档。
    pub fn swap_lock(&self) -> &Mutex<()> {
        &self.inner.swap
    }

    pub fn status(&self) -> IngestStatus {
        IngestStatus { running: self.inner.running.load(Ordering::Acquire), last: self.inner.last_report() }
    }
}

impl StateInner {
    fn last_report(&self) -> Option<IngestReport> {
        // 采集线程 panic 时锁会中毒；里面的值仍然可用
        self.last.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl IngestGuard {
    /// 记下这次的结果并释放标记。
    pub fn finish(self, report: IngestReport) {
        *self.inner.last.lock().unwrap_or_else(|e| e.into_inner()) = Some(report);
    }
}

impl Drop for IngestGuard {
    fn drop(&mut self) {
        self.inner.running.store(false, Ordering::Release);
    }
}

/// Claude Code 的会话根目录 `~/.claude/projects`；取不到用户目录时为空。
pub fn claude_projects_root() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".claude").join("projects"))
}

/// 应用里的一次采集（启动、立即采集、重建共用）：在调用方已占用的守卫下运行，
/// 结束时记下结果并释放标记。会阻塞，调用方放在阻塞线程里。
pub fn run_ingest(guard: IngestGuard, db_path: &Path, root: Option<&Path>, trigger: IngestTrigger) -> IngestReport {
    let started = now_ms();
    let mut report = match root {
        None => IngestReport {
            started_at_ms: started,
            finished_at_ms: started,
            error: Some("找不到用户目录，无法定位 Claude Code 的会话目录".into()),
            ..Default::default()
        },
        Some(root) => match trigger {
            IngestTrigger::Rebuild => ingest::rebuild_with_lock(db_path, root, started, &guard.inner.swap).unwrap_or_else(|e| IngestReport {
                started_at_ms: started,
                finished_at_ms: now_ms(),
                error: Some(e.to_string()),
                ..Default::default()
            }),
            _ => ingest::ingest_root(db_path, root, started),
        },
    };
    report.trigger = trigger;
    guard.finish(report.clone());
    report
}

/// 当前时间（UTC 毫秒）。
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 不经过 Tauri 时库所在的目录：`<本地数据目录>/<identifier>`，与 Tauri 的 `app_local_data_dir()` 相同。
#[allow(dead_code)] // N7 使用
pub fn default_db_dir() -> Option<PathBuf> {
    dirs::data_local_dir().map(|d| d.join(IDENTIFIER))
}

/// 库操作的错误。`Display` 是面向用户的中文文案。
#[derive(Debug)]
pub enum StoreError {
    /// 库的 `user_version` 比应用支持的高。
    NewerVersion { found: i64, supported: i64 },
    /// 把旧版本的库升级到当前版本时失败；升级在一个事务里，库没有改动。
    MigrationFailed(String),
    /// 查询不合法（为空、太长）；文案直接给用户看。
    InvalidQuery(String),
    /// 项目没有授权给 MCP 查询（含库里根本没有这个项目：两种情况给同一个错误，不让调用方借此探测项目是否存在）。
    NotAuthorized,
    /// 项目路径为空，不能授权。
    InvalidProject,
    /// 库里没有这个项目（没有会话，也没有授权记录），不能授权。
    UnknownProject,
    /// 只读打开时库文件不存在（N7）。
    NoDatabase,
    /// 库旁有重建换库留下的备份：新库的授权可能还没对账，只有桌面应用能恢复，只读打开一律拒绝（N7）。
    RebuildPending,
    /// 文件存在但不是本应用的库（`user_version` 为 0，如空文件）（N7）。
    NotATraceDatabase,
    /// 只读打开时库的表结构版本与应用的不一致；只读打开不迁移、不降级（N7）。
    UnsupportedVersion { found: i64, supported: i64 },
    /// 会话标识在已授权的会话里不唯一，要补来源文件路径（N7）。
    AmbiguousSession,
    Sqlite(rusqlite::Error),
    Io(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::NewerVersion { found, supported } => write!(
                f,
                "库的版本比应用新（库是第 {} 版，应用只支持到第 {} 版），请升级应用",
                found, supported
            ),
            StoreError::MigrationFailed(e) => write!(f, "库升级失败，原来的库没有改动: {}", e),
            StoreError::InvalidQuery(e) => write!(f, "{}", e),
            StoreError::NotAuthorized => write!(f, "这个项目没有授权给 MCP 查询"),
            StoreError::InvalidProject => write!(f, "项目路径不能为空"),
            StoreError::UnknownProject => write!(f, "库里没有这个项目，无法设置授权"),
            StoreError::NoDatabase => write!(f, "还没有本地库，请先打开 CodeTrail 完成一次采集"),
            StoreError::RebuildPending => write!(f, "库正在重建，或上次重建被中断，请打开 CodeTrail 完成后再试"),
            StoreError::NotATraceDatabase => write!(f, "这个文件不是 CodeTrail 的本地库"),
            StoreError::UnsupportedVersion { found, supported } => write!(
                f,
                "库的版本（第 {} 版）与当前程序（第 {} 版）不一致，请先升级并打开 CodeTrail",
                found, supported
            ),
            StoreError::AmbiguousSession => write!(f, "这个会话标识对应不止一个会话，请同时给出来源文件路径"),
            StoreError::Sqlite(e) => write!(f, "库操作失败: {}", e),
            StoreError::Io(e) => write!(f, "文件操作失败: {}", e),
        }
    }
}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        StoreError::Sqlite(e)
    }
}

#[cfg(test)]
pub(crate) mod test_util {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};
    use super::path;

    /// 临时目录下的唯一子目录，测试结束由 `Drop` 删除。
    pub struct TempDir(pub PathBuf);

    impl TempDir {
        pub fn new(name: &str) -> Self {
            static N: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "codetrail_store_{}_{}_{}",
                name,
                std::process::id(),
                N.fetch_add(1, Ordering::SeqCst)
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
        pub fn db(&self) -> PathBuf {
            self.0.join(super::DB_FILE_NAME)
        }
    }

    /// 往库里直接写一个只有项目路径和时间的会话（测试用，不走采集）。`n` 区分不同会话的文件。
    pub fn add_session_row(conn: &rusqlite::Connection, n: i64, project: Option<&str>, started: Option<i64>, ended: Option<i64>) {
        conn.execute(
            "INSERT INTO source_files (source, path, status, missing) VALUES ('claude_code', ?1, 'ok', 0)",
            [format!("/src/{}.jsonl", n)],
        )
        .unwrap();
        let file_id = conn.last_insert_rowid();
        // 与写入时的规则一致：项目路径存规范形式，键同时写入（N5 设计 D8）
        let canon = project.and_then(path::canonical);
        conn.execute(
            "INSERT INTO sessions (file_id, source, source_session_id, project_path, project_key, started_at_ms, ended_at_ms,
                                   models, observed_session_ids, diagnostics, status_kind, schema_version, source_path)
             VALUES (?1, 'claude_code', ?2, ?3, ?4, ?5, ?6, '[]', '[]', '[]', 'ok', 1, ?7)",
            rusqlite::params![
                file_id,
                format!("s{}", n),
                canon.as_ref().map(|c| c.display.as_str()),
                canon.as_ref().map(|c| c.key.as_str()),
                started,
                ended,
                format!("/src/{}.jsonl", n)
            ],
        )
        .unwrap();
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 规格 trace-store「采集进行中再次触发」
    #[test]
    fn second_begin_while_running_is_busy() {
        let state = IngestState::default();
        let guard = state.try_begin().unwrap();
        assert!(state.status().running);
        assert_eq!(state.try_begin().err(), Some(Busy));
        drop(guard);
        assert!(!state.status().running);
        assert!(state.try_begin().is_ok());
    }

    // 规格 trace-store「采集中途意外中止之后」
    #[test]
    fn panic_while_running_releases_the_flag() {
        let state = IngestState::default();
        let guard = state.try_begin().unwrap();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _g = guard;
            panic!("模拟采集中途出错");
        }));
        assert!(result.is_err());
        assert!(!state.status().running);
        assert!(state.try_begin().is_ok());
    }

    // 规格 trace-store「查询采集状态」
    #[test]
    fn finish_records_the_last_report() {
        let state = IngestState::default();
        assert_eq!(state.status(), IngestStatus { running: false, last: None });
        let report = IngestReport {
            trigger: IngestTrigger::Startup,
            started_at_ms: 1,
            finished_at_ms: 2,
            files_total: 3,
            files_processed: 1,
            files_skipped: 2,
            masked: 4,
            ..Default::default()
        };
        state.try_begin().unwrap().finish(report.clone());
        assert_eq!(state.status(), IngestStatus { running: false, last: Some(report) });
    }

    // 守卫能移进另一个线程（启动时的后台采集）
    #[test]
    fn guard_moves_into_a_background_thread() {
        let state = IngestState::default();
        let guard = state.try_begin().unwrap();
        std::thread::spawn(move || guard.finish(IngestReport::default())).join().unwrap();
        let s = state.status();
        assert!(!s.running && s.last.is_some());
    }

    #[test]
    fn report_serializes_with_snake_case_fields() {
        let v = serde_json::to_value(IngestReport { trigger: IngestTrigger::Rebuild, ..Default::default() }).unwrap();
        assert_eq!(v["trigger"], "rebuild");
        assert!(v.get("files_newly_missing").is_some() && v.get("duplicate_identities").is_some());
    }

    #[test]
    fn run_ingest_records_the_report_and_releases_the_flag() {
        let dir = test_util::TempDir::new("run_ingest");
        let state = IngestState::default();
        let missing_root = dir.0.join("no-such-root");
        let r = run_ingest(state.try_begin().unwrap(), &dir.db(), Some(&missing_root), IngestTrigger::Rebuild);
        assert_eq!(r.trigger, IngestTrigger::Rebuild);
        assert!(r.error.as_deref().unwrap().contains("会话目录"));
        let s = state.status();
        assert!(!s.running);
        assert_eq!(s.last, Some(r));
        let r = run_ingest(state.try_begin().unwrap(), &dir.db(), None, IngestTrigger::Startup);
        assert_eq!((r.trigger, r.error.is_some()), (IngestTrigger::Startup, true));
    }

    #[test]
    fn identifier_matches_tauri_conf() {
        let conf = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tauri.conf.json")).unwrap();
        let v: serde_json::Value = serde_json::from_str(&conf).unwrap();
        assert_eq!(v["identifier"].as_str(), Some(IDENTIFIER));
    }

    #[test]
    fn default_db_dir_ends_with_identifier() {
        if let Some(d) = default_db_dir() {
            assert!(d.ends_with(IDENTIFIER));
        }
    }
}
