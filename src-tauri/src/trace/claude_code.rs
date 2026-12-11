//! 把 Claude Code 的本地会话记录解析成统一 Trace 模型（design.md D3–D8）。
//!
//! 只读：这里的函数不写任何文件。记录格式不是公开契约，所以不认识的内容一律计数后跳过，
//! 不中断解析。改动分类规则、工具到类型的映射或文件触达规则时，把 `PARSER_VERSION` 加 1。

use super::model::{
    Action, ActionKind, FileTouch, ParserInfo, SourceKind, SourceRef, TraceSession, Turn, TurnKind,
};
use super::time::{parse_timestamp_ms, TimestampParse};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

pub const PARSER_NAME: &str = "claude-code";
pub const PARSER_VERSION: u32 = 1;

/// 一个会话文件是主会话还是子 agent 的记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionKind {
    Main,
    Subagent {
        parent_session_id: String,
        meta_path: Option<PathBuf>,
    },
}

/// 以这些标记开头的“输入类”记录是用户输入的斜杠命令。
const COMMAND_MARKERS: &[&str] = &["<command-name>", "<command-message>"];

/// 以这些标记开头的“输入类”记录不是人工输入，不开始轮次。
/// 新出现的标记不在这里时会被当成普通输入（design.md Risks）。
const NON_HUMAN_MARKERS: &[&str] = &[
    "<task-notification>",
    "<system-reminder>",
    "<local-command-stdout>",
    "<local-command-caveat>",
    "[Request interrupted",
];

/// 已知、与对话无关的记录类型（2026-12-11 核查到的全部非对话类型）。
/// 不在这里、也不是对话或标题的类型，按类型名计入 `records_unknown_type`。
const IGNORED_TYPES: &[&str] = &[
    "agent-name",
    "api-request",
    "api-request-blob",
    "api-request-shape",
    "artifact-autoreact-ledger",
    "artifact-comment-monitor",
    "atis-latch",
    "attachment",
    "cost-state",
    "denial-counts",
    "file-history-delta",
    "file-history-snapshot",
    "frame-link",
    "isolation-latch",
    "last-prompt",
    "mode",
    "queue-operation",
    "relocated",
    "session-owner",
    "system",
    "tools-used",
];

/// 解析一个会话文件。只有文件无法读取时才返回错误；内容上的问题都进诊断。
pub fn parse_session_file(path: &Path, kind: &SessionKind) -> io::Result<TraceSession> {
    let bytes = std::fs::read(path)?;
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut parser = Parser::new(
        stem,
        path.to_string_lossy().into_owned(),
        matches!(kind, SessionKind::Main),
    );
    let mut lines: Vec<&[u8]> = bytes.split(|byte| *byte == b'\n').collect();
    // 文件以换行结尾时，最后一段是空的，不算一行
    if lines.last().is_some_and(|last| last.is_empty()) {
        lines.pop();
    }
    for (index, raw) in lines.iter().enumerate() {
        parser.line(index as u32 + 1, raw);
    }
    Ok(parser.finish())
}

/// 正在处理的那条记录里，轮次和动作都要用到的几个值。
struct RecordContext {
    line: u32,
    record_id: Option<String>,
    session_id: Option<String>,
    at_ms: Option<i64>,
}

/// “输入类”记录的内容：文本和图片数。
struct UserInput {
    text: Option<String>,
    image_count: u32,
}

struct Parser {
    session: TraceSession,
    source_path: String,
    is_main: bool,
    seen_records: HashSet<String>,
    /// 调用标识 → （轮次下标，动作下标）
    actions_by_call: HashMap<String, (usize, usize)>,
}

impl Parser {
    fn new(source_session_id: String, source_path: String, is_main: bool) -> Self {
        Parser {
            session: TraceSession::new(
                SourceKind::ClaudeCode,
                ParserInfo {
                    name: PARSER_NAME.to_string(),
                    version: PARSER_VERSION,
                },
                source_session_id,
                source_path.clone(),
            ),
            source_path,
            is_main,
            seen_records: HashSet::new(),
            actions_by_call: HashMap::new(),
        }
    }

    fn finish(self) -> TraceSession {
        self.session
    }

    /// 处理一行。判断顺序见 design.md D3，先命中的规则生效。
    fn line(&mut self, line: u32, raw: &[u8]) {
        self.session.diagnostics.lines_total += 1;
        let raw = raw.trim_ascii();
        if raw.is_empty() {
            return;
        }
        // 1. 不是合法 JSON（或不是对象）
        let record = match serde_json::from_slice::<Value>(raw) {
            Ok(Value::Object(record)) => record,
            _ => {
                self.session.diagnostics.lines_invalid_json += 1;
                return;
            }
        };

        let session_id = str_field(&record, "sessionId").map(str::to_string);
        if let Some(id) = &session_id {
            if !self.session.observed_session_ids.contains(id) {
                self.session.observed_session_ids.push(id.clone());
            }
        }

        // 2. 同一文件内记录标识重复
        let record_id = str_field(&record, "uuid").map(str::to_string);
        if let Some(id) = &record_id {
            if !self.seen_records.insert(id.clone()) {
                self.session.diagnostics.records_duplicate += 1;
                return;
            }
        }

        // 3. 主会话文件里的旁支对话记录
        let record_type = str_field(&record, "type").unwrap_or("");
        let is_conversation = matches!(record_type, "user" | "assistant");
        if self.is_main && is_conversation && flag(&record, "isSidechain") {
            self.session.diagnostics.records_sidechain_in_main += 1;
            return;
        }

        if self.session.project_path.is_none() {
            self.session.project_path = non_empty_field(&record, "cwd");
        }
        if self.session.git_branch.is_none() {
            self.session.git_branch = non_empty_field(&record, "gitBranch");
        }

        // 4. 标题、已知的非对话类型、不认识的类型
        if !is_conversation {
            if record_type == "custom-title" {
                if let Some(title) = str_field(&record, "customTitle") {
                    self.session.title = Some(title.to_string());
                }
            } else if IGNORED_TYPES.contains(&record_type) {
                self.session.diagnostics.records_ignored_type += 1;
                if let TimestampParse::Valid(ms) = parse_timestamp_ms(record.get("timestamp")) {
                    self.observe_time(ms);
                }
            } else {
                let name = if record_type.is_empty() { "<none>" } else { record_type };
                *self
                    .session
                    .diagnostics
                    .records_unknown_type
                    .entry(name.to_string())
                    .or_insert(0) += 1;
            }
            return;
        }

        let at_ms = parse_timestamp_ms(record.get("timestamp")).ms();
        if let Some(ms) = at_ms {
            self.observe_time(ms);
        }
        let context = RecordContext {
            line,
            record_id,
            session_id,
            at_ms,
        };
        let message = record.get("message");
        let content = message.and_then(|m| m.get("content"));
        if record_type == "assistant" {
            self.assistant_record(&context, message, content);
        } else {
            self.user_record(&context, &record, content);
        }
    }

    fn observe_time(&mut self, ms: i64) {
        let session = &mut self.session;
        session.started_at_ms = Some(session.started_at_ms.map_or(ms, |t| t.min(ms)));
        session.ended_at_ms = Some(session.ended_at_ms.map_or(ms, |t| t.max(ms)));
    }

    fn user_record(&mut self, context: &RecordContext, record: &Map<String, Value>, content: Option<&Value>) {
        // 5. 压缩摘要先于“系统注入”判断：摘要记录也可能带注入标记
        if flag(record, "isCompactSummary") {
            self.start_turn(TurnKind::CompactSummary, context, UserInput::from_content(content));
            return;
        }
        // 6. 系统注入
        if flag(record, "isMeta") {
            self.session.diagnostics.records_meta += 1;
            return;
        }
        // 7. 工具结果：回填，不开始轮次。同一条记录里的文本块也不开始轮次
        let results: Vec<&Map<String, Value>> = blocks(content)
            .filter(|block| str_field(block, "type") == Some("tool_result"))
            .collect();
        if !results.is_empty() {
            for result in results {
                self.backfill_result(context, result);
            }
            return;
        }
        // 8. 输入类内容，按文本开头区分
        let input = UserInput::from_content(content);
        let head = input.text.as_deref().unwrap_or("").trim_start();
        if COMMAND_MARKERS.iter().any(|marker| head.starts_with(marker)) {
            self.start_turn(TurnKind::Command, context, input);
        } else if let Some(marker) = NON_HUMAN_MARKERS.iter().find(|marker| head.starts_with(**marker)) {
            *self
                .session
                .diagnostics
                .records_non_human_input
                .entry(marker.to_string())
                .or_insert(0) += 1;
        } else {
            self.start_turn(TurnKind::User, context, input);
        }
    }

    fn assistant_record(&mut self, context: &RecordContext, message: Option<&Value>, content: Option<&Value>) {
        if let Some(model) = message.and_then(|m| m.get("model")).and_then(Value::as_str) {
            if !self.session.models.iter().any(|known| known == model) {
                self.session.models.push(model.to_string());
            }
        }
        // 10. 第一个轮次之前的助手内容归入隐式轮次
        if self.session.turns.is_empty() {
            self.push_turn(TurnKind::Implicit, None, None, context, UserInput { text: None, image_count: 0 });
        }
        // 9. 文本并入当前轮次，工具调用产生动作
        for block in blocks(content) {
            match str_field(block, "type") {
                Some("text") => {
                    if let Some(text) = str_field(block, "text") {
                        self.append_assistant_text(text);
                    }
                }
                Some("tool_use") => self.action(context, block),
                _ => {}
            }
        }
    }

    fn start_turn(&mut self, kind: TurnKind, context: &RecordContext, input: UserInput) {
        self.push_turn(kind, context.record_id.clone(), context.session_id.clone(), context, input);
    }

    fn push_turn(
        &mut self,
        kind: TurnKind,
        record_id: Option<String>,
        origin_session_id: Option<String>,
        context: &RecordContext,
        input: UserInput,
    ) {
        let index = self.session.turns.len() as u32;
        self.session.turns.push(Turn {
            index,
            kind,
            record_id,
            origin_session_id,
            started_at_ms: None,
            ended_at_ms: None,
            user_text: input.text,
            image_count: input.image_count,
            assistant_text: None,
            actions: Vec::new(),
            source_ref: SourceRef {
                path: self.source_path.clone(),
                line: Some(context.line),
            },
        });
    }

    fn append_assistant_text(&mut self, text: &str) {
        let Some(turn) = self.session.turns.last_mut() else { return };
        match &mut turn.assistant_text {
            Some(existing) => {
                existing.push_str("\n\n");
                existing.push_str(text);
            }
            None => turn.assistant_text = Some(text.to_string()),
        }
    }

    fn action(&mut self, _context: &RecordContext, block: &Map<String, Value>) {
        let Some(call_id) = str_field(block, "id") else { return };
        let tool_name = str_field(block, "name").unwrap_or("").to_string();
        let input = block.get("input").cloned().unwrap_or(Value::Null);
        let turn_index = self.session.turns.len() - 1;
        let turn = &mut self.session.turns[turn_index];
        self.actions_by_call
            .insert(call_id.to_string(), (turn_index, turn.actions.len()));
        turn.actions.push(Action {
            call_id: call_id.to_string(),
            record_id: None,
            origin_session_id: None,
            kind: action_kind(&tool_name),
            file_touches: file_touches(&tool_name, &input),
            tool_name,
            input,
            output: None,
            output_has_non_text: false,
            is_error: None,
            started_at_ms: None,
            completed_at_ms: None,
            source_ref: SourceRef {
                path: self.source_path.clone(),
                line: None,
            },
        });
    }

    fn backfill_result(&mut self, _context: &RecordContext, _result: &Map<String, Value>) {}
}

impl UserInput {
    /// 内容是字符串，或由文本块和图片块组成的数组。文本块按顺序用换行连接。
    fn from_content(content: Option<&Value>) -> Self {
        if let Some(Value::String(text)) = content {
            return UserInput {
                text: Some(text.clone()).filter(|t| !t.is_empty()),
                image_count: 0,
            };
        }
        let mut texts: Vec<&str> = Vec::new();
        let mut image_count = 0;
        for block in blocks(content) {
            match str_field(block, "type") {
                Some("text") => texts.extend(str_field(block, "text")),
                Some("image") => image_count += 1,
                _ => {}
            }
        }
        UserInput {
            text: Some(texts.join("\n")).filter(|t| !t.is_empty()),
            image_count,
        }
    }
}

/// 工具名对应的动作类型（design.md D5）。
fn action_kind(_tool_name: &str) -> ActionKind {
    ActionKind::Other
}

/// 文件工具按参数里的路径产生文件触达（design.md D5）。
fn file_touches(_tool_name: &str, _input: &Value) -> Vec<FileTouch> {
    Vec::new()
}

fn str_field<'a>(record: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    record.get(key).and_then(Value::as_str)
}

fn non_empty_field(record: &Map<String, Value>, key: &str) -> Option<String> {
    str_field(record, key).filter(|s| !s.is_empty()).map(str::to_string)
}

fn flag(record: &Map<String, Value>, key: &str) -> bool {
    record.get(key) == Some(&Value::Bool(true))
}

/// 内容数组里的对象块；内容不是数组时为空。
fn blocks(content: Option<&Value>) -> impl Iterator<Item = &Map<String, Value>> {
    content
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trace::model::{ParseStatus, SCHEMA_VERSION};
    use std::collections::BTreeMap;

    /// fixture 里的时间从 2026-03-01T10:00:00.000Z 起，每条记录加 1 秒。
    const T0: i64 = 1_772_359_200_000;

    fn at(seconds: i64) -> Option<i64> {
        Some(T0 + seconds * 1000)
    }

    fn fixture(relative: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/claude_code")
            .join(relative)
    }

    fn main_session() -> TraceSession {
        parse_session_file(&fixture("main/demo-session-0001.jsonl"), &SessionKind::Main).unwrap()
    }

    fn counts(pairs: &[(&str, u32)]) -> BTreeMap<String, u32> {
        pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
    }

    #[test]
    fn session_level_fields() {
        let session = main_session();
        assert_eq!(session.schema_version, SCHEMA_VERSION);
        assert_eq!(session.parser.name, "claude-code");
        assert_eq!(session.parser.version, PARSER_VERSION);
        assert_eq!(session.source, SourceKind::ClaudeCode);
        assert_eq!(session.source_session_id, "demo-session-0001");
        assert_eq!(session.title.as_deref(), Some("演示会话"), "取最后一条标题记录");
        assert_eq!(session.models, vec!["claude-demo-1", "claude-demo-2"]);
        assert_eq!(session.started_at_ms, at(1));
        assert_eq!(session.ended_at_ms, at(38));
        assert_eq!(session.parent, None);
        assert_eq!(session.status, ParseStatus::Full);
        assert_eq!(session.source_ref.line, None);
        assert!(session.source_ref.path.ends_with("demo-session-0001.jsonl"));
    }

    #[test]
    fn turns_are_split_by_user_input() {
        let session = main_session();
        let kinds: Vec<TurnKind> = session.turns.iter().map(|t| t.kind).collect();
        assert_eq!(
            kinds,
            vec![
                TurnKind::Implicit,
                TurnKind::User,
                TurnKind::User,
                TurnKind::Command,
                TurnKind::CompactSummary,
                TurnKind::User,
                TurnKind::User,
            ]
        );
        let indexes: Vec<u32> = session.turns.iter().map(|t| t.index).collect();
        assert_eq!(indexes, vec![0, 1, 2, 3, 4, 5, 6]);
        let lines: Vec<Option<u32>> = session.turns.iter().map(|t| t.source_ref.line).collect();
        assert_eq!(
            lines,
            vec![Some(3), Some(4), Some(14), Some(25), Some(27), Some(30), Some(47)]
        );
    }

    // 规格「工具结果不切分轮次」
    #[test]
    fn tool_results_do_not_start_a_turn() {
        let session = main_session();
        let turn = &session.turns[1];
        assert_eq!(turn.user_text.as_deref(), Some("请读一下配置文件"));
        let calls: Vec<&str> = turn.actions.iter().map(|a| a.call_id.as_str()).collect();
        assert_eq!(calls, vec!["call-read-1", "call-bash-1"]);
        assert_eq!(turn.assistant_text.as_deref(), Some("好的，我先读取。"));
    }

    // 规格「系统注入和非人工输入不算用户输入」
    #[test]
    fn injected_and_non_human_input_is_counted_not_turned() {
        let session = main_session();
        // 第 4 行和第 14 行两次用户输入之间夹着注入、任务通知和系统提醒
        assert_eq!(session.turns[1].source_ref.line, Some(4));
        assert_eq!(session.turns[2].source_ref.line, Some(14));
        for turn in &session.turns {
            let text = turn.user_text.as_deref().unwrap_or("");
            assert!(!text.contains("系统注入的说明"), "注入内容进了轮次 {}", turn.index);
            assert!(!text.contains("<task-notification>"));
            assert!(!text.contains("<system-reminder>"));
            assert!(!text.contains("<local-command-stdout>"));
            assert!(!text.contains("[Request interrupted"));
        }
        assert_eq!(session.diagnostics.records_meta, 1);
        assert_eq!(
            session.diagnostics.records_non_human_input,
            counts(&[
                ("<task-notification>", 1),
                ("<system-reminder>", 1),
                ("<local-command-stdout>", 1),
                ("[Request interrupted", 1),
            ])
        );
    }

    // 规格「斜杠命令」
    #[test]
    fn slash_command_starts_a_command_turn() {
        let session = main_session();
        let turn = &session.turns[3];
        assert_eq!(turn.kind, TurnKind::Command);
        assert!(turn.user_text.as_deref().unwrap().starts_with("<command-name>/compact</command-name>"));
    }

    // 规格「压缩摘要」
    #[test]
    fn compact_summary_is_its_own_turn() {
        let session = main_session();
        let turn = &session.turns[4];
        assert_eq!(turn.kind, TurnKind::CompactSummary);
        assert_eq!(turn.user_text.as_deref(), Some("此前对话的摘要：读取并修改了配置文件。"));
        assert_eq!(turn.record_id.as_deref(), Some("u-015"));
    }

    // 规格「先有助手内容」
    #[test]
    fn leading_assistant_content_goes_to_an_implicit_turn() {
        let session = main_session();
        let turn = &session.turns[0];
        assert_eq!(turn.index, 0);
        assert_eq!(turn.kind, TurnKind::Implicit);
        assert_eq!(turn.user_text, None);
        assert_eq!(turn.record_id, None);
        assert_eq!(turn.assistant_text.as_deref(), Some("欢迎回来。"));
        assert_eq!(turn.source_ref.line, Some(3));
    }

    // 规格「中途切换目录」
    #[test]
    fn project_is_the_first_working_directory() {
        let session = main_session();
        assert_eq!(session.project_path.as_deref(), Some(r"C:\work\demo"));
        // 第一条带目录的记录没有分支，分支取后面第一个非空值
        assert_eq!(session.git_branch.as_deref(), Some("main"));
    }

    // 规格「一行损坏」
    #[test]
    fn a_broken_line_is_skipped_and_counted() {
        let session = main_session();
        let diagnostics = &session.diagnostics;
        assert_eq!(diagnostics.lines_total, 47);
        assert_eq!(diagnostics.lines_invalid_json, 1);
        assert_eq!(session.turns.len(), 7, "损坏行之后的记录照常解析");
        assert_eq!(diagnostics.records_unknown_type, counts(&[("future-record", 1)]));
        assert_eq!(diagnostics.records_ignored_type, 2, "mode 和 system 各一条");
        assert_eq!(diagnostics.records_duplicate, 1);
        assert_eq!(diagnostics.records_sidechain_in_main, 1);
    }

    #[test]
    fn sidechain_records_in_a_main_file_are_left_out() {
        let session = main_session();
        for turn in &session.turns {
            assert!(!turn.assistant_text.as_deref().unwrap_or("").contains("旁支内容"));
        }
        assert!(!session.models.iter().any(|m| m == "claude-demo-9"));
    }

    // 规格 trace-model「复制来的历史保留原始会话标识」
    #[test]
    fn copied_history_keeps_its_original_session_id() {
        let session = main_session();
        assert_eq!(session.observed_session_ids, vec!["demo-session-0001", "older-session-0000"]);
        assert_eq!(session.turns[1].origin_session_id.as_deref(), Some("demo-session-0001"));
        assert_eq!(session.turns[5].origin_session_id.as_deref(), Some("older-session-0000"));
        assert_eq!(session.turns[5].record_id.as_deref(), Some("u-016"));
    }

    #[test]
    fn user_text_joins_text_blocks_and_counts_images() {
        let session = main_session();
        let turn = &session.turns[2];
        assert_eq!(turn.user_text.as_deref(), Some("把配置写到新文件，\n并改两处"));
        assert_eq!(turn.image_count, 1);
        assert_eq!(session.turns[1].image_count, 0);
    }

    #[test]
    fn assistant_text_blocks_are_joined_within_a_turn() {
        let session = main_session();
        assert_eq!(session.turns[5].assistant_text.as_deref(), Some("已全部完成。\n\n补充说明。"));
        assert_eq!(session.turns[6].assistant_text, None);
        assert!(session.turns[6].actions.is_empty());
    }
}
