//! 采集：把解析器输出的会话写进库（design.md D4–D6）。

use rusqlite::{params, Transaction};
use serde::Serialize;

use super::StoreError;
use crate::trace::model::{ParseStatus, TraceSession};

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
    tx.execute(
        "INSERT INTO sessions (file_id, source, source_session_id,
            parent_session_id, parent_tool_call_id, parent_agent_id, parent_agent_type,
            project_path, git_branch, title, started_at_ms, ended_at_ms,
            models, observed_session_ids, diagnostics, status_kind, status_reason, schema_version, source_path)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)",
        params![
            file_id,
            source,
            s.source_session_id,
            parent.map(|p| &p.session_id),
            parent.and_then(|p| p.tool_call_id.as_ref()),
            parent.and_then(|p| p.agent_id.as_ref()),
            parent.and_then(|p| p.agent_type.as_ref()),
            s.project_path,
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
        tx.prepare_cached("INSERT INTO file_touches (action_id, idx, path, access) VALUES (?1, ?2, ?3, ?4)")?;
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
                touch_stmt.execute(params![action_id, fi as i64, t.path, enum_str(&t.access)])?;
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
            assert_eq!(&back, s, "{}", s.source_ref.path);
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

    #[test]
    fn is_copy_rule() {
        assert!(!is_copy(None, "a"));
        assert!(!is_copy(Some("a"), "a"));
        assert!(is_copy(Some("b"), "a"));
    }
}
