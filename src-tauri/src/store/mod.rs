//! 本地 Trace 库：把解析器的输出存进应用本地数据目录下的 SQLite 库（N2）。
//!
//! 这里的函数只接受路径参数，不依赖 Tauri；应用在 `main.rs` 里取目录后调用。

use std::fmt;

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub mod ingest;
pub mod mask;
pub mod schema;

/// 应用的 identifier，必须与 `tauri.conf.json` 一致（有测试核对）。
/// 不经过 Tauri 的程序（N7）用它算出库的位置。
pub const IDENTIFIER: &str = "com.codetrail.app";
/// 库文件名。
pub const DB_FILE_NAME: &str = "trace.db";
/// 入库遮蔽规则的版本（D9）。规则改变时加一，现存的来源文件会全部重新采集。
pub const MASK_VERSION: u32 = 1;

/// 一次采集的结果（D10）。返回给前端，字段与 `src/types.ts` 的 `IngestReport` 对应。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IngestReport {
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

/// 当前时间（UTC 毫秒）。
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 不经过 Tauri 时库所在的目录：`<本地数据目录>/<identifier>`，与 Tauri 的 `app_local_data_dir()` 相同。
pub fn default_db_dir() -> Option<PathBuf> {
    dirs::data_local_dir().map(|d| d.join(IDENTIFIER))
}

/// 库操作的错误。`Display` 是面向用户的中文文案。
#[derive(Debug)]
pub enum StoreError {
    /// 库的 `user_version` 比应用支持的高。
    NewerVersion { found: i64, supported: i64 },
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

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
