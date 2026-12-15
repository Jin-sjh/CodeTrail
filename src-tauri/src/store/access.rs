//! 给 MCP（N7）用的只读入口（N6 design D3、D4）。
//!
//! 这个模块只有读：没有改授权、没有“列出全部项目”，那些在 `grants`，只给 Tauri 命令和重建用。
//! N7 读库只能走这里；`store::search` 里不带授权的查询对 `store` 以外不可见。

// N7 接入之前只有测试调用
#![cfg_attr(not(test), allow(dead_code))]

use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::types::Value;
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;

// 授权层的查询参数和结果类型：MCP 只从这里拿，不直接引用 `search` 模块（那里有不带授权的查询）
pub use super::search::{Page, SearchFilter, SearchHit, SearchOrder, SearchPage, UnitKinds};
use super::path::canonical;
use super::search::{list_in, search_in, Scope, AUTHORIZED_ONLY, MAX_PAGE};
use super::schema::DB_VERSION;
use super::StoreError;

/// 已授权项目的一行。字段是 N7 返回给 agent 的内容，不含授权状态以外的管理信息。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AuthorizedProject {
    pub project_path: String,
    pub session_count: i64,
    pub last_active_ms: Option<i64>,
}

/// 这个项目路径是否已授权。先规范化，再按键比较（N5 设计 D6）：同一项目的任一写法结果相同；
/// 空串、无法规范化、库里没有的项目都是 false。
pub fn is_project_allowed(conn: &Connection, project_path: &str) -> Result<bool, StoreError> {
    let Some(c) = canonical(project_path) else {
        return Ok(false);
    };
    Ok(conn.query_row("SELECT EXISTS(SELECT 1 FROM project_access WHERE project_key = ?1)", [c.key], |r| r.get(0))?)
}

/// 只列已授权的项目（含没有会话的），不含任何未授权项目，也不透露它们的数量。
pub fn list_authorized_projects(conn: &Connection) -> Result<Vec<AuthorizedProject>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT a.project_path, coalesce(s.cnt, 0), s.last_ms
           FROM project_access a
           LEFT JOIN (SELECT sp.project_key, COUNT(*) AS cnt, MAX(coalesce(x.ended_at_ms, x.started_at_ms)) AS last_ms
                        FROM session_projects sp JOIN sessions x ON x.id = sp.session_id
                       WHERE sp.project_key IS NOT NULL GROUP BY sp.project_key) s ON s.project_key = a.project_key
          WHERE a.project_key <> ''
          ORDER BY s.last_ms IS NULL, s.last_ms DESC, a.project_path",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(AuthorizedProject { project_path: r.get(0)?, session_count: r.get(1)?, last_active_ms: r.get(2)? })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// 只读打开库（N7 design D5）：不建库、不迁移、不恢复被中断的重建。
///
/// 1. 库旁有 `.bak`：新库已换入但授权还没对账（或换库被中断），只有桌面应用的 `recover_swap` 能恢复，
///    这里一律拒绝（`RebuildPending`）。`.rebuild` 是重建进行中的临时库，原库仍完整，不影响读取。
/// 2. 库文件不存在、或打开时文件消失（`SQLITE_CANTOPEN`）：`NoDatabase`，不创建文件。
/// 3. 只读标志加 `query_only`；`user_version` 为 0（空文件）是 `NotATraceDatabase`，与当前版本不一致是
///    `UnsupportedVersion`（旧版本的库没有授权保护，不当作“全部未授权”去查）。
///
/// 每次工具调用打开一个，用完即丢：撤销授权只对连接指向的文件成立，重建会换文件。
pub fn open_readonly(path: &Path) -> Result<Connection, StoreError> {
    if sibling(path, ".bak").exists() {
        return Err(StoreError::RebuildPending);
    }
    // 不是普通文件（不存在、是目录）一律按“没有库”处理：Unix 上只读打开一个目录会成功，到查询时才报 IO 错误，
    // Windows 上则在打开时就是 CANTOPEN；这里统一，不依赖各平台的表现
    if !path.is_file() {
        return Err(StoreError::NoDatabase);
    }
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(open_error)?;
    conn.pragma_update(None, "query_only", true).map_err(open_error)?;
    conn.busy_timeout(Duration::from_millis(5000)).map_err(open_error)?;
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(open_error)?;
    if version == 0 {
        return Err(StoreError::NotATraceDatabase);
    }
    if version != DB_VERSION {
        return Err(StoreError::UnsupportedVersion { found: version, supported: DB_VERSION });
    }
    Ok(conn)
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

fn open_error(e: rusqlite::Error) -> StoreError {
    match &e {
        rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::CannotOpen => StoreError::NoDatabase,
        rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::NotADatabase => StoreError::NotATraceDatabase,
        _ => StoreError::Sqlite(e),
    }
}

/// 一条文件触达：某个动作触达了查询的文件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileTouch {
    pub source: String,
    pub session_id: String,
    pub project_path: Option<String>,
    pub source_path: String,
    pub source_line: Option<i64>,
    pub turn_index: i64,
    pub action_index: i64,
    pub tool_name: String,
    /// `read` 或 `write`；同一个动作对同一路径既读又写时取 `write`
    pub access: String,
    /// 动作是否出错；来源没有记录时为空
    pub is_error: Option<bool>,
    pub time_ms: Option<i64>,
}

/// 一页文件触达；`next_offset` 为空表示没有下一页。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileHistoryPage {
    pub touches: Vec<FileTouch>,
    pub next_offset: Option<u32>,
}

/// 读取会话时每个字段的长度上限（字符数）；超过上限的部分在 SQL 里就被截掉，不读进内存。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadCaps {
    /// 用户文本、助手文本、动作的输入和输出
    pub field_chars: usize,
    /// 标题、工具名、文件路径
    pub short_chars: usize,
    /// 每个轮次最多返回几个动作
    pub max_actions: usize,
}

/// 截断后的文本：`text` 至多 `上限 + 1` 个字符（多出的一个字符让调用方知道被截过），`chars` 是原文的字符数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Capped {
    pub text: String,
    pub chars: usize,
}

/// 会话元数据：白名单字段。不含 `parent_session_id`、`observed_session_ids`、`diagnostics`、`git_branch`、`models`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionMeta {
    pub source: String,
    pub session_id: String,
    pub project_path: Option<String>,
    pub title: Option<Capped>,
    pub started_at_ms: Option<i64>,
    pub ended_at_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ActionRead {
    pub action_index: i64,
    pub tool_name: Capped,
    pub input: Capped,
    pub output: Option<Capped>,
    pub files: Vec<Capped>,
    pub is_error: Option<bool>,
    pub time_ms: Option<i64>,
}

/// 一个有效轮次。没有 `origin_session_id`：它可能是别的（未授权）会话的标识。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TurnRead {
    pub turn_index: i64,
    pub source_line: Option<i64>,
    pub time_ms: Option<i64>,
    pub user_text: Option<Capped>,
    pub assistant_text: Option<Capped>,
    pub actions: Vec<ActionRead>,
    /// 超出 `max_actions` 被省略的动作数
    pub actions_omitted: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SessionRead {
    pub session: SessionMeta,
    /// 找到的会话所在的来源文件；翻页时带上它，会话标识重复也不会变成歧义
    pub source_path: String,
    pub turns: Vec<TurnRead>,
    /// 下一页从哪个轮次序号开始；空表示读完了
    pub next_turn: Option<i64>,
}

/// 读取一个会话的内容（N7 design D6）：返回有效的轮次和动作，按轮次序号分页。
///
/// 在同一个读事务里先在已授权的会话里按 `(source, session_id[, source_path])` 找会话：
/// 0 个（会话不存在、没有项目路径、项目未授权都一样）→ `NotAuthorized`；多于 1 个且没给 `source_path` →
/// `AmbiguousSession`（只在已授权的会话里数，所以不会泄露未授权会话的存在）。
/// 字段长度在 SQL 里截断（`ReadCaps`），不把整个字段读进内存；`from_turn` 是起始轮次序号，
/// 复制来的轮次（有效份在别的会话）不出现，序号可能跳号。
pub fn read_session(
    conn: &Connection,
    source: &str,
    session_id: &str,
    source_path: Option<&str>,
    from_turn: i64,
    limit_turns: u32,
    caps: ReadCaps,
) -> Result<SessionRead, StoreError> {
    let tx = conn.unchecked_transaction()?;
    let sql = format!(
        "SELECT s.id, s.source, s.source_session_id, (SELECT sp.project_path FROM session_projects sp WHERE sp.session_id = s.id), substr(s.title, 1, ?3), length(s.title),
                s.started_at_ms, s.ended_at_ms, s.source_path
           FROM sessions s
          WHERE s.source = ?1 AND s.source_session_id = ?2 AND (?4 IS NULL OR s.source_path = ?4)
            AND {authorized}
          ORDER BY s.source_path
          LIMIT 2",
        authorized = AUTHORIZED_ONLY
    );
    let short = caps.short_chars as i64 + 1;
    let mut found: Vec<(i64, SessionMeta, String)> = tx
        .prepare(&sql)?
        .query_map(rusqlite::params![source, session_id, short, source_path], |r| {
            let title = match r.get::<_, Option<String>>(4)? {
                Some(text) => Some(Capped { text, chars: r.get::<_, i64>(5)? as usize }),
                None => None,
            };
            Ok((
                r.get(0)?,
                SessionMeta {
                    source: r.get(1)?,
                    session_id: r.get(2)?,
                    project_path: r.get(3)?,
                    title,
                    started_at_ms: r.get(6)?,
                    ended_at_ms: r.get(7)?,
                },
                r.get(8)?,
            ))
        })?
        .collect::<Result<_, _>>()?;
    let (row_id, session, path) = match found.len() {
        0 => return Err(StoreError::NotAuthorized),
        1 => found.remove(0),
        _ => return Err(StoreError::AmbiguousSession),
    };
    let (turns, next_turn) = read_turns(&tx, row_id, from_turn, limit_turns, caps)?;
    Ok(SessionRead { session, source_path: path, turns, next_turn })
}

/// 读一个会话的有效轮次和动作；SQL 自带授权条件，不依赖调用方先检查过会话（测试直接调用它）。
pub(in crate::store) fn read_turns(
    conn: &Connection,
    session_row: i64,
    from_turn: i64,
    limit_turns: u32,
    caps: ReadCaps,
) -> Result<(Vec<TurnRead>, Option<i64>), StoreError> {
    let limit = limit_turns.clamp(1, MAX_PAGE);
    let field = caps.field_chars as i64 + 1;
    let short = caps.short_chars as i64 + 1;
    let capped = |text: Option<String>, chars: Option<i64>| text.map(|text| Capped { text, chars: chars.unwrap_or(0) as usize });
    let sql = format!(
        "SELECT t.id, t.idx, t.source_line, t.started_at_ms,
                substr(t.user_text, 1, ?3), length(t.user_text), substr(t.assistant_text, 1, ?3), length(t.assistant_text)
           FROM turns t JOIN sessions s ON s.id = t.session_id
          WHERE t.session_id = ?1 AND t.is_canonical = 1 AND t.idx >= ?2 AND {authorized}
          ORDER BY t.idx
          LIMIT ?4",
        authorized = AUTHORIZED_ONLY
    );
    let mut rows: Vec<(i64, TurnRead)> = conn
        .prepare(&sql)?
        .query_map(rusqlite::params![session_row, from_turn, field, i64::from(limit) + 1], |r| {
            Ok((
                r.get(0)?,
                TurnRead {
                    turn_index: r.get(1)?,
                    source_line: r.get(2)?,
                    time_ms: r.get(3)?,
                    user_text: capped(r.get(4)?, r.get(5)?),
                    assistant_text: capped(r.get(6)?, r.get(7)?),
                    actions: Vec::new(),
                    actions_omitted: 0,
                },
            ))
        })?
        .collect::<Result<_, _>>()?;
    let next_turn = if rows.len() > limit as usize { rows.pop().map(|(_, t)| t.turn_index) } else { None };

    let mut count = conn.prepare("SELECT COUNT(*) FROM actions WHERE turn_id = ?1 AND is_canonical = 1")?;
    let mut list = conn.prepare(
        "SELECT a.id, a.idx, substr(a.tool_name, 1, ?2), length(a.tool_name), substr(a.input, 1, ?3), length(a.input),
                substr(a.output, 1, ?3), length(a.output), a.is_error, coalesce(a.started_at_ms, ?5)
           FROM actions a WHERE a.turn_id = ?1 AND a.is_canonical = 1 ORDER BY a.idx LIMIT ?4",
    )?;
    let mut files = conn.prepare("SELECT substr(path, 1, ?2), length(path) FROM file_touches WHERE action_id = ?1 ORDER BY idx LIMIT 20")?;
    let mut turns = Vec::with_capacity(rows.len());
    for (turn_id, mut turn) in rows {
        let total: i64 = count.query_row([turn_id], |r| r.get(0))?;
        let mut actions = Vec::new();
        let mapped = list.query_map(rusqlite::params![turn_id, short, field, caps.max_actions as i64, turn.time_ms], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                ActionRead {
                    action_index: r.get(1)?,
                    tool_name: Capped { text: r.get(2)?, chars: r.get::<_, i64>(3)? as usize },
                    input: Capped { text: r.get(4)?, chars: r.get::<_, i64>(5)? as usize },
                    output: capped(r.get(6)?, r.get(7)?),
                    files: Vec::new(),
                    is_error: r.get::<_, Option<i64>>(8)?.map(|v| v != 0),
                    time_ms: r.get(9)?,
                },
            ))
        })?;
        for item in mapped {
            let (action_id, mut action) = item?;
            action.files = files
                .query_map(rusqlite::params![action_id, short], |r| Ok(Capped { text: r.get(0)?, chars: r.get::<_, i64>(1)? as usize }))?
                .collect::<Result<_, _>>()?;
            actions.push(action);
        }
        turn.actions_omitted = (total as usize).saturating_sub(actions.len());
        turn.actions = actions;
        turns.push(turn);
    }
    Ok((turns, next_turn))
}

/// 某个项目里某个文件被触达的历史（N7 design D6）。
///
/// - 文件路径按库里存的原始字符串完全相等匹配，大小写、斜杠写法不同的是不同的文件（路径归一化是 N5 的事）。
/// - 只看有效动作；`modified_only` 只要写入类触达，`include_failed` 为假时排除出错的动作。
/// - 时间与检索一致：动作开始时间，缺失时用所在轮次的开始时间；从新到旧，相同时按来源路径、行号、位置。
/// - 项目未授权（含不存在、空串）返回 `NotAuthorized`。授权检查和查询在同一个读事务里，
///   查询的 SQL 里另有独立的授权条件，不依赖这一步检查。
pub fn file_history(
    conn: &Connection,
    project: &str,
    file: &str,
    modified_only: bool,
    include_failed: bool,
    page: Page,
) -> Result<FileHistoryPage, StoreError> {
    let tx = conn.unchecked_transaction()?;
    if !is_project_allowed(&tx, project)? {
        return Err(StoreError::NotAuthorized);
    }
    file_history_rows(&tx, project, file, modified_only, include_failed, page)
}

/// 只含查询、不做授权检查的内层函数；SQL 自带授权条件（测试直接调用它，证明这一层独立挡住未授权项目）。
pub(in crate::store) fn file_history_rows(
    conn: &Connection,
    project: &str,
    file: &str,
    modified_only: bool,
    include_failed: bool,
    page: Page,
) -> Result<FileHistoryPage, StoreError> {
    touch_rows(conn, Some(project), file, modified_only, include_failed, page)
}

/// 文件在已授权项目里的触达，跨来源合并（设计 D5-2）：同一文件的两种写法得到同一批，未授权的不计。
pub fn file_trail(conn: &Connection, file: &str, modified_only: bool, include_failed: bool, page: Page) -> Result<FileHistoryPage, StoreError> {
    touch_rows(conn, None, file, modified_only, include_failed, page)
}

/// 文件的触达（一个动作一行）。`project` 为 `Some` 时只看这个项目的会话，为 `None` 时跨项目。
/// 两种情况都经 `AUTHORIZED_ONLY`。文件与项目都按规范化后的键比较；无法规范化的值为 NULL，不匹配任何行。
fn touch_rows(
    conn: &Connection,
    project: Option<&str>,
    file: &str,
    modified_only: bool,
    include_failed: bool,
    page: Page,
) -> Result<FileHistoryPage, StoreError> {
    let file_key = canonical(file).map(|c| c.key);
    let (scope, limit_at) = match project {
        Some(_) => ("AND s.id IN (SELECT session_id FROM session_projects WHERE project_key = ?2)", 3),
        None => ("", 2),
    };
    // 一个动作对同一路径可能有多条触达：EXISTS 保证一个动作只出一行，触达类型有写取写
    let sql = format!(
        "SELECT s.source, s.source_session_id, (SELECT sp.project_path FROM session_projects sp WHERE sp.session_id = s.id), s.source_path, a.source_line, t.idx, a.idx, a.tool_name,
                (SELECT CASE WHEN MAX(f.access = 'write') = 1 THEN 'write' ELSE 'read' END
                   FROM file_touches f WHERE f.action_id = a.id AND f.path_key = ?1),
                a.is_error,
                coalesce(a.started_at_ms, t.started_at_ms) AS time
           FROM actions a
           JOIN turns t ON t.id = a.turn_id
           JOIN sessions s ON s.id = t.session_id
          WHERE a.is_canonical = 1
            AND {authorized}
            {scope}
            AND EXISTS (SELECT 1 FROM file_touches f WHERE f.action_id = a.id AND f.path_key = ?1 {write})
            {failed}
          ORDER BY time DESC NULLS LAST, s.source_path, a.source_line, t.idx, a.idx, a.id
          LIMIT ?{limit_at} OFFSET ?{offset_at}",
        authorized = AUTHORIZED_ONLY,
        scope = scope,
        write = if modified_only { "AND f.access = 'write'" } else { "" },
        failed = if include_failed { "" } else { "AND coalesce(a.is_error, 0) = 0" },
        limit_at = limit_at,
        offset_at = limit_at + 1,
    );
    let limit = page.effective_limit();
    let mut args = vec![opt_text(file_key)];
    if let Some(p) = project {
        args.push(opt_text(canonical(p).map(|c| c.key)));
    }
    args.push(Value::Integer(i64::from(limit) + 1));
    args.push(Value::Integer(i64::from(page.offset)));
    let mut touches: Vec<FileTouch> = conn.prepare(&sql)?.query_map(rusqlite::params_from_iter(args), map_touch)?.collect::<Result<_, _>>()?;
    let next_offset = if touches.len() > limit as usize {
        touches.truncate(limit as usize);
        Some(page.offset + limit)
    } else {
        None
    };
    Ok(FileHistoryPage { touches, next_offset })
}

fn opt_text(v: Option<String>) -> Value {
    v.map_or(Value::Null, Value::Text)
}

fn map_touch(r: &rusqlite::Row<'_>) -> rusqlite::Result<FileTouch> {
    Ok(FileTouch {
        source: r.get(0)?,
        session_id: r.get(1)?,
        project_path: r.get(2)?,
        source_path: r.get(3)?,
        source_line: r.get(4)?,
        turn_index: r.get(5)?,
        action_index: r.get(6)?,
        tool_name: r.get(7)?,
        access: r.get(8)?,
        is_error: r.get::<_, Option<i64>>(9)?.map(|v| v != 0),
        time_ms: r.get(10)?,
    })
}

/// 一个会话在项目会话列表里的一行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProjectSession {
    pub source: String,
    pub session_id: String,
    pub source_path: String,
    pub project_path: Option<String>,
    pub started_at_ms: Option<i64>,
    pub ended_at_ms: Option<i64>,
}

/// 项目会话的一页。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProjectSessionsPage {
    pub sessions: Vec<ProjectSession>,
    pub next_offset: Option<u32>,
}

/// 某项目下所有来源的会话，按开始时间从新到旧（设计 D5-1）。未授权的项目返回 `NotAuthorized`。
pub fn project_sessions(conn: &Connection, project: &str, page: Page) -> Result<ProjectSessionsPage, StoreError> {
    let tx = conn.unchecked_transaction()?;
    if !is_project_allowed(&tx, project)? {
        return Err(StoreError::NotAuthorized);
    }
    let key = canonical(project).map(|c| c.key);
    let limit = page.effective_limit();
    let sql = format!(
        "SELECT s.source, s.source_session_id, s.source_path, sp.project_path, s.started_at_ms, s.ended_at_ms
           FROM sessions s
           JOIN session_projects sp ON sp.session_id = s.id
          WHERE sp.project_key = ?1 AND {authorized}
          ORDER BY s.started_at_ms DESC NULLS LAST, s.source_path, s.source_session_id
          LIMIT ?2 OFFSET ?3",
        authorized = AUTHORIZED_ONLY,
    );
    let mut sessions: Vec<ProjectSession> = tx
        .prepare(&sql)?
        .query_map(rusqlite::params![key, i64::from(limit) + 1, i64::from(page.offset)], |r| {
            Ok(ProjectSession {
                source: r.get(0)?,
                session_id: r.get(1)?,
                source_path: r.get(2)?,
                project_path: r.get(3)?,
                started_at_ms: r.get(4)?,
                ended_at_ms: r.get(5)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    let next_offset = if sessions.len() > limit as usize {
        sessions.truncate(limit as usize);
        Some(page.offset + limit)
    } else {
        None
    };
    Ok(ProjectSessionsPage { sessions, next_offset })
}

/// 某项目在时间段内的动作（半开区间 `[from_ms, to_ms)`），按时间从新到旧（设计 D5-3）。
pub fn project_activity_between(conn: &Connection, project: &str, from_ms: i64, to_ms: i64, page: Page) -> Result<SearchPage, StoreError> {
    let filter = SearchFilter {
        project_path: Some(project.to_string()),
        from_ms: Some(from_ms),
        to_ms: Some(to_ms),
        kinds: UnitKinds::Actions,
        ..Default::default()
    };
    scoped(conn, &filter, |c| list_in(c, &filter, SearchOrder::Newest, page, Scope::Authorized))
}

/// 授权后的关键词检索（design D4）：只返回已授权项目的轮次和动作。参数、结果与 `store::search::search` 相同，
/// 唯一的差别：`Relevance` 按 `Newest` 处理。bm25 相关度用的是全库词频，未授权内容会改变已授权结果的相对顺序
/// （安全审查 F3 复现过），所以授权层不提供相关度排序。
pub fn search(conn: &Connection, text: &str, filter: &SearchFilter, order: SearchOrder, page: Page) -> Result<SearchPage, StoreError> {
    let order = match order {
        SearchOrder::Relevance => SearchOrder::Newest,
        other => other,
    };
    scoped(conn, filter, |c| search_in(c, text, filter, order, page, Scope::Authorized))
}

/// 授权后的结构化查询：只返回已授权项目的轮次和动作。参数、结果与 `store::search::list` 相同。
pub fn list(conn: &Connection, filter: &SearchFilter, order: SearchOrder, page: Page) -> Result<SearchPage, StoreError> {
    scoped(conn, filter, |c| list_in(c, filter, order, page, Scope::Authorized))
}

/// 在一个读事务里先检查项目过滤、再查询：两步看到同一份快照，撤销不会落在两步之间。
/// 带项目过滤而该项目没有授权（含不存在、空串）时返回 `NotAuthorized`，与哪种原因无关。
fn scoped<T>(conn: &Connection, filter: &SearchFilter, query: impl FnOnce(&Connection) -> Result<T, StoreError>) -> Result<T, StoreError> {
    let tx = conn.unchecked_transaction()?;
    if let Some(project) = &filter.project_path {
        if !is_project_allowed(&tx, project)? {
            return Err(StoreError::NotAuthorized);
        }
    }
    query(&tx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::grants::set_project_access;
    use crate::store::schema;
    use crate::store::test_util::{add_session_row, TempDir};

    // ── file_history（N7 任务 2.2）──

    mod fh {
        use super::*;
        use crate::store::search::tests::{add_action, add_session, add_turn, sync};

        /// 项目 alpha（已授权）：同一文件 `src/a.rs` 两个写入（t=1100、t=3100）、一个读取（t=2100）、
        /// 一个出错的写入（t=4100）、一个没有开始时间的写入（取轮次时间 5000）；
        /// 项目 beta（已授权）和 gamma（未授权）各有一个触达同一路径的写入；
        /// 另有没有项目路径的会话和一份非有效份的复制，也触达同一路径。
        pub fn fixture(name: &str) -> (TempDir, Connection) {
            let dir = TempDir::new(name);
            let mut conn = schema::open(&dir.db()).unwrap();
            let a = add_session(&conn, "a.jsonl", "claude_code", "/p/alpha");
            let t0 = add_turn(&conn, a, 0, 1, Some(1000), "q0", true);
            add_action(&conn, t0, 0, 2, Some(1100), "Edit", "{}", "ok", &["src/a.rs"]);
            add_action(&conn, t0, 1, 3, Some(2100), "Read", "{}", "ok", &["src/a.rs"]);
            conn.execute("UPDATE file_touches SET access = 'read' WHERE action_id = (SELECT id FROM actions WHERE tool_name = 'Read')", []).unwrap();
            let t1 = add_turn(&conn, a, 1, 4, Some(3000), "q1", true);
            add_action(&conn, t1, 0, 5, Some(3100), "Write", "{}", "ok", &["src/a.rs"]);
            let bad = add_action(&conn, t1, 1, 6, Some(4100), "Edit", "{}", "boom", &["src/a.rs"]);
            conn.execute("UPDATE actions SET is_error = 1 WHERE id = ?1", [bad]).unwrap();
            let t2 = add_turn(&conn, a, 2, 7, Some(5000), "q2", true);
            add_action(&conn, t2, 0, 8, None, "MultiEdit", "{}", "ok", &["src/a.rs"]);
            add_action(&conn, t2, 1, 9, Some(5200), "Edit", "{}", "ok", &["src/other.rs"]);
            let b = add_session(&conn, "b.jsonl", "codex", "/p/beta");
            let bt = add_turn(&conn, b, 0, 1, Some(2500), "bq", true);
            add_action(&conn, bt, 0, 2, Some(2600), "Edit", "{}", "ok", &["src/a.rs"]);
            let g = add_session(&conn, "g.jsonl", "claude_code", "/p/gamma");
            let gt = add_turn(&conn, g, 0, 1, Some(2700), "gq", true);
            add_action(&conn, gt, 0, 2, Some(2800), "Edit", "{}", "ok", &["src/a.rs"]);
            conn.execute("INSERT INTO source_files (source, path, status, missing) VALUES ('claude_code', 'n.jsonl', 'ok', 0)", []).unwrap();
            let fid = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO sessions (file_id, source, source_session_id, project_path, project_key, models, observed_session_ids, diagnostics, status_kind, schema_version, source_path)
                 VALUES (?1, 'claude_code', 'sid-n', NULL, NULL, '[]', '[]', '[]', 'complete', 1, 'n.jsonl')",
                [fid],
            )
            .unwrap();
            let n = conn.last_insert_rowid();
            let nt = add_turn(&conn, n, 0, 1, Some(2900), "nq", true);
            add_action(&conn, nt, 0, 2, Some(2950), "Edit", "{}", "ok", &["src/a.rs"]);
            let c = add_session(&conn, "c.jsonl", "claude_code", "/p/alpha");
            let ct = add_turn(&conn, c, 0, 1, Some(1000), "q0", false);
            let copy = add_action(&conn, ct, 0, 2, Some(1100), "Edit", "{}", "ok", &["src/a.rs"]);
            conn.execute("UPDATE actions SET is_canonical = 0, is_copy = 1 WHERE id = ?1", [copy]).unwrap();
            sync(&mut conn);
            set_project_access(&mut conn, "/p/alpha", true, 1).unwrap();
            set_project_access(&mut conn, "/p/beta", true, 1).unwrap();
            (dir, conn)
        }

        pub fn tools(page: &FileHistoryPage) -> Vec<String> {
            page.touches.iter().map(|t| format!("{}:{}", t.tool_name, t.access)).collect()
        }
    }

    #[test]
    fn file_history_defaults_to_successful_writes_newest_first() {
        let (_d, conn) = fh::fixture("fh_default");
        let page = file_history(&conn, "/p/alpha", "src/a.rs", true, false, Page::first(20)).unwrap();
        // 5000（MultiEdit，没有动作时间，取轮次时间）、3100（Write）、1100（Edit）；读取和出错的不在
        assert_eq!(fh::tools(&page), ["MultiEdit:write", "Write:write", "Edit:write"]);
        assert_eq!(page.touches[0].time_ms, Some(5000), "动作开始时间缺失时用轮次的");
        assert_eq!(page.touches[1].time_ms, Some(3100));
        assert_eq!(page.next_offset, None);
    }

    #[test]
    fn file_history_can_include_reads_and_failed_actions_with_flags() {
        let (_d, conn) = fh::fixture("fh_include");
        let all = file_history(&conn, "/p/alpha", "src/a.rs", false, true, Page::first(20)).unwrap();
        assert_eq!(fh::tools(&all), ["MultiEdit:write", "Edit:write", "Write:write", "Read:read", "Edit:write"]);
        let failed: Vec<_> = all.touches.iter().filter(|t| t.is_error == Some(true)).collect();
        assert_eq!(failed.len(), 1);
        assert_eq!((failed[0].time_ms, failed[0].tool_name.as_str()), (Some(4100), "Edit"));

        let reads_ok = file_history(&conn, "/p/alpha", "src/a.rs", false, false, Page::first(20)).unwrap();
        assert_eq!(fh::tools(&reads_ok), ["MultiEdit:write", "Write:write", "Read:read", "Edit:write"], "不含出错的");
        let writes_failed = file_history(&conn, "/p/alpha", "src/a.rs", true, true, Page::first(20)).unwrap();
        assert_eq!(fh::tools(&writes_failed), ["MultiEdit:write", "Edit:write", "Write:write", "Edit:write"], "含出错的、不含读取");
    }

    #[test]
    fn file_history_returns_source_information() {
        let (_d, conn) = fh::fixture("fh_info");
        let page = file_history(&conn, "/p/alpha", "src/a.rs", true, false, Page::first(20)).unwrap();
        let t = &page.touches[1];
        assert_eq!(
            (t.source.as_str(), t.session_id.as_str(), t.project_path.as_deref(), t.source_path.as_str()),
            ("claude_code", "sid-a.jsonl", Some("/p/alpha"), "a.jsonl")
        );
        assert_eq!((t.source_line, t.turn_index, t.action_index), (Some(5), 1, 0));
    }

    #[test]
    fn file_history_only_covers_the_requested_project() {
        let (_d, conn) = fh::fixture("fh_project");
        let beta = file_history(&conn, "/p/beta", "src/a.rs", true, false, Page::first(20)).unwrap();
        assert_eq!(beta.touches.len(), 1);
        assert_eq!(beta.touches[0].project_path.as_deref(), Some("/p/beta"));
        let alpha = file_history(&conn, "/p/alpha", "src/a.rs", true, false, Page::first(20)).unwrap();
        assert!(alpha.touches.iter().all(|t| t.project_path.as_deref() == Some("/p/alpha")));
    }

    #[test]
    fn file_history_unauthorized_unknown_and_empty_projects_give_the_same_error() {
        let (_d, mut conn) = fh::fixture("fh_unauth");
        for project in ["/p/gamma", "/p/unknown", ""] {
            let r = file_history(&conn, project, "src/a.rs", true, false, Page::first(5));
            assert!(matches!(r, Err(StoreError::NotAuthorized)), "{project:?}: {:?}", r.map(|_| ()));
        }
        set_project_access(&mut conn, "/p/gamma", true, 2).unwrap();
        let page = file_history(&conn, "/p/gamma", "src/a.rs", true, false, Page::first(5)).unwrap();
        assert_eq!(page.touches.len(), 1, "授权后同一查询看得到");
        set_project_access(&mut conn, "/p/gamma", false, 3).unwrap();
        assert!(matches!(file_history(&conn, "/p/gamma", "src/a.rs", true, false, Page::first(5)), Err(StoreError::NotAuthorized)), "撤销后立即不可见");
    }

    #[test]
    fn file_history_matches_the_normalized_key_exactly() {
        let (_d, conn) = fh::fixture("fh_exact");
        // 规范化后相同（斜杠方向、./）的写法命中同一文件；相对路径的尾部空白是名字的一部分
        for file in ["src\\a.rs", "./src/a.rs"] {
            let page = file_history(&conn, "/p/alpha", file, false, true, Page::first(5)).unwrap();
            assert!(!page.touches.is_empty(), "{file:?} 规范化后与 src/a.rs 相同");
        }
        // 大小写不同、空串都不命中
        for file in ["SRC/A.RS", "", "src/a.rs "] {
            let page = file_history(&conn, "/p/alpha", file, false, true, Page::first(5)).unwrap();
            assert!(page.touches.is_empty(), "{file:?} 应当没有命中");
        }
    }

    #[test]
    fn file_history_skips_copies_and_sessions_without_a_project() {
        let (_d, conn) = fh::fixture("fh_noise");
        let all = file_history(&conn, "/p/alpha", "src/a.rs", false, true, Page::first(50)).unwrap();
        assert_eq!(all.touches.len(), 5, "复制来的动作不出现");
        assert!(all.touches.iter().all(|t| t.source_path != "c.jsonl" && t.source_path != "n.jsonl"));
    }

    #[test]
    fn file_history_paging_reads_the_same_rows_as_one_request() {
        let (_d, conn) = fh::fixture("fh_paging");
        let whole = file_history(&conn, "/p/alpha", "src/a.rs", false, true, Page::first(50)).unwrap();
        let mut joined = Vec::new();
        let mut offset = 0;
        loop {
            let p = file_history(&conn, "/p/alpha", "src/a.rs", false, true, Page { offset, limit: 2 }).unwrap();
            assert!(p.touches.len() <= 2);
            joined.extend(p.touches);
            match p.next_offset {
                Some(n) => offset = n,
                None => break,
            }
        }
        assert_eq!(joined, whole.touches);
        assert_eq!(whole.touches.len(), 5);
    }

    #[test]
    fn file_history_leaves_the_connection_able_to_read_after_the_transaction() {
        let (_d, conn) = fh::fixture("fh_tx");
        let _ = file_history(&conn, "/p/alpha", "src/a.rs", true, false, Page::first(5)).unwrap();
        assert!(is_project_allowed(&conn, "/p/alpha").unwrap());
    }

    #[test]
    fn file_history_query_has_its_own_authorization_condition() {
        // 绕过上层的授权检查，直接执行查询：未授权项目的名字也不会返回任何行。
        let (_d, conn) = fh::fixture("fh_inner");
        let page = file_history_rows(&conn, "/p/gamma", "src/a.rs", false, true, Page::first(5)).unwrap();
        assert!(page.touches.is_empty());
        let ok = file_history_rows(&conn, "/p/alpha", "src/a.rs", false, true, Page::first(5)).unwrap();
        assert_eq!(ok.touches.len(), 5, "同一函数对已授权项目有行，说明上一条断言不是空转");
    }

    // ── read_session（N7 任务 2.3）──

    mod rs {
        use super::*;
        use crate::store::search::tests::{add_action, add_session, add_turn, sync};

        pub const CAPS: ReadCaps = ReadCaps { field_chars: 1500, short_chars: 500, max_actions: 8 };

        /// alpha（已授权）：会话 a1 有 4 个有效轮次（序号 0、1、2、4；3 是复制，有效份在别的会话）；
        /// 轮次 1 有两个动作；beta（未授权）：会话 b1；没有项目路径的会话 n1；
        /// 另一份来源里的同标识会话 a1（在 alpha、已授权）和 b1（在 beta、未授权）用于重复标识的场景。
        pub fn fixture(name: &str) -> (TempDir, Connection) {
            let dir = TempDir::new(name);
            let mut conn = schema::open(&dir.db()).unwrap();
            let a = add_session(&conn, "a1.jsonl", "claude_code", "/p/alpha");
            conn.execute("UPDATE sessions SET source_session_id = 'a1', title = '修复解析', started_at_ms = 1000, ended_at_ms = 9000, git_branch = 'secret-branch', parent_session_id = 'parent-x' WHERE id = ?1", [a]).unwrap();
            let t0 = add_turn(&conn, a, 0, 1, Some(1000), "问题零", true);
            conn.execute("UPDATE turns SET assistant_text = '回答零', origin_session_id = 'origin-x' WHERE id = ?1", [t0]).unwrap();
            let t1 = add_turn(&conn, a, 1, 2, Some(2000), "问题一", true);
            add_action(&conn, t1, 0, 3, Some(2100), "Edit", r#"{"file_path":"src/a.rs"}"#, "ok", &["src/a.rs"]);
            let bad = add_action(&conn, t1, 1, 4, Some(2200), "Bash", r#"{"command":"cargo test"}"#, "boom", &[]);
            conn.execute("UPDATE actions SET is_error = 1 WHERE id = ?1", [bad]).unwrap();
            add_turn(&conn, a, 2, 5, Some(3000), "问题二", true);
            add_turn(&conn, a, 3, 6, Some(3500), "复制来的轮次", false);
            add_turn(&conn, a, 4, 7, Some(4000), "问题四", true);
            let b = add_session(&conn, "b1.jsonl", "codex", "/p/beta");
            conn.execute("UPDATE sessions SET source_session_id = 'b1' WHERE id = ?1", [b]).unwrap();
            add_turn(&conn, b, 0, 1, Some(1500), "beta 的内容", true);
            conn.execute("INSERT INTO source_files (source, path, status, missing) VALUES ('claude_code', 'n1.jsonl', 'ok', 0)", []).unwrap();
            let fid = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO sessions (file_id, source, source_session_id, project_path, project_key, models, observed_session_ids, diagnostics, status_kind, schema_version, source_path)
                 VALUES (?1, 'claude_code', 'n1', NULL, NULL, '[]', '[]', '[]', 'complete', 1, 'n1.jsonl')",
                [fid],
            )
            .unwrap();
            let n = conn.last_insert_rowid();
            add_turn(&conn, n, 0, 1, Some(1), "无项目的内容", true);
            sync(&mut conn);
            set_project_access(&mut conn, "/p/alpha", true, 1).unwrap();
            (dir, conn)
        }

        pub fn read(conn: &Connection, source: &str, sid: &str, path: Option<&str>, from: i64, limit: u32) -> Result<SessionRead, StoreError> {
            read_session(conn, source, sid, path, from, limit, CAPS)
        }
    }

    #[test]
    fn read_session_pages_through_every_canonical_turn_with_its_actions() {
        let (_d, conn) = rs::fixture("rs_paging");
        let mut all = Vec::new();
        let mut from = 0;
        loop {
            let r = rs::read(&conn, "claude_code", "a1", None, from, 2).unwrap();
            assert!(r.turns.len() <= 2);
            all.extend(r.turns.clone());
            match r.next_turn {
                Some(n) => {
                    assert!(n > from);
                    from = n;
                }
                None => break,
            }
        }
        assert_eq!(all.iter().map(|t| t.turn_index).collect::<Vec<_>>(), [0, 1, 2, 4], "复制来的轮次 3 不出现");
        assert_eq!(all[1].actions.len(), 2);
        assert_eq!(all[0].user_text.as_ref().unwrap().text, "问题零");
        assert_eq!(all[0].assistant_text.as_ref().unwrap().text, "回答零");
        assert_eq!(all[1].actions[0].files.iter().map(|f| f.text.as_str()).collect::<Vec<_>>(), ["src/a.rs"]);
        assert_eq!(all[1].actions[1].is_error, Some(true));
        let whole = rs::read(&conn, "claude_code", "a1", None, 0, 50).unwrap();
        assert_eq!(whole.turns, all, "逐页读完等于一次读完");
        assert_eq!(whole.next_turn, None);
    }

    #[test]
    fn read_session_returns_session_metadata_from_a_whitelist() {
        let (_d, conn) = rs::fixture("rs_meta");
        let r = rs::read(&conn, "claude_code", "a1", None, 0, 5).unwrap();
        assert_eq!(r.source_path, "a1.jsonl");
        let json = serde_json::to_value(&r).unwrap();
        let mut keys: Vec<_> = json["session"].as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["ended_at_ms", "project_path", "session_id", "source", "started_at_ms", "title"]);
        let text = json.to_string();
        for leaked in ["secret-branch", "parent-x", "origin-x"] {
            assert!(!text.contains(leaked), "不应出现 {leaked}");
        }
        assert_eq!(r.session.project_path.as_deref(), Some("/p/alpha"));
        assert_eq!((r.session.started_at_ms, r.session.ended_at_ms), (Some(1000), Some(9000)));
    }

    #[test]
    fn read_session_unauthorized_unknown_and_unowned_sessions_give_the_same_error() {
        let (_d, mut conn) = rs::fixture("rs_unauth");
        let cases = [("codex", "b1"), ("claude_code", "nope"), ("claude_code", "n1")];
        for (src, sid) in cases {
            let r = rs::read(&conn, src, sid, None, 0, 5);
            assert!(matches!(r, Err(StoreError::NotAuthorized)), "{src}/{sid}: {:?}", r.map(|_| ()));
        }
        set_project_access(&mut conn, "/p/beta", true, 2).unwrap();
        let ok = rs::read(&conn, "codex", "b1", None, 0, 5).unwrap();
        assert_eq!(ok.turns.len(), 1, "授权后同一调用看得到");
        set_project_access(&mut conn, "/p/beta", false, 3).unwrap();
        assert!(matches!(rs::read(&conn, "codex", "b1", None, 0, 5), Err(StoreError::NotAuthorized)), "撤销后立即不可见");
        // 没有项目路径的会话：授权任何项目都不会让它可见
        assert!(matches!(rs::read(&conn, "claude_code", "n1", None, 0, 5), Err(StoreError::NotAuthorized)));
    }

    #[test]
    fn read_session_duplicate_ids_are_counted_among_authorized_sessions_only() {
        let (_d, mut conn) = rs::fixture("rs_dup");
        // 第二个来源文件里同标识 a1：先放在未授权项目，再放进已授权项目
        let other = crate::store::search::tests::add_session(&conn, "a1_copy.jsonl", "claude_code", "/p/beta");
        conn.execute("UPDATE sessions SET source_session_id = 'a1' WHERE id = ?1", [other]).unwrap();
        crate::store::search::tests::add_turn(&conn, other, 0, 1, Some(10), "beta 里的同标识会话", true);
        let r = rs::read(&conn, "claude_code", "a1", None, 0, 5).unwrap();
        assert_eq!(r.source_path, "a1.jsonl", "另一个属于未授权项目，直接返回已授权的那个");
        assert!(matches!(rs::read(&conn, "claude_code", "a1", Some("a1_copy.jsonl"), 0, 5), Err(StoreError::NotAuthorized)), "指向未授权会话");

        set_project_access(&mut conn, "/p/beta", true, 2).unwrap();
        assert!(matches!(rs::read(&conn, "claude_code", "a1", None, 0, 5), Err(StoreError::AmbiguousSession)));
        let first = rs::read(&conn, "claude_code", "a1", Some("a1.jsonl"), 0, 5).unwrap();
        let second = rs::read(&conn, "claude_code", "a1", Some("a1_copy.jsonl"), 0, 5).unwrap();
        assert_eq!(first.session.project_path.as_deref(), Some("/p/alpha"));
        assert_eq!(second.session.project_path.as_deref(), Some("/p/beta"));
        assert_eq!(second.turns[0].user_text.as_ref().unwrap().text, "beta 里的同标识会话");
    }

    #[test]
    fn read_session_caps_the_actions_of_a_turn_and_reports_the_omitted_count() {
        let (_d, conn) = rs::fixture("rs_actions");
        let t = conn.query_row("SELECT id FROM turns WHERE user_text = '问题二'", [], |r| r.get::<_, i64>(0)).unwrap();
        for i in 0..50 {
            crate::store::search::tests::add_action(&conn, t, i, 100 + i, Some(3000 + i), "Read", "{}", "ok", &[]);
        }
        let r = rs::read(&conn, "claude_code", "a1", None, 2, 1).unwrap();
        assert_eq!(r.turns[0].actions.len(), 8);
        assert_eq!(r.turns[0].actions_omitted, 42);
        assert_eq!(r.turns[0].actions.iter().map(|a| a.action_index).collect::<Vec<_>>(), (0..8).collect::<Vec<_>>(), "保留前面的动作");
    }

    #[test]
    fn read_session_truncates_long_fields_in_sql_and_reports_the_original_length() {
        let (_d, conn) = rs::fixture("rs_caps");
        let long = "字".repeat(20_000);
        conn.execute("UPDATE turns SET user_text = ?1 WHERE user_text = '问题二'", [&long]).unwrap();
        conn.execute("UPDATE sessions SET title = ?1 WHERE source_session_id = 'a1'", [&"题".repeat(5000)]).unwrap();
        let t = conn.query_row("SELECT id FROM turns WHERE user_text = ?1", [&long], |r| r.get::<_, i64>(0)).unwrap();
        // 路径以非分隔符结尾，规范化不改长度（2001 字符）
        let long_path = format!("{}f", "p/".repeat(1000));
        crate::store::search::tests::add_action(&conn, t, 0, 100, Some(1), "Write", &long, &long, &[long_path.as_str()]);
        let r = rs::read(&conn, "claude_code", "a1", None, 2, 1).unwrap();
        let turn = &r.turns[0];
        let u = turn.user_text.as_ref().unwrap();
        assert_eq!((u.text.chars().count(), u.chars), (1501, 20_000));
        let a = &turn.actions[0];
        assert_eq!((a.input.text.chars().count(), a.input.chars), (1501, 20_000));
        assert_eq!((a.output.as_ref().unwrap().text.chars().count(), a.output.as_ref().unwrap().chars), (1501, 20_000));
        assert_eq!((a.files[0].text.chars().count(), a.files[0].chars), (501, 2001));
        let title = r.session.title.as_ref().unwrap();
        assert_eq!((title.text.chars().count(), title.chars), (501, 5000));
        // 没超长的字段原样返回
        let short = rs::read(&conn, "claude_code", "a1", None, 0, 1).unwrap();
        assert_eq!(short.turns[0].user_text, Some(Capped { text: "问题零".into(), chars: 3 }));
    }

    #[test]
    fn read_session_skips_actions_that_are_not_the_canonical_copy() {
        let (_d, conn) = rs::fixture("rs_copy_action");
        let t = conn.query_row("SELECT id FROM turns WHERE user_text = '问题一'", [], |r| r.get::<_, i64>(0)).unwrap();
        let copy = crate::store::search::tests::add_action(&conn, t, 2, 50, Some(2300), "Edit", "{}", "副本", &[]);
        conn.execute("UPDATE actions SET is_canonical = 0, is_copy = 1 WHERE id = ?1", [copy]).unwrap();
        let r = rs::read(&conn, "claude_code", "a1", None, 1, 1).unwrap();
        assert_eq!(r.turns[0].actions.iter().map(|a| a.action_index).collect::<Vec<_>>(), [0, 1], "副本动作不出现，也不计入省略数");
        assert_eq!(r.turns[0].actions_omitted, 0);
    }

    #[test]
    fn read_session_query_has_its_own_authorization_condition() {
        // 绕过会话查找：直接用未授权会话的内部 id 读轮次，也读不到内容
        let (_d, conn) = rs::fixture("rs_inner");
        let beta_id: i64 = conn.query_row("SELECT id FROM sessions WHERE source_session_id = 'b1'", [], |r| r.get(0)).unwrap();
        let alpha_id: i64 = conn.query_row("SELECT id FROM sessions WHERE source_session_id = 'a1'", [], |r| r.get(0)).unwrap();
        assert!(read_turns(&conn, beta_id, 0, 5, rs::CAPS).unwrap().0.is_empty());
        assert!(!read_turns(&conn, alpha_id, 0, 5, rs::CAPS).unwrap().0.is_empty(), "同一函数对已授权会话有行");
    }

    // ── open_readonly（N7 任务 2.1）──

    fn file_bytes(path: &std::path::Path) -> Vec<u8> {
        std::fs::read(path).unwrap()
    }

    fn dir_listing(dir: &TempDir) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&dir.0).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    /// 一个关闭了所有连接的第 3 版库，里面有一个已授权的项目和一个会话。
    fn closed_db(name: &str) -> TempDir {
        let dir = TempDir::new(name);
        {
            let mut conn = schema::open(&dir.db()).unwrap();
            add_session_row(&conn, 1, Some("/p/x"), Some(10), Some(20));
            set_project_access(&mut conn, "/p/x", true, 1).unwrap();
        }
        dir
    }

    #[test]
    fn a_missing_database_is_reported_and_not_created() {
        let dir = TempDir::new("ro_missing");
        let before = dir_listing(&dir);
        assert!(matches!(open_readonly(&dir.db()), Err(StoreError::NoDatabase)));
        assert_eq!(dir_listing(&dir), before, "不应创建任何文件");
    }

    #[test]
    fn a_path_that_cannot_be_opened_is_reported_as_no_database() {
        // 存在性检查之后、打开之前文件可能消失；打不开（`SQLITE_CANTOPEN`）同样按“没有库”处理。这里用一个目录当路径。
        let dir = TempDir::new("ro_cantopen");
        let sub = dir.0.join("trace.db");
        std::fs::create_dir(&sub).unwrap();
        assert!(matches!(open_readonly(&sub), Err(StoreError::NoDatabase)));
    }

    #[test]
    fn a_leftover_backup_fails_closed_even_when_the_database_exists() {
        // 库和 `.bak` 同时存在：新库已换入、授权还没对账。库里有一个已被撤销的授权，也不能读到内容。
        let dir = closed_db("ro_bak_with_db");
        std::fs::write(dir.0.join("trace.db.bak"), b"old").unwrap();
        assert!(matches!(open_readonly(&dir.db()), Err(StoreError::RebuildPending)));
    }

    #[test]
    fn a_leftover_backup_without_the_database_fails_closed_and_creates_nothing() {
        let dir = TempDir::new("ro_bak_only");
        std::fs::write(dir.0.join("trace.db.bak"), b"old").unwrap();
        let before = dir_listing(&dir);
        assert!(matches!(open_readonly(&dir.db()), Err(StoreError::RebuildPending)));
        assert_eq!(dir_listing(&dir), before);
    }

    #[test]
    fn a_rebuild_in_progress_does_not_block_reading() {
        // `.rebuild` 是重建进行中的临时库，原库仍然完整可读。
        let dir = closed_db("ro_rebuild_tmp");
        std::fs::write(dir.0.join("trace.db.rebuild"), b"partial").unwrap();
        let conn = open_readonly(&dir.db()).unwrap();
        assert!(is_project_allowed(&conn, "/p/x").unwrap());
    }

    #[test]
    fn an_empty_file_is_not_a_trace_database_and_stays_untouched() {
        let dir = TempDir::new("ro_empty_file");
        std::fs::write(dir.db(), b"").unwrap();
        assert!(matches!(open_readonly(&dir.db()), Err(StoreError::NotATraceDatabase)));
        assert_eq!(file_bytes(&dir.db()), Vec::<u8>::new());
    }

    #[test]
    fn a_different_schema_version_is_refused_without_touching_the_database() {
        let dir = closed_db("ro_version");
        let c = Connection::open(dir.db()).unwrap();
        c.execute_batch(schema::DOWNGRADE_V4_TO_V3).unwrap();
        c.execute_batch(schema::DOWNGRADE_V3_TO_V2).unwrap();
        let before = file_bytes(&dir.db());
        match open_readonly(&dir.db()) {
            Err(StoreError::UnsupportedVersion { found, supported }) => {
                assert_eq!((found, supported), (2, schema::DB_VERSION));
            }
            other => panic!("应返回 UnsupportedVersion，实际 {:?}", other.map(|_| ())),
        }
        assert_eq!(file_bytes(&dir.db()), before, "库不应被改动");
    }

    #[test]
    fn a_normal_database_opens_and_answers_queries() {
        let dir = closed_db("ro_normal");
        let conn = open_readonly(&dir.db()).unwrap();
        assert!(is_project_allowed(&conn, "/p/x").unwrap());
        assert!(!is_project_allowed(&conn, "/p/other").unwrap());
        let sessions: i64 = conn.query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get(0)).unwrap();
        assert_eq!(sessions, 1);
    }

    #[test]
    fn the_connection_is_read_only_at_both_layers() {
        // 两层各自独立：打开标志是只读，`query_only` 也开着。去掉任何一层，另一层仍会挡住写入，所以要分别断言。
        let dir = closed_db("ro_layers");
        let conn = open_readonly(&dir.db()).unwrap();
        assert!(conn.is_readonly(rusqlite::DatabaseName::Main).unwrap(), "打开标志应是只读");
        let query_only: i64 = conn.query_row("PRAGMA query_only", [], |r| r.get(0)).unwrap();
        assert_eq!(query_only, 1);
    }

    #[test]
    fn the_connection_cannot_write() {
        let dir = closed_db("ro_no_write");
        let conn = open_readonly(&dir.db()).unwrap();
        assert!(conn.execute("INSERT INTO project_access (project_key, project_path, granted_at_ms) VALUES ('/p/y', '/p/y', 1)", []).is_err());
        assert!(conn.execute("DELETE FROM project_access", []).is_err());
        assert!(is_project_allowed(&conn, "/p/x").unwrap(), "授权不应被改动");
    }

    #[test]
    fn opening_and_querying_leaves_the_main_file_byte_for_byte() {
        let dir = closed_db("ro_unchanged");
        let before = file_bytes(&dir.db());
        {
            let conn = open_readonly(&dir.db()).unwrap();
            let _ = list_authorized_projects(&conn).unwrap();
            let _ = list(&conn, &SearchFilter::default(), SearchOrder::Newest, Page::first(5)).unwrap();
        }
        assert_eq!(file_bytes(&dir.db()), before);
    }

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

    // 按键比较（设计 D1，首尾空白只对 Windows 形式去掉）：斜杠方向、尾部分隔符、反斜杠规范化后是同一项目；
    // 大小写不同、Unix 路径带首尾空白、空串、不存在的项目不是
    #[test]
    fn allowed_means_same_key_only() {
        let (_d, mut conn) = db("access_exact");
        add_session_row(&conn, 1, Some("/p/Alpha"), Some(1), Some(2));
        set_project_access(&mut conn, "/p/Alpha", true, 1).unwrap();
        assert!(is_project_allowed(&conn, "/p/Alpha").unwrap());
        for variant in ["/p/Alpha/", "\\p\\Alpha"] {
            assert!(is_project_allowed(&conn, variant).unwrap(), "{:?} 规范化后是同一项目", variant);
        }
        for variant in ["/p/alpha", "", "/p/none", " /p/Alpha", "/p/Alpha "] {
            assert!(!is_project_allowed(&conn, variant).unwrap(), "{:?}", variant);
        }
    }

    // ---- 授权后的查询（search / list） ----

    use crate::store::search::tests::{add_action, add_session, add_turn, labels, sync};
    use crate::store::search::{self as unscoped, UnitKinds, MAX_PAGE};

    /// X、Y 两个项目里都有含“共同词”的轮次和触达同一个文件的动作，另有一个没有项目路径的会话也含“共同词”。
    /// 全部会话的时间穿插：X、Y、X、Y……。
    fn two_projects(name: &str) -> (TempDir, Connection) {
        let dir = TempDir::new(name);
        let mut conn = schema::open(&dir.db()).unwrap();
        let x = add_session(&conn, "x.jsonl", "claude_code", "/p/x");
        let y = add_session(&conn, "y.jsonl", "claude_code", "/p/y");
        let n = add_session(&conn, "n.jsonl", "claude_code", "/p/none");
        conn.execute("UPDATE sessions SET project_path = NULL WHERE id = ?1", [n]).unwrap();
        for i in 0..4 {
            let tx = add_turn(&conn, x, i, 10 + i * 2, Some(1000 + i * 100), &format!("共同词 来自X第{}轮", i), true);
            add_action(&conn, tx, 0, 11 + i * 2, Some(1010 + i * 100), "Edit", r#"{"file_path":"src/shared.rs"}"#, "ok X", &["src/shared.rs"]);
            let ty = add_turn(&conn, y, i, 10 + i * 2, Some(1050 + i * 100), &format!("共同词 秘密Y第{}轮", i), true);
            add_action(&conn, ty, 0, 11 + i * 2, Some(1060 + i * 100), "Edit", r#"{"file_path":"src/shared.rs"}"#, "ok 秘密Y", &["src/shared.rs"]);
        }
        let tn = add_turn(&conn, n, 0, 1, Some(1075), "共同词 没有项目的会话", true);
        add_action(&conn, tn, 0, 2, Some(1076), "Edit", r#"{"file_path":"src/shared.rs"}"#, "ok 无项目", &["src/shared.rs"]);
        sync(&mut conn);
        (dir, conn)
    }

    fn first_page() -> Page {
        Page::first(MAX_PAGE)
    }

    fn word_filter() -> SearchFilter {
        SearchFilter::default()
    }

    fn texts(page: &SearchPage) -> String {
        serde_json::to_string(page).unwrap()
    }

    // project-access「只返回已授权的项目」「授权之后同样的查询看得到」「撤销立即生效」
    #[test]
    fn search_and_list_return_only_authorized_projects_and_follow_grants() {
        let (_d, mut conn) = two_projects("access_scope");
        // 没有授权：不带项目过滤时什么也没有
        assert!(search(&conn, "共同词", &word_filter(), SearchOrder::Newest, first_page()).unwrap().hits.is_empty());
        assert!(list(&conn, &word_filter(), SearchOrder::Newest, first_page()).unwrap().hits.is_empty());
        set_project_access(&mut conn, "/p/x", true, 1).unwrap();
        // 关键词检索只命中轮次（4 个），结构化查询列出轮次和动作（8 个）
        for (page, expected) in [
            (search(&conn, "共同词", &word_filter(), SearchOrder::Newest, first_page()).unwrap(), 4),
            (list(&conn, &word_filter(), SearchOrder::Newest, first_page()).unwrap(), 8),
        ] {
            assert_eq!(page.hits.len(), expected, "X 的内容");
            assert!(page.hits.iter().all(|h| h.project_path.as_deref() == Some("/p/x")));
            let json = texts(&page);
            assert!(!json.contains("秘密") && !json.contains("没有项目") && !json.contains("/p/y"), "{}", json);
        }
        // 对照：授权 Y 之后同样的查询看得到 Y
        set_project_access(&mut conn, "/p/y", true, 2).unwrap();
        let page = search(&conn, "共同词", &word_filter(), SearchOrder::Newest, first_page()).unwrap();
        assert!(texts(&page).contains("秘密Y第"), "授权之后应看得到 Y 的内容和片段");
        assert_eq!(page.hits.len(), 8);
        // 撤销 Y：下一次调用立即不再有
        set_project_access(&mut conn, "/p/y", false, 3).unwrap();
        let page = search(&conn, "共同词", &word_filter(), SearchOrder::Newest, first_page()).unwrap();
        assert_eq!(page.hits.len(), 4);
        assert!(!texts(&page).contains("秘密"));
    }

    // 「按未授权的项目过滤」「不存在的项目」：同一个错误；「已授权项目里没有命中」：空结果
    #[test]
    fn unauthorized_and_unknown_projects_give_the_same_error_but_an_authorized_miss_is_empty() {
        let (_d, mut conn) = two_projects("access_filter");
        set_project_access(&mut conn, "/p/x", true, 1).unwrap();
        let by = |p: &str| SearchFilter { project_path: Some(p.into()), ..Default::default() };
        let err_text = |r: Result<SearchPage, StoreError>| match r {
            Err(StoreError::NotAuthorized) => StoreError::NotAuthorized.to_string(),
            other => panic!("应返回未授权错误: {:?}", other.map(|p| p.hits.len())),
        };
        let e1 = err_text(search(&conn, "共同词", &by("/p/y"), SearchOrder::Newest, first_page()));
        let e2 = err_text(list(&conn, &by("/p/y"), SearchOrder::Newest, first_page()));
        let e3 = err_text(search(&conn, "共同词", &by("/p/not-there"), SearchOrder::Newest, first_page()));
        let e4 = err_text(list(&conn, &by("/p/not-there"), SearchOrder::Newest, first_page()));
        assert!(e1 == e2 && e2 == e3 && e3 == e4);
        assert!(!e1.contains("/p/"), "错误不回显路径");
        // 空串、没有项目路径的会话：同样是未授权
        assert!(matches!(list(&conn, &by(""), SearchOrder::Newest, first_page()), Err(StoreError::NotAuthorized)));
        // 已授权、没有命中：空结果
        let page = search(&conn, "查不到的词语", &by("/p/x"), SearchOrder::Newest, first_page()).unwrap();
        assert!(page.hits.is_empty() && page.next_offset.is_none());
        // 对照：授权后按 Y 过滤能查到
        set_project_access(&mut conn, "/p/y", true, 2).unwrap();
        assert_eq!(search(&conn, "共同词", &by("/p/y"), SearchOrder::Newest, first_page()).unwrap().hits.len(), 4);
    }

    // 「没有项目路径的会话」：所有项目都授权之后仍不出现
    #[test]
    fn sessions_without_a_project_never_appear() {
        let (_d, mut conn) = two_projects("access_null_project");
        set_project_access(&mut conn, "/p/x", true, 1).unwrap();
        set_project_access(&mut conn, "/p/y", true, 1).unwrap();
        let page = search(&conn, "共同词", &word_filter(), SearchOrder::Newest, first_page()).unwrap();
        assert!(!texts(&page).contains("没有项目的会话"));
        assert!(page.hits.iter().all(|h| h.project_path.is_some()));
        let page = list(&conn, &word_filter(), SearchOrder::Newest, first_page()).unwrap();
        assert!(!texts(&page).contains("无项目") && !texts(&page).contains("没有项目"));
        // 对照：不带授权的查询看得到它
        let raw = unscoped::search(&conn, "共同词", &word_filter(), SearchOrder::Newest, first_page()).unwrap();
        assert!(texts(&raw).contains("没有项目的会话"));
    }

    // 审查 F3：授权层的结果顺序不受未授权内容影响（不用全库词频的 bm25）
    #[test]
    fn result_order_does_not_depend_on_unauthorized_content() {
        let dir = TempDir::new("access_no_bm25_side_channel");
        let mut conn = schema::open(&dir.db()).unwrap();
        let x = add_session(&conn, "x.jsonl", "claude_code", "/p/x");
        let y = add_session(&conn, "y.jsonl", "claude_code", "/p/y");
        add_turn(&conn, x, 0, 1, Some(100), "alphaword alphaword alphaword gammaword", true);
        add_turn(&conn, x, 1, 2, Some(200), "alphaword gammaword gammaword gammaword", true);
        sync(&mut conn);
        set_project_access(&mut conn, "/p/x", true, 1).unwrap();
        let ask = |conn: &Connection, order| labels(&search(conn, "alphaword gammaword", &word_filter(), order, first_page()).unwrap());
        let before = ask(&conn, SearchOrder::Relevance);
        for i in 0..30 {
            add_turn(&conn, y, i, 10 + i, Some(300 + i), "gammaword gammaword", true);
        }
        sync(&mut conn);
        let after = ask(&conn, SearchOrder::Relevance);
        assert_eq!(before, after, "未授权内容不应改变已授权结果的顺序");
        assert_eq!(after, ask(&conn, SearchOrder::Newest), "授权层的相关度排序按从新到旧");
        assert_eq!(after, ["x.jsonl:turn:1", "x.jsonl:turn:0"]);
    }

    // 「与不带授权的查询一致」「差别恰好是未归属会话」
    #[test]
    fn scoped_queries_match_unscoped_ones_except_for_unattributed_sessions() {
        let (_d, mut conn) = two_projects("access_equivalence");
        set_project_access(&mut conn, "/p/x", true, 1).unwrap();
        set_project_access(&mut conn, "/p/y", true, 1).unwrap();
        let unattributed = |label: &String| label.starts_with("n.jsonl");
        for order in [SearchOrder::Relevance, SearchOrder::Newest, SearchOrder::Oldest] {
            for kinds in [UnitKinds::Both, UnitKinds::Turns, UnitKinds::Actions] {
                let f = SearchFilter { kinds, ..Default::default() };
                let s = labels(&search(&conn, "共同词", &f, order, first_page()).unwrap());
                // 授权层没有相关度排序：`Relevance` 与 `Newest` 一样
                let u_order = if order == SearchOrder::Relevance { SearchOrder::Newest } else { order };
                let u = labels(&unscoped::search(&conn, "共同词", &f, u_order, first_page()).unwrap());
                let l = labels(&list(&conn, &f, order, first_page()).unwrap());
                let ul = labels(&unscoped::list(&conn, &f, order, first_page()).unwrap());
                let strip = |v: Vec<String>| v.into_iter().filter(|x| !unattributed(x)).collect::<Vec<_>>();
                assert_eq!(s, strip(u.clone()), "search {:?} {:?}", order, kinds);
                assert_eq!(l, strip(ul.clone()), "list {:?} {:?}", order, kinds);
                assert!(ul.iter().any(unattributed), "对照：不带授权的结构化查询看得到未归属会话");
            }
        }
        // 去掉未归属会话之后，两者完全一致（含分页位置）
        conn.execute("DELETE FROM sessions WHERE project_path IS NULL", []).unwrap();
        for limit in [1u32, 3, 100] {
            let mut offset = 0;
            loop {
                let page = Page { offset, limit };
                let a = list(&conn, &word_filter(), SearchOrder::Oldest, page).unwrap();
                let b = unscoped::list(&conn, &word_filter(), SearchOrder::Oldest, page).unwrap();
                assert_eq!(a, b);
                match a.next_offset {
                    Some(n) => offset = n,
                    None => break,
                }
            }
        }
    }

    // 「按文件过滤」：未授权项目里触达同一文件的动作和轮次不出现
    #[test]
    fn file_filter_does_not_reach_unauthorized_projects() {
        let (_d, mut conn) = two_projects("access_file");
        set_project_access(&mut conn, "/p/x", true, 1).unwrap();
        let f = SearchFilter { file_path: Some("src/shared.rs".into()), ..Default::default() };
        let page = list(&conn, &f, SearchOrder::Oldest, first_page()).unwrap();
        assert_eq!(page.hits.len(), 8);
        assert!(page.hits.iter().all(|h| h.source_path == "x.jsonl"));
        let page = search(&conn, "ok", &f, SearchOrder::Oldest, first_page()).unwrap();
        assert!(page.hits.iter().all(|h| h.source_path == "x.jsonl") && !page.hits.is_empty());
        set_project_access(&mut conn, "/p/y", true, 2).unwrap();
        let page = list(&conn, &f, SearchOrder::Oldest, first_page()).unwrap();
        assert!(page.hits.iter().any(|h| h.source_path == "y.jsonl"), "对照：授权后看得到 Y");
    }

    // 「翻页」：未授权内容夹在已授权内容之间，翻页不重不漏，下一页位置不透露被过滤的条数
    #[test]
    fn paging_skips_unauthorized_rows_without_gaps_or_leaks() {
        let (_d, mut conn) = two_projects("access_paging");
        set_project_access(&mut conn, "/p/x", true, 1).unwrap();
        let full = labels(&list(&conn, &word_filter(), SearchOrder::Oldest, first_page()).unwrap());
        assert_eq!(full.len(), 8);
        let mut walked = Vec::new();
        let mut offsets = Vec::new();
        let mut offset = 0;
        loop {
            let page = list(&conn, &word_filter(), SearchOrder::Oldest, Page { offset, limit: 3 }).unwrap();
            assert!(page.hits.iter().all(|h| h.project_path.as_deref() == Some("/p/x")));
            walked.extend(labels(&page));
            match page.next_offset {
                Some(n) => {
                    offsets.push(n);
                    offset = n;
                }
                None => break,
            }
        }
        assert_eq!(walked, full, "不重不漏");
        assert_eq!(offsets, vec![3, 6], "位置只按已授权的行数前进");
    }

    // 「路径写法变体」：分隔符、反斜杠的写法规范化后是同一项目；大小写不同、Unix 路径的首尾空白仍是另一项目
    #[test]
    fn path_variants_of_an_authorized_project_are_the_same_project_unless_case_differs() {
        let (_d, mut conn) = two_projects("access_variants");
        set_project_access(&mut conn, "/p/x", true, 1).unwrap();
        for variant in ["/p/x/", "/p//x", "\\p\\x"] {
            let f = SearchFilter { project_path: Some(variant.into()), ..Default::default() };
            assert!(list(&conn, &f, SearchOrder::Newest, first_page()).is_ok(), "{:?} 同一项目", variant);
        }
        for variant in ["/P/x", " /p/x", "/p/x "] {
            let f = SearchFilter { project_path: Some(variant.into()), ..Default::default() };
            assert!(matches!(list(&conn, &f, SearchOrder::Newest, first_page()), Err(StoreError::NotAuthorized)), "{variant:?} 是另一项目");
        }
    }

    // 「复制来的轮次」：X 的会话里复制自 Y 的轮次，Y 的原件是有效份，X 里看不到
    #[test]
    fn a_copy_of_an_unauthorized_turn_is_not_visible_through_an_authorized_project() {
        let dir = TempDir::new("access_copy");
        let mut conn = schema::open(&dir.db()).unwrap();
        let y = add_session(&conn, "y.jsonl", "claude_code", "/p/y");
        add_turn(&conn, y, 0, 1, Some(1000), "来自Y的内容 独有词汇", true);
        let x = add_session(&conn, "x.jsonl", "claude_code", "/p/x");
        add_turn(&conn, x, 0, 1, Some(1000), "来自Y的内容 独有词汇", false);
        add_turn(&conn, x, 1, 2, Some(2000), "X 自己的内容", true);
        sync(&mut conn);
        set_project_access(&mut conn, "/p/x", true, 1).unwrap();
        let page = search(&conn, "独有词汇", &word_filter(), SearchOrder::Newest, first_page()).unwrap();
        assert!(page.hits.is_empty(), "有效份属于未授权的 Y");
        set_project_access(&mut conn, "/p/y", true, 2).unwrap();
        let page = search(&conn, "独有词汇", &word_filter(), SearchOrder::Newest, first_page()).unwrap();
        assert_eq!(labels(&page), ["y.jsonl:turn:0"], "对照：授权 Y 后只有原件");
    }

    // 「授权表读不出来」：报错，不退化成不带授权的结果
    #[test]
    fn scoped_queries_fail_without_the_grant_table() {
        let (_d, conn) = two_projects("access_no_table");
        conn.execute_batch("DROP TABLE project_access").unwrap();
        assert!(search(&conn, "共同词", &word_filter(), SearchOrder::Newest, first_page()).is_err());
        assert!(list(&conn, &word_filter(), SearchOrder::Newest, first_page()).is_err());
        let f = SearchFilter { project_path: Some("/p/x".into()), ..Default::default() };
        assert!(list(&conn, &f, SearchOrder::Newest, first_page()).is_err());
    }

    // 授权检查和查询在同一个读事务里：检查之后、查询之前另一个连接撤销，这一次调用看到的仍是同一份快照；
    // 下一次调用现读，立即生效
    #[test]
    fn check_and_query_share_one_snapshot() {
        let (d, mut conn) = two_projects("access_snapshot");
        set_project_access(&mut conn, "/p/x", true, 1).unwrap();
        let mut other = schema::open(&d.db()).unwrap();
        let f = SearchFilter { project_path: Some("/p/x".into()), ..Default::default() };
        let seen = scoped(&conn, &f, |c| {
            // 检查已经通过；此时另一个连接撤销授权
            set_project_access(&mut other, "/p/x", false, 2).unwrap();
            list_in(c, &f, SearchOrder::Newest, first_page(), Scope::Authorized)
        })
        .unwrap();
        assert_eq!(seen.hits.len(), 8, "同一份快照：撤销落在检查与查询之间时，这一次仍按检查时的授权");
        assert!(matches!(list(&conn, &f, SearchOrder::Newest, first_page()), Err(StoreError::NotAuthorized)), "下一次调用立即生效");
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

#[cfg(test)]
mod key_tests {
    use super::*;
    use crate::store::grants::set_project_access;
    use crate::store::schema;
    use crate::store::search::tests::{add_action, add_session, add_turn, sync};
    use crate::store::test_util::{add_session_row, TempDir};

    fn db(name: &str) -> (TempDir, Connection) {
        let dir = TempDir::new(name);
        let conn = schema::open(&dir.db()).unwrap();
        (dir, conn)
    }

    /// 同一项目的两种写法（一个 Windows 写法，一个小写正斜杠），各有一个对同一文件的写入；
    /// 另有一个未授权项目 `/p/other`，也写了同一文件的同名路径（另一种写法）。
    fn two_spellings(conn: &mut Connection) {
        let a = add_session(conn, "a.jsonl", "claude_code", "C:\\Work\\Demo");
        let at = add_turn(conn, a, 0, 1, Some(1000), "qa", true);
        add_action(conn, at, 0, 2, Some(1100), "Edit", "{}", "ok", &["C:\\Work\\Demo\\o1.txt"]);
        let b = add_session(conn, "b.jsonl", "claude_code", "c:/work/demo");
        let bt = add_turn(conn, b, 0, 1, Some(2000), "qb", true);
        add_action(conn, bt, 0, 2, Some(2100), "Edit", "{}", "ok", &["c:/work/demo/o1.txt"]);
        let g = add_session(conn, "g.jsonl", "claude_code", "/p/other");
        let gt = add_turn(conn, g, 0, 1, Some(3000), "qg", true);
        add_action(conn, gt, 0, 2, Some(3100), "Edit", "{}", "ok", &["C:\\Work\\Demo\\o1.txt"]);
        sync(conn);
    }

    // 授权后，项目的任一写法都能查到两个会话的触达
    #[test]
    fn a_grant_under_one_spelling_covers_every_spelling_of_the_project() {
        let (_d, mut conn) = db("keys_spelling");
        two_spellings(&mut conn);
        set_project_access(&mut conn, "C:/Work/Demo", true, 1).unwrap();
        for spelling in ["C:\\Work\\Demo", "c:/work/demo", "C:/Work/Demo/"] {
            assert!(is_project_allowed(&conn, spelling).unwrap(), "{spelling}");
            for file in ["C:\\Work\\Demo\\o1.txt", "c:/work/demo/o1.txt"] {
                let page = file_history(&conn, spelling, file, false, true, Page::first(20)).unwrap();
                assert_eq!(page.touches.len(), 2, "项目写法 {spelling}，文件写法 {file}");
            }
        }
    }

    // 未授权的项目，经任一写法都看不到
    #[test]
    fn an_ungranted_project_is_invisible_under_every_spelling() {
        let (_d, mut conn) = db("keys_ungranted");
        two_spellings(&mut conn);
        set_project_access(&mut conn, "C:/Work/Demo", true, 1).unwrap();
        for spelling in ["/p/other", "/P/OTHER", "/p/other/"] {
            assert!(!is_project_allowed(&conn, spelling).unwrap(), "{spelling}");
            let r = file_history(&conn, spelling, "C:\\Work\\Demo\\o1.txt", false, true, Page::first(20));
            assert!(matches!(r, Err(StoreError::NotAuthorized)), "{spelling}: {r:?}");
        }
    }

    // 只列授权的项目，会话数按键合并（两种写法算一个项目）
    #[test]
    fn the_authorized_list_counts_sessions_by_key() {
        let (_d, mut conn) = db("keys_list_count");
        two_spellings(&mut conn);
        set_project_access(&mut conn, "C:/Work/Demo", true, 1).unwrap();
        let listed = list_authorized_projects(&conn).unwrap();
        assert_eq!(listed.len(), 1, "{listed:?}");
        assert_eq!(listed[0].session_count, 2, "两个会话都算在这个项目上");
    }

    // 结构化查询：项目过滤与文件过滤按键；未授权的项目过滤报 NotAuthorized，不带过滤时不出现其内容
    #[test]
    fn structured_queries_filter_by_key_and_hide_ungranted() {
        let (_d, mut conn) = db("keys_list");
        two_spellings(&mut conn);
        set_project_access(&mut conn, "C:/Work/Demo", true, 1).unwrap();
        let by = |p: &str| SearchFilter { project_path: Some(p.into()), ..Default::default() };
        for spelling in ["C:\\Work\\Demo", "c:/work/demo"] {
            let page = list(&conn, &by(spelling), SearchOrder::Oldest, Page::first(50)).unwrap();
            assert!(!page.hits.is_empty(), "{spelling}");
        }
        assert!(matches!(list(&conn, &by("/p/other"), SearchOrder::Oldest, Page::first(50)), Err(StoreError::NotAuthorized)));
        let all = list(&conn, &SearchFilter::default(), SearchOrder::Oldest, Page::first(50)).unwrap();
        assert!(all.hits.iter().all(|h| h.project_path.as_deref() != Some("/p/other")), "{all:?}");
        // 文件过滤按键：另一种写法也命中，未授权项目的同名文件不出现
        let f = SearchFilter { file_path: Some("c:/work/demo/o1.txt".into()), ..Default::default() };
        let page = list(&conn, &f, SearchOrder::Oldest, Page::first(50)).unwrap();
        assert!(!page.hits.is_empty(), "文件过滤按键");
        assert!(page.hits.iter().all(|h| h.project_path.as_deref() != Some("/p/other")), "{page:?}");
    }

    // 项目会话：跨来源（这里两种写法、同一项目）按开始时间从新到旧，不含别的项目；未授权报 NotAuthorized
    #[test]
    fn project_sessions_lists_every_spelling_newest_first() {
        let (_d, mut conn) = db("keys_sessions");
        add_session_row(&conn, 1, Some("C:\\Work\\Demo"), Some(100), Some(110));
        add_session_row(&conn, 2, Some("c:/work/demo"), Some(300), Some(310));
        add_session_row(&conn, 3, Some("/p/other"), Some(200), Some(210));
        set_project_access(&mut conn, "C:/Work/Demo", true, 1).unwrap();
        let page = project_sessions(&conn, "c:\\work\\demo", Page::first(20)).unwrap();
        let ids: Vec<&str> = page.sessions.iter().map(|s| s.session_id.as_str()).collect();
        assert_eq!(ids, ["s2", "s1"], "两种写法的会话都在，新的在前，/p/other 不在");
        assert!(page.next_offset.is_none());
        assert!(matches!(project_sessions(&conn, "/p/other", Page::first(20)), Err(StoreError::NotAuthorized)));
    }

    // 串联文件：跨项目，只含已授权项目的触达；两种写法同一批
    #[test]
    fn file_trail_is_across_projects_but_only_authorized() {
        let (_d, mut conn) = db("keys_trail");
        two_spellings(&mut conn);
        set_project_access(&mut conn, "C:/Work/Demo", true, 1).unwrap();
        for spelling in ["C:\\Work\\Demo\\o1.txt", "c:/work/demo/o1.txt"] {
            let page = file_trail(&conn, spelling, false, true, Page::first(20)).unwrap();
            assert_eq!(page.touches.len(), 2, "只有授权项目的两条：{spelling}");
        }
        // 授权 /p/other 之后，同一文件多一条（它的会话也在）
        set_project_access(&mut conn, "/p/other", true, 2).unwrap();
        assert_eq!(file_trail(&conn, "C:/Work/Demo/o1.txt", false, true, Page::first(20)).unwrap().touches.len(), 3);
    }

    // 时间段内的项目活动：只含时间范围内的动作（半开区间）；别的项目和未授权的不计
    #[test]
    fn project_activity_between_is_bounded_by_time_and_project() {
        let (_d, mut conn) = db("keys_activity");
        two_spellings(&mut conn);
        set_project_access(&mut conn, "C:/Work/Demo", true, 1).unwrap();
        // 动作时间：Demo 1100、2100；/p/other 3100
        let page = project_activity_between(&conn, "c:/work/demo", 1000, 2500, Page::first(20)).unwrap();
        assert_eq!(page.hits.len(), 2, "{page:?}");
        assert!(page.hits.iter().all(|h| h.project_path.as_deref() != Some("/p/other")));
        let narrow = project_activity_between(&conn, "C:/Work/Demo", 1000, 2000, Page::first(20)).unwrap();
        assert_eq!(narrow.hits.len(), 1, "半开区间：2000 不含");
        assert!(matches!(project_activity_between(&conn, "/p/other", 0, 9999, Page::first(20)), Err(StoreError::NotAuthorized)));
    }

    // 安全审查 N5：会话的解析路径属于未授权项目，手动指定到已授权项目后，输出的项目路径是已授权的那个，
    // 不把原来的未授权路径带出来
    #[test]
    fn a_reassigned_session_does_not_leak_its_parsed_project() {
        let (_d, mut conn) = db("keys_leak");
        add_session(&conn, "a.jsonl", "claude_code", "/clients/secret");
        let sid = "sid-a.jsonl";
        let at = add_turn(&conn, conn.query_row("SELECT id FROM sessions", [], |r| r.get::<_, i64>(0)).unwrap(), 0, 1, Some(1000), "q", true);
        add_action(&conn, at, 0, 2, Some(1100), "Edit", "{}", "ok", &["/p/alpha/x.txt"]);
        sync(&mut conn);
        crate::store::assign::assign_session_project(&conn, "claude_code", sid, "a.jsonl", "/p/alpha", 1).unwrap();
        set_project_access(&mut conn, "/p/alpha", true, 1).unwrap();
        let page = file_history(&conn, "/p/alpha", "/p/alpha/x.txt", false, true, Page::first(20)).unwrap();
        assert_eq!(page.touches.len(), 1);
        assert_eq!(page.touches[0].project_path.as_deref(), Some("/p/alpha"), "不输出解析时的未授权路径");
        let read = read_session(&conn, "claude_code", sid, None, 0, 5, ReadCaps { field_chars: 1500, short_chars: 500, max_actions: 8 }).unwrap();
        assert_eq!(read.session.project_path.as_deref(), Some("/p/alpha"));
    }
}
