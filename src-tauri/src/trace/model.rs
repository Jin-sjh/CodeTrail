//! 统一 Trace 数据模型（design.md D2）。
//!
//! 这是 N2（入库）、N4（Cursor）、N5（串联）、N7（MCP）共用的契约。字段级说明、
//! 兼容规则和跨文件去重规则见 `.viberigor/artifacts/project/architecture/trace-schema.md`，
//! 改这里的类型时同时改那份文档。
//!
//! 空值规则：`Option` 字段来源里没有就是 `None`，序列化为 `null`，不用默认值顶替；
//! `Vec` 为空表示“零个”。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// 模型的 schema 版本。删除、改名、改变字段含义或类型时加 1；
/// 新增可选字段或新增枚举值不变。
pub const SCHEMA_VERSION: u32 = 1;

/// 一个来源会话文件的解析结果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TraceSession {
    pub schema_version: u32,
    pub parser: ParserInfo,
    pub source: SourceKind,
    /// 来源里的会话标识。Claude Code 取文件名主干
    pub source_session_id: String,
    /// 文件中出现过的全部会话标识，按首次出现排序。续接或分叉的会话会带着原会话的标识
    pub observed_session_ids: Vec<String>,
    /// 会话的项目路径，原样字符串，不规范化
    pub project_path: Option<String>,
    pub git_branch: Option<String>,
    pub title: Option<String>,
    pub started_at_ms: Option<i64>,
    pub ended_at_ms: Option<i64>,
    /// 子 agent 会话指向父会话的链接；主会话为空
    pub parent: Option<ParentLink>,
    /// 出现过的模型名，去重，保持首次出现顺序
    pub models: Vec<String>,
    pub turns: Vec<Turn>,
    pub status: ParseStatus,
    pub diagnostics: Diagnostics,
    /// 来源文件；`line` 为空
    pub source_ref: SourceRef,
}

/// 产生这份结果的解析器。解析规则变化时 `version` 加 1，供下游判断是否需要重新解析。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParserInfo {
    pub name: String,
    pub version: u32,
}

/// 数据来源的稳定标识。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    ClaudeCode,
    /// 读到本版本不认识的来源时落在这里
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParentLink {
    pub session_id: String,
    /// 父会话里发起这个子 agent 的那次调用
    pub tool_call_id: Option<String>,
    pub agent_id: Option<String>,
    pub agent_type: Option<String>,
}

/// 解析的完整程度。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ParseStatus {
    Full,
    /// 文件无法识别成对话：只有会话层的元信息，`turns` 为空
    MetadataOnly { reason: String },
}

/// 指回来源文件的位置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceRef {
    pub path: String,
    /// 从 1 起的行号
    pub line: Option<u32>,
}

/// 一轮：一次输入，加上它引出的助手文本和动作。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    /// 会话内从 0 起
    pub index: u32,
    pub kind: TurnKind,
    /// 开启本轮的来源记录的标识；`implicit` 轮为空。跨文件去重键是 `(source, record_id)`
    pub record_id: Option<String>,
    /// 开启本轮的记录自带的会话标识。与所在会话不同，说明这一轮是从别的会话复制来的历史
    pub origin_session_id: Option<String>,
    pub started_at_ms: Option<i64>,
    pub ended_at_ms: Option<i64>,
    pub user_text: Option<String>,
    pub image_count: u32,
    pub assistant_text: Option<String>,
    pub actions: Vec<Action>,
    pub source_ref: SourceRef,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnKind {
    /// 用户输入的普通消息
    User,
    /// 用户输入的斜杠命令
    Command,
    /// 上下文压缩后的摘要
    CompactSummary,
    /// 第一个输入之前就出现的助手内容
    Implicit,
    #[serde(other)]
    Other,
}

/// 一次工具调用及其结果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Action {
    /// 来源里的调用标识。跨文件去重键是 `(source, call_id)`
    pub call_id: String,
    /// 调用所在来源记录的标识
    pub record_id: Option<String>,
    pub origin_session_id: Option<String>,
    pub kind: ActionKind,
    /// 来源里的原始工具名
    pub tool_name: String,
    /// 原始参数
    pub input: Value,
    /// 结果的文本部分；没有结果为空
    pub output: Option<String>,
    /// 结果里有图片等非文本块（这部分不进 `output`）
    pub output_has_non_text: bool,
    /// 来源没有标明成败时为空
    pub is_error: Option<bool>,
    pub started_at_ms: Option<i64>,
    pub completed_at_ms: Option<i64>,
    pub file_touches: Vec<FileTouch>,
    pub source_ref: SourceRef,
}

/// 动作类型，封闭枚举。来源里的工具名保留在 `Action::tool_name`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionKind {
    Read,
    Write,
    Edit,
    Command,
    Search,
    Mcp,
    Subagent,
    /// 不认识的工具，以及读到本版本不认识的类型值时落在这里
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileTouch {
    /// 来源里的路径，原样字符串
    pub path: String,
    pub access: FileAccess,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileAccess {
    Read,
    Write,
}

/// 解析过程中的计数。每一项的含义见 design.md D3、D4。
/// 读取时缺少的计数当作 0，所以以后新增计数不影响读取旧版本写出的 JSON。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Diagnostics {
    pub lines_total: u32,
    pub lines_invalid_json: u32,
    /// 同一文件内记录标识重复
    pub records_duplicate: u32,
    /// 同一文件内调用标识重复
    pub actions_duplicate: u32,
    /// 同一调用的第二条及以后的结果
    pub results_duplicate: u32,
    pub results_without_call: u32,
    /// 没有调用标识的工具调用。它没有全局身份，不产生动作
    pub actions_without_id: u32,
    pub records_unknown_type: BTreeMap<String, u32>,
    /// 已知、与对话无关的记录类型
    pub records_ignored_type: u32,
    /// 系统注入的记录
    pub records_meta: u32,
    /// 不是人工输入的“输入类”记录，按开头标记计数
    pub records_non_human_input: BTreeMap<String, u32>,
    pub records_sidechain_in_main: u32,
    pub timestamps_missing: u32,
    pub timestamps_invalid: u32,
}

impl TraceSession {
    /// 一个还没有任何内容的会话：版本号已填，其余为空。
    pub fn new(
        source: SourceKind,
        parser: ParserInfo,
        source_session_id: String,
        source_path: String,
    ) -> Self {
        TraceSession {
            schema_version: SCHEMA_VERSION,
            parser,
            source,
            source_session_id,
            observed_session_ids: Vec::new(),
            project_path: None,
            git_branch: None,
            title: None,
            started_at_ms: None,
            ended_at_ms: None,
            parent: None,
            models: Vec::new(),
            turns: Vec::new(),
            status: ParseStatus::Full,
            diagnostics: Diagnostics::default(),
            source_ref: SourceRef { path: source_path, line: None },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> TraceSession {
        let mut session = TraceSession::new(
            SourceKind::ClaudeCode,
            ParserInfo { name: "claude-code".to_string(), version: 1 },
            "s-demo".to_string(),
            "/home/demo/.claude/projects/p/s-demo.jsonl".to_string(),
        );
        session.turns.push(Turn {
            index: 0,
            kind: TurnKind::CompactSummary,
            record_id: Some("r-1".to_string()),
            origin_session_id: Some("s-demo".to_string()),
            started_at_ms: Some(1_767_323_045_678),
            ended_at_ms: None,
            user_text: Some("hello".to_string()),
            image_count: 0,
            assistant_text: None,
            actions: vec![Action {
                call_id: "call-1".to_string(),
                record_id: Some("r-2".to_string()),
                origin_session_id: Some("s-demo".to_string()),
                kind: ActionKind::Edit,
                tool_name: "Edit".to_string(),
                input: json!({ "file_path": "/home/demo/proj/a.rs" }),
                output: None,
                output_has_non_text: false,
                is_error: None,
                started_at_ms: None,
                completed_at_ms: None,
                file_touches: vec![FileTouch {
                    path: "/home/demo/proj/a.rs".to_string(),
                    access: FileAccess::Write,
                }],
                source_ref: SourceRef {
                    path: "/home/demo/.claude/projects/p/s-demo.jsonl".to_string(),
                    line: Some(7),
                },
            }],
            source_ref: SourceRef {
                path: "/home/demo/.claude/projects/p/s-demo.jsonl".to_string(),
                line: Some(6),
            },
        });
        session
    }

    // 规格 trace-model「序列化结果含版本号」
    #[test]
    fn serialized_session_carries_schema_and_parser_version() {
        let value = serde_json::to_value(sample()).unwrap();
        assert_eq!(SCHEMA_VERSION, 1);
        assert_eq!(value["schema_version"], json!(SCHEMA_VERSION));
        assert_eq!(value["parser"], json!({ "name": "claude-code", "version": 1 }));
        assert_eq!(value["source"], json!("claude_code"));
    }

    // 规格 trace-model「来源未提供分支与成败」
    #[test]
    fn missing_fields_serialize_as_null_not_defaults() {
        let value = serde_json::to_value(sample()).unwrap();
        // 键必须存在且为 null：缺键和 null 对下游不是一回事
        let session = value.as_object().unwrap();
        for key in ["project_path", "git_branch", "title", "started_at_ms", "ended_at_ms", "parent"] {
            assert_eq!(session.get(key), Some(&Value::Null), "session.{key}");
        }
        let action = value["turns"][0]["actions"][0].as_object().unwrap();
        for key in ["output", "is_error", "started_at_ms", "completed_at_ms"] {
            assert_eq!(action.get(key), Some(&Value::Null), "action.{key}");
        }
        assert_eq!(value["source_ref"]["line"], Value::Null);
    }

    #[test]
    fn enums_serialize_as_stable_snake_case_ids() {
        let value = serde_json::to_value(sample()).unwrap();
        assert_eq!(value["status"], json!({ "kind": "full" }));
        assert_eq!(value["turns"][0]["kind"], json!("compact_summary"));
        assert_eq!(value["turns"][0]["actions"][0]["kind"], json!("edit"));
        assert_eq!(
            value["turns"][0]["actions"][0]["file_touches"][0],
            json!({ "path": "/home/demo/proj/a.rs", "access": "write" })
        );
        assert_eq!(
            serde_json::to_value(ParseStatus::MetadataOnly { reason: "empty".to_string() }).unwrap(),
            json!({ "kind": "metadata_only", "reason": "empty" })
        );
        assert_eq!(serde_json::to_value(ActionKind::Subagent).unwrap(), json!("subagent"));
        assert_eq!(serde_json::to_value(ActionKind::Other).unwrap(), json!("other"));
    }

    #[test]
    fn json_round_trip_preserves_the_session() {
        let session = sample();
        let text = serde_json::to_string(&session).unwrap();
        let back: TraceSession = serde_json::from_str(&text).unwrap();
        assert_eq!(back, session);
    }

    #[test]
    fn reads_json_written_before_a_counter_was_added() {
        let mut value = serde_json::to_value(sample()).unwrap();
        let diagnostics = value["diagnostics"].as_object_mut().unwrap();
        assert!(diagnostics.remove("actions_without_id").is_some());
        assert!(diagnostics.remove("records_non_human_input").is_some());
        let session: TraceSession = serde_json::from_value(value).expect("缺少的计数应当读成 0");
        assert_eq!(session.diagnostics, Diagnostics::default());
    }

    // 规格 trace-model「读取较新版本写出的 JSON」
    #[test]
    fn reads_json_from_a_newer_writer() {
        let mut value = serde_json::to_value(sample()).unwrap();
        // 较新的版本加了字段
        value["added_at_session_level"] = json!({ "x": 1 });
        value["parser"]["build"] = json!("abc");
        value["diagnostics"]["records_added_later"] = json!(3);
        value["turns"][0]["parent_record_id"] = json!("r-0");
        value["turns"][0]["actions"][0]["cost"] = json!(0.5);
        value["turns"][0]["actions"][0]["file_touches"][0]["lines"] = json!(12);
        // 较新的版本加了枚举值
        value["source"] = json!("cursor");
        value["turns"][0]["kind"] = json!("scheduled");
        value["turns"][0]["actions"][0]["kind"] = json!("browse");

        let session: TraceSession = serde_json::from_value(value).expect("未知字段和枚举值不应报错");

        assert_eq!(session.source, SourceKind::Other);
        assert_eq!(session.turns[0].kind, TurnKind::Other);
        assert_eq!(session.turns[0].actions[0].kind, ActionKind::Other);
        // 认识的部分不受影响
        assert_eq!(session.schema_version, 1);
        assert_eq!(session.turns[0].actions[0].tool_name, "Edit");
        assert_eq!(session.turns[0].actions[0].file_touches[0].access, FileAccess::Write);
    }
}
