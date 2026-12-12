//! 把 Claude Code 的本地会话记录解析成统一 Trace 模型（design.md D3–D8）。
//!
//! 只读：这里的函数不写任何文件。记录格式不是公开契约，所以不认识的内容一律计数后跳过，
//! 不中断解析。改动分类规则、工具到类型的映射或文件触达规则时，把 `PARSER_VERSION` 加 1。

use super::model::{
    Action, ActionKind, FileAccess, FileTouch, ParentLink, ParseStatus, ParserInfo, SourceKind, SourceRef, TraceSession, Turn, TurnKind,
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

/// 没有文本也没有图片的“输入类”记录，在 `records_non_human_input` 里记在这个名字下。
const EMPTY_INPUT: &str = "<empty>";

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

/// 会话目录下的一个会话文件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionFile {
    pub path: PathBuf,
    pub kind: SessionKind,
}

/// 列出 Claude Code 会话目录（`~/.claude/projects`）下的全部会话文件（design.md D8）：
/// `<项目目录>/<会话>.jsonl` 是主会话，`<项目目录>/<会话>/subagents/agent-*.jsonl` 是子 agent。
/// 只读。目录不存在或读不了的部分直接跳过；结果按路径排序。
// 应用改用带出错数的版本（N2 D7）；这个函数行为不变，留给测试和只需要文件列表的调用方
#[cfg_attr(not(test), allow(dead_code))]
pub fn discover_session_files(projects_root: &Path) -> Vec<SessionFile> {
    discover_session_files_with_errors(projects_root).0
}

/// 同 `discover_session_files`，另外返回遍历时出错的次数（读不了的目录、根目录不存在等）。
/// 出错数大于 0 时，调用方不能把“没列出来”当成“已不存在”（N2 design.md D7）。
pub fn discover_session_files_with_errors(projects_root: &Path) -> (Vec<SessionFile>, u32) {
    let mut files = Vec::new();
    let mut errors = 0u32;
    // 主会话在第 2 层，子 agent 在第 4 层
    let walker = walkdir::WalkDir::new(projects_root).min_depth(2).max_depth(4);
    for entry in walker.into_iter() {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => {
                errors += 1;
                continue;
            }
        };
        let path = entry.path();
        if !entry.file_type().is_file() || path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
            continue;
        }
        match entry.depth() {
            2 => files.push(SessionFile {
                path: path.to_path_buf(),
                kind: SessionKind::Main,
            }),
            4 => {
                if let Some(kind) = subagent_kind(path) {
                    files.push(SessionFile {
                        path: path.to_path_buf(),
                        kind,
                    });
                }
            }
            _ => {}
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    (files, errors)
}

/// `<会话>/subagents/agent-X.jsonl` 对应的子 agent 信息；路径不是这个形状时为空。
/// 元信息文件有两种命名，先找 `agent-X.meta.json`，再找 `agent-X.json`。
fn subagent_kind(path: &Path) -> Option<SessionKind> {
    let stem = path.file_stem()?.to_str()?;
    let directory = path.parent()?;
    if !stem.starts_with("agent-") || directory.file_name()? != "subagents" {
        return None;
    }
    let parent_session_id = directory.parent()?.file_name()?.to_string_lossy().into_owned();
    let meta_path = [".meta.json", ".json"]
        .iter()
        .map(|suffix| directory.join(format!("{stem}{suffix}")))
        .find(|candidate| candidate.is_file());
    Some(SessionKind::Subagent {
        parent_session_id,
        meta_path,
    })
}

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
    // 经过某些编辑器的文件开头会多一个 UTF-8 BOM，不去掉的话第一条记录解析不了
    let content = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    if content.is_empty() {
        return Ok(parser.finish(kind, Some("empty")));
    }
    let mut lines: Vec<&[u8]> = content.split(|byte| *byte == b'\n').collect();
    // 文件以换行结尾时，最后一段是空的，不算一行
    if lines.last().is_some_and(|last| last.is_empty()) {
        lines.pop();
    }
    for (index, raw) in lines.iter().enumerate() {
        parser.line(index as u32 + 1, raw);
    }
    Ok(parser.finish(kind, None))
}

/// 正在处理的那条记录里，轮次和动作都要用到的几个值。
struct RecordContext {
    line: u32,
    record_id: Option<String>,
    session_id: Option<String>,
    at_ms: Option<i64>,
}

/// “输入类”记录的内容：去掉非人工文本块之后的文本，和图片数。
#[derive(Default)]
struct UserInput {
    text: Option<String>,
    image_count: u32,
    /// 被去掉的第一个非人工文本块的标记；没有去掉任何块时为空
    non_human_marker: Option<&'static str>,
}

struct Parser {
    session: TraceSession,
    source_path: String,
    is_main: bool,
    seen_records: HashSet<String>,
    /// 调用标识 → （轮次下标，动作下标）
    actions_by_call: HashMap<String, (usize, usize)>,
    calls_with_result: HashSet<String>,
    /// 见到过的对话记录数（design.md D3 第 5、7、8、9 类）。为 0 时降级
    conversation_records: u32,
    /// 第一条带 agent 标识的记录里的值；子 agent 文件的每条记录都带着它
    agent_id: Option<String>,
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
            calls_with_result: HashSet::new(),
            conversation_records: 0,
            agent_id: None,
        }
    }

    /// 收尾。文件为空或没有任何对话记录时降级为“仅元信息”（design.md D7）。
    fn finish(mut self, kind: &SessionKind, degraded: Option<&str>) -> TraceSession {
        if let SessionKind::Subagent { parent_session_id, meta_path } = kind {
            let meta = meta_path.as_deref().and_then(read_subagent_meta);
            let meta_field = |key: &str| meta.as_ref().and_then(|m| str_field(m, key)).map(str::to_string);
            self.session.parent = Some(ParentLink {
                session_id: parent_session_id.clone(),
                tool_call_id: meta_field("toolUseId"),
                agent_id: self.agent_id.take(),
                agent_type: meta_field("agentType"),
            });
        }
        let reason = degraded.or((self.conversation_records == 0).then_some("no_conversation_records"));
        if let Some(reason) = reason {
            self.session.turns.clear();
            self.session.status = ParseStatus::MetadataOnly {
                reason: reason.to_string(),
            };
        }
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
        if self.agent_id.is_none() {
            self.agent_id = non_empty_field(&record, "agentId");
        }

        // 会话的起止时间看所有没被跳过的记录，不限于对话记录
        let timestamp = parse_timestamp_ms(record.get("timestamp"));
        if let TimestampParse::Valid(ms) = timestamp {
            self.observe_time(ms);
        }

        // 4. 标题、已知的非对话类型、不认识的类型
        if !is_conversation {
            if record_type == "custom-title" {
                if let Some(title) = str_field(&record, "customTitle") {
                    self.session.title = Some(title.to_string());
                }
            } else if IGNORED_TYPES.contains(&record_type) {
                self.session.diagnostics.records_ignored_type += 1;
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

        // 缺失和无效的时间只对对话记录计数：标题等记录本来就没有时间
        match timestamp {
            TimestampParse::Valid(_) => {}
            TimestampParse::Missing => self.session.diagnostics.timestamps_missing += 1,
            TimestampParse::Invalid => self.session.diagnostics.timestamps_invalid += 1,
        }
        let at_ms = timestamp.ms();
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
            self.conversation_records += 1;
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
        self.conversation_records += 1;
        if !results.is_empty() {
            for result in results {
                self.backfill_result(context, result);
            }
            return;
        }
        // 8. 输入类内容。非人工的文本块已经在 from_content 里去掉了：
        //    去掉之后什么都不剩，整条记录就不是人工输入，只计数；否则按剩下文本的开头区分命令和普通输入
        let input = UserInput::from_content(content);
        if input.text.is_none() && input.image_count == 0 {
            let marker = input.non_human_marker.unwrap_or(EMPTY_INPUT);
            *self
                .session
                .diagnostics
                .records_non_human_input
                .entry(marker.to_string())
                .or_insert(0) += 1;
            return;
        }
        let head = input.text.as_deref().unwrap_or("").trim_start();
        let kind = if COMMAND_MARKERS.iter().any(|marker| head.starts_with(marker)) {
            TurnKind::Command
        } else {
            TurnKind::User
        };
        self.start_turn(kind, context, input);
    }

    fn assistant_record(&mut self, context: &RecordContext, message: Option<&Value>, content: Option<&Value>) {
        self.conversation_records += 1;
        if let Some(model) = message.and_then(|m| m.get("model")).and_then(Value::as_str) {
            if !self.session.models.iter().any(|known| known == model) {
                self.session.models.push(model.to_string());
            }
        }
        // 10. 第一个轮次之前的助手内容归入隐式轮次
        if self.session.turns.is_empty() {
            self.push_turn(TurnKind::Implicit, None, None, context, UserInput::default());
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
        self.extend_turn(context);
    }

    /// 当前轮次的结束时间跟到这条记录。记录没有可用的时间时不动。
    fn extend_turn(&mut self, context: &RecordContext) {
        if let (Some(turn), Some(ms)) = (self.session.turns.last_mut(), context.at_ms) {
            turn.ended_at_ms = Some(ms);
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
            started_at_ms: context.at_ms,
            ended_at_ms: context.at_ms,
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

    fn action(&mut self, context: &RecordContext, block: &Map<String, Value>) {
        let Some(call_id) = str_field(block, "id") else {
            self.session.diagnostics.actions_without_id += 1;
            return;
        };
        if self.actions_by_call.contains_key(call_id) {
            self.session.diagnostics.actions_duplicate += 1;
            return;
        }
        let tool_name = str_field(block, "name").unwrap_or("").to_string();
        let input = block.get("input").cloned().unwrap_or(Value::Null);
        let turn_index = self.session.turns.len() - 1;
        let turn = &mut self.session.turns[turn_index];
        self.actions_by_call
            .insert(call_id.to_string(), (turn_index, turn.actions.len()));
        turn.actions.push(Action {
            call_id: call_id.to_string(),
            record_id: context.record_id.clone(),
            origin_session_id: context.session_id.clone(),
            kind: action_kind(&tool_name),
            file_touches: file_touches(&tool_name, &input),
            tool_name,
            input,
            output: None,
            output_has_non_text: false,
            is_error: None,
            started_at_ms: context.at_ms,
            completed_at_ms: None,
            source_ref: SourceRef {
                path: self.source_path.clone(),
                line: Some(context.line),
            },
        });
    }

    /// 按调用标识把结果填回动作。同一调用的第一条结果生效（design.md D4）。
    fn backfill_result(&mut self, context: &RecordContext, result: &Map<String, Value>) {
        let target = str_field(result, "tool_use_id").and_then(|id| self.actions_by_call.get(id).copied());
        let Some((turn_index, action_index)) = target else {
            self.session.diagnostics.results_without_call += 1;
            return;
        };
        let action = &mut self.session.turns[turn_index].actions[action_index];
        if !self.calls_with_result.insert(action.call_id.clone()) {
            self.session.diagnostics.results_duplicate += 1;
            return;
        }
        let (output, has_non_text) = result_output(result.get("content"));
        action.output = output;
        action.output_has_non_text = has_non_text;
        action.is_error = result.get("is_error").and_then(Value::as_bool);
        action.completed_at_ms = context.at_ms;
        // 结果属于发起调用的那一轮。它可能晚到，那时当前轮次已经是别的轮次了
        if let Some(ms) = context.at_ms {
            let turn = &mut self.session.turns[turn_index];
            turn.ended_at_ms = Some(turn.ended_at_ms.map_or(ms, |ended| ended.max(ms)));
        }
    }
}

impl UserInput {
    /// 内容是字符串，或由文本块和图片块组成的数组。文本块按顺序用换行连接。
    ///
    /// 以非人工标记开头的文本块不算用户输入，不进文本：Claude Code 会把系统提醒
    /// 作为单独的文本块放在用户真正的话前面（2026-12-11 核查到 141 条这样的记录）。
    fn from_content(content: Option<&Value>) -> Self {
        let mut texts: Vec<&str> = Vec::new();
        let mut input = UserInput::default();
        match content {
            Some(Value::String(text)) => input.take_text(text, &mut texts),
            _ => {
                for block in blocks(content) {
                    match str_field(block, "type") {
                        Some("text") => {
                            if let Some(text) = str_field(block, "text") {
                                input.take_text(text, &mut texts);
                            }
                        }
                        Some("image") => input.image_count += 1,
                        _ => {}
                    }
                }
            }
        }
        input.text = Some(texts.join("\n")).filter(|joined| !joined.trim().is_empty());
        input
    }

    /// 收下一段文本；以非人工标记开头的记下标记后丢弃。
    fn take_text<'a>(&mut self, text: &'a str, texts: &mut Vec<&'a str>) {
        let head = text.trim_start();
        match NON_HUMAN_MARKERS.iter().copied().find(|marker| head.starts_with(marker)) {
            Some(marker) => {
                self.non_human_marker.get_or_insert(marker);
            }
            None => texts.push(text),
        }
    }
}

/// 工具名对应的动作类型（design.md D5）。
fn action_kind(tool_name: &str) -> ActionKind {
    match tool_name {
        "Read" => ActionKind::Read,
        "Write" => ActionKind::Write,
        "Edit" | "MultiEdit" | "NotebookEdit" => ActionKind::Edit,
        "Bash" | "PowerShell" => ActionKind::Command,
        "Grep" | "Glob" => ActionKind::Search,
        "Agent" | "Task" => ActionKind::Subagent,
        name if name.starts_with("mcp__") => ActionKind::Mcp,
        _ => ActionKind::Other,
    }
}

/// 工具结果的文本部分，以及它是否还带着图片等非文本块。
/// 内容是字符串，或由块组成的数组；文本块按顺序用换行连接。
fn result_output(content: Option<&Value>) -> (Option<String>, bool) {
    if let Some(Value::String(text)) = content {
        return (Some(text.clone()), false);
    }
    let mut texts: Vec<&str> = Vec::new();
    let mut has_non_text = false;
    for block in blocks(content) {
        match str_field(block, "type") {
            Some("text") => texts.extend(str_field(block, "text")),
            _ => has_non_text = true,
        }
    }
    let output = if texts.is_empty() { None } else { Some(texts.join("\n")) };
    (output, has_non_text)
}

/// 文件工具按参数里的路径产生文件触达（design.md D5）。
/// 路径取参数里的字符串原样；参数缺失、为空或类型不对时不产生触达。
/// 命令、搜索等工具不推断它们碰了哪些文件。
fn file_touches(tool_name: &str, input: &Value) -> Vec<FileTouch> {
    let (path_keys, access): (&[&str], FileAccess) = match tool_name {
        "Read" => (&["file_path"], FileAccess::Read),
        "Write" => (&["file_path", "path"], FileAccess::Write),
        "Edit" | "MultiEdit" => (&["file_path"], FileAccess::Write),
        "NotebookEdit" => (&["notebook_path"], FileAccess::Write),
        _ => return Vec::new(),
    };
    path_keys
        .iter()
        .find_map(|key| input.get(key).and_then(Value::as_str).filter(|path| !path.is_empty()))
        .map(|path| FileTouch { path: path.to_string(), access })
        .into_iter()
        .collect()
}

/// 子 agent 文件旁的元信息。读不到或不是 JSON 对象时当作没有，不报错。
fn read_subagent_meta(path: &Path) -> Option<Map<String, Value>> {
    let bytes = std::fs::read(path).ok()?;
    match serde_json::from_slice(&bytes) {
        Ok(Value::Object(meta)) => Some(meta),
        _ => None,
    }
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
    use crate::trace::model::SCHEMA_VERSION;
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

    fn action<'a>(session: &'a TraceSession, call_id: &str) -> &'a Action {
        let found: Vec<&Action> = session
            .turns
            .iter()
            .flat_map(|turn| turn.actions.iter())
            .filter(|action| action.call_id == call_id)
            .collect();
        assert_eq!(found.len(), 1, "调用 {call_id} 应该恰好有一个动作");
        found[0]
    }

    #[test]
    fn tools_map_to_action_kinds() {
        let session = main_session();
        let kinds: Vec<(&str, ActionKind)> = session
            .turns
            .iter()
            .flat_map(|turn| turn.actions.iter())
            .map(|action| (action.call_id.as_str(), action.kind))
            .collect();
        assert_eq!(
            kinds,
            vec![
                ("call-read-1", ActionKind::Read),
                ("call-bash-1", ActionKind::Command),
                ("call-write-1", ActionKind::Write),
                ("call-edit-1", ActionKind::Edit),
                ("call-edit-2", ActionKind::Edit),
                ("call-multi-1", ActionKind::Edit),
                ("call-nb-1", ActionKind::Edit),
                ("call-grep-1", ActionKind::Search),
                ("call-mcp-1", ActionKind::Mcp),
                ("call-agent-1", ActionKind::Subagent),
                ("call-other-1", ActionKind::Other),
            ]
        );
        assert_eq!(action_kind("PowerShell"), ActionKind::Command);
        assert_eq!(action_kind("Glob"), ActionKind::Search);
        assert_eq!(action_kind("Task"), ActionKind::Subagent);
        assert_eq!(action_kind("mcp__"), ActionKind::Mcp);
        assert_eq!(action_kind("read"), ActionKind::Other, "工具名区分大小写");
    }

    // 规格 trace-model「未知工具」
    #[test]
    fn unknown_tool_is_other_and_keeps_name_and_input() {
        let session = main_session();
        let unknown = action(&session, "call-other-1");
        assert_eq!(unknown.kind, ActionKind::Other);
        assert_eq!(unknown.tool_name, "Teleport");
        assert_eq!(
            unknown.input,
            serde_json::json!({ "target": "moon", "file_path": "/home/demo/proj/ignored.txt" })
        );
    }

    // 规格「同一调用出现两次」
    #[test]
    fn a_repeated_call_id_yields_one_action() {
        let session = main_session();
        let grep = action(&session, "call-grep-1");
        assert_eq!(grep.input["pattern"], "TODO", "保留首次出现的调用");
        assert_eq!(session.diagnostics.actions_duplicate, 1);
    }

    // 规格「调用与结果配对」
    #[test]
    fn result_is_backfilled_into_its_call() {
        let session = main_session();
        let bash = action(&session, "call-bash-1");
        assert_eq!(bash.kind, ActionKind::Command);
        assert_eq!(bash.tool_name, "Bash");
        assert_eq!(bash.output.as_deref(), Some("cat: 找不到文件"));
        assert_eq!(bash.is_error, Some(true));
        assert_eq!(bash.started_at_ms, at(6));
        assert_eq!(bash.completed_at_ms, at(7));
        assert!(!bash.output_has_non_text);
    }

    #[test]
    fn first_result_wins_and_later_ones_are_counted() {
        let session = main_session();
        let read = action(&session, "call-read-1");
        assert_eq!(read.output.as_deref(), Some("name = \"demo\""));
        assert_eq!(read.is_error, Some(false));
        assert_eq!(read.completed_at_ms, at(5));
        assert_eq!(session.diagnostics.results_duplicate, 1);
        assert_eq!(session.diagnostics.results_without_call, 1);
    }

    // 规格「调用没有结果」
    #[test]
    fn a_call_without_result_has_empty_outcome() {
        let session = main_session();
        let unanswered = action(&session, "call-other-1");
        assert_eq!(unanswered.output, None);
        assert_eq!(unanswered.is_error, None);
        assert_eq!(unanswered.completed_at_ms, None);
        assert_eq!(unanswered.started_at_ms, at(32));
    }

    // 规格 trace-model「来源未提供分支与成败」的后半句
    #[test]
    fn missing_error_flag_stays_empty() {
        let session = main_session();
        let write = action(&session, "call-write-1");
        assert_eq!(write.output.as_deref(), Some("已写入"));
        assert_eq!(write.is_error, None, "结果没有标明成败时不当作成功");
    }

    #[test]
    fn non_text_result_blocks_are_flagged_and_left_out() {
        let session = main_session();
        let notebook = action(&session, "call-nb-1");
        assert_eq!(notebook.output.as_deref(), Some("单元格已更新\n共 1 处"));
        assert!(notebook.output_has_non_text);
        assert!(!action(&session, "call-edit-1").output_has_non_text);
    }

    fn touches(session: &TraceSession, call_id: &str) -> Vec<(String, FileAccess)> {
        action(session, call_id)
            .file_touches
            .iter()
            .map(|touch| (touch.path.clone(), touch.access))
            .collect()
    }

    fn one(path: &str, access: FileAccess) -> Vec<(String, FileAccess)> {
        vec![(path.to_string(), access)]
    }

    #[test]
    fn read_yields_a_read_touch() {
        let session = main_session();
        assert_eq!(
            touches(&session, "call-read-1"),
            one(r"C:\work\demo\config.toml", FileAccess::Read)
        );
    }

    // 规格「写工具使用另一种参数名」
    #[test]
    fn write_accepts_the_alternative_path_parameter() {
        let session = main_session();
        assert_eq!(
            touches(&session, "call-write-1"),
            one(r"C:\work\demo\out\new.toml", FileAccess::Write)
        );
        // 两个参数都有时以 file_path 为准
        let both = serde_json::json!({ "file_path": "/home/demo/a.txt", "path": "/home/demo/b.txt" });
        assert_eq!(file_touches("Write", &both)[0].path, "/home/demo/a.txt");
    }

    // 规格「两种编辑参数写法」和 trace-model「编辑产生写触达」
    #[test]
    fn both_edit_parameter_styles_yield_a_write_touch() {
        let session = main_session();
        assert_eq!(
            touches(&session, "call-edit-1"),
            one(r"C:\work\demo\config.toml", FileAccess::Write)
        );
        let old_style = action(&session, "call-edit-1");
        assert_eq!(old_style.input["old_string"], "demo");
        assert_eq!(old_style.input["new_string"], "demo2");
        let new_style = action(&session, "call-edit-2");
        assert_eq!(new_style.input["old_text"], "甲");
        assert_eq!(new_style.input["new_text"], "乙");
        assert_eq!(new_style.file_touches.len(), 1);
        assert_eq!(new_style.file_touches[0].access, FileAccess::Write);
    }

    // 规格「项目目录之外的文件」
    #[test]
    fn a_file_outside_the_project_is_still_touched() {
        let session = main_session();
        assert_eq!(session.project_path.as_deref(), Some(r"C:\work\demo"));
        assert_eq!(
            touches(&session, "call-edit-2"),
            one(r"D:\shared\outside.md", FileAccess::Write)
        );
    }

    // 规格「多处编辑和笔记本编辑」
    #[test]
    fn multi_edit_and_notebook_edit_yield_write_touches() {
        let session = main_session();
        assert_eq!(
            touches(&session, "call-multi-1"),
            one("/home/demo/proj/lib.rs", FileAccess::Write)
        );
        assert_eq!(
            touches(&session, "call-nb-1"),
            one("/home/demo/proj/analysis.ipynb", FileAccess::Write)
        );
    }

    // 规格「命令不推断文件」
    #[test]
    fn non_file_tools_yield_no_touch() {
        let session = main_session();
        // 命令里出现了文件路径，搜索给了目录，未知工具带着 file_path 参数
        for call_id in ["call-bash-1", "call-grep-1", "call-mcp-1", "call-agent-1", "call-other-1"] {
            assert!(touches(&session, call_id).is_empty(), "{call_id} 不应有文件触达");
        }
    }

    #[test]
    fn missing_or_mistyped_path_yields_no_touch() {
        use serde_json::json;
        assert!(file_touches("Read", &json!({})).is_empty());
        assert!(file_touches("Read", &json!({ "file_path": 42 })).is_empty());
        assert!(file_touches("Read", &json!({ "file_path": "" })).is_empty());
        assert!(file_touches("Edit", &json!(null)).is_empty());
        assert!(file_touches("Read", &json!({ "path": "/home/demo/a.txt" })).is_empty(), "path 只是写工具的别名");
    }

    // 规格 trace-model「动作带溯源引用」
    #[test]
    fn actions_carry_provenance() {
        let session = main_session();
        let bash = action(&session, "call-bash-1");
        assert_eq!(bash.record_id.as_deref(), Some("a-004"));
        assert_eq!(bash.origin_session_id.as_deref(), Some("demo-session-0001"));
        assert_eq!(bash.source_ref.line, Some(8), "行号从 1 起");
        assert_eq!(bash.source_ref.path, session.source_ref.path);
        // 复制来的历史：动作的原始会话标识是记录自带的值
        let grep = action(&session, "call-grep-1");
        assert_eq!(grep.record_id.as_deref(), Some("a-010"));
        assert_eq!(grep.origin_session_id.as_deref(), Some("older-session-0000"));
        assert_eq!(grep.source_ref.line, Some(31));
    }

    #[test]
    fn turns_carry_start_and_end_times() {
        let session = main_session();
        let times: Vec<(Option<i64>, Option<i64>)> = session
            .turns
            .iter()
            .map(|turn| (turn.started_at_ms, turn.ended_at_ms))
            .collect();
        assert_eq!(
            times,
            vec![
                (at(1), at(1)),
                (at(2), at(7)),
                (at(11), at(21)),
                (at(22), at(22)),
                (at(24), at(24)),
                // 之后那两条结果（一条重复、一条找不到调用）不属于这一轮，最后两条助手记录又没有可用的时间
                (at(25), at(33)),
                (at(38), at(38)),
            ]
        );
    }

    // 规格 trace-model「缺少时间」和「无法解析的时间」
    #[test]
    fn missing_and_invalid_timestamps_are_counted_separately() {
        let session = main_session();
        assert_eq!(session.diagnostics.timestamps_missing, 1);
        assert_eq!(session.diagnostics.timestamps_invalid, 1);
        // 这两条记录的内容照常解析
        assert_eq!(session.turns[5].assistant_text.as_deref(), Some("已全部完成。\n\n补充说明。"));
    }

    // 规格「完全陌生的格式」
    #[test]
    fn unrecognised_file_degrades_to_metadata_only() {
        let session =
            parse_session_file(&fixture("degraded/unknown-format.jsonl"), &SessionKind::Main).unwrap();
        assert_eq!(
            session.status,
            ParseStatus::MetadataOnly { reason: "no_conversation_records".to_string() }
        );
        assert!(session.turns.is_empty());
        assert_eq!(session.source_session_id, "unknown-format");
        // 能取到的元信息照常填
        assert_eq!(session.title.as_deref(), Some("只有标题"));
        assert_eq!(session.project_path.as_deref(), Some("/home/demo/proj"));
        assert_eq!(session.started_at_ms, None);
        assert_eq!(session.diagnostics.lines_total, 5);
        assert_eq!(
            session.diagnostics.records_unknown_type,
            counts(&[("future-record", 2), ("<none>", 1)])
        );
        assert_eq!(session.diagnostics.records_ignored_type, 1);
    }

    // 规格「空文件」
    #[test]
    fn empty_file_degrades_to_metadata_only() {
        let session = parse_session_file(&fixture("degraded/empty.jsonl"), &SessionKind::Main).unwrap();
        assert_eq!(session.status, ParseStatus::MetadataOnly { reason: "empty".to_string() });
        assert!(session.turns.is_empty());
        assert_eq!(session.source_session_id, "empty");
        assert_eq!(session.diagnostics.lines_total, 0);
        assert_eq!(session.schema_version, SCHEMA_VERSION);
    }

    #[test]
    fn unreadable_file_is_the_only_error() {
        let result = parse_session_file(&fixture("degraded/does-not-exist.jsonl"), &SessionKind::Main);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    const SUBAGENTS: &str = "main/demo-session-0001/subagents";

    fn subagent(name: &str, meta: Option<&str>) -> TraceSession {
        let kind = SessionKind::Subagent {
            parent_session_id: "demo-session-0001".to_string(),
            meta_path: meta.map(|file| fixture(SUBAGENTS).join(file)),
        };
        parse_session_file(&fixture(SUBAGENTS).join(name), &kind).unwrap()
    }

    // 规格「子 agent 与父调用关联」
    #[test]
    fn subagent_links_to_the_parent_call() {
        let session = subagent("agent-a1.jsonl", Some("agent-a1.meta.json"));
        assert_eq!(
            session.parent,
            Some(ParentLink {
                session_id: "demo-session-0001".to_string(),
                tool_call_id: Some("call-agent-1".to_string()),
                agent_id: Some("a1".to_string()),
                agent_type: Some("Explore".to_string()),
            })
        );
        // 父链接里的调用标识就是父会话里那个子 agent 动作
        let parent = main_session();
        let spawn = action(&parent, "call-agent-1");
        assert_eq!(spawn.kind, ActionKind::Subagent);
        assert_eq!(session.parent.as_ref().unwrap().session_id, parent.source_session_id);
    }

    #[test]
    fn subagent_file_parses_as_its_own_session() {
        let session = subagent("agent-a1.jsonl", Some("agent-a1.meta.json"));
        assert_eq!(session.status, ParseStatus::Full);
        assert_eq!(session.source_session_id, "agent-a1");
        assert_eq!(session.observed_session_ids, vec!["demo-session-0001"]);
        // 子 agent 文件里的旁支标记是正常的
        assert_eq!(session.diagnostics.records_sidechain_in_main, 0);
        assert_eq!(session.turns.len(), 1);
        let turn = &session.turns[0];
        assert_eq!(turn.kind, TurnKind::User);
        assert_eq!(turn.assistant_text.as_deref(), Some("README 只有一个标题。"));
        assert_eq!(
            touches(&session, "call-sa1-read"),
            one("/home/demo/proj/README.md", FileAccess::Read)
        );
        assert_eq!(action(&session, "call-sa1-read").output.as_deref(), Some("# 演示"));
    }

    #[test]
    fn subagent_meta_with_the_other_file_name() {
        let session = subagent("agent-a2.jsonl", Some("agent-a2.json"));
        let parent = session.parent.unwrap();
        assert_eq!(parent.tool_call_id.as_deref(), Some("call-agent-2"));
        assert_eq!(parent.agent_type.as_deref(), Some("general-purpose"));
        assert_eq!(parent.agent_id.as_deref(), Some("a2"));
    }

    // 规格「没有元信息」
    #[test]
    fn subagent_without_meta_still_parses() {
        let session = subagent("agent-a3.jsonl", None);
        assert_eq!(
            session.parent,
            Some(ParentLink {
                session_id: "demo-session-0001".to_string(),
                tool_call_id: None,
                agent_id: Some("a3".to_string()),
                agent_type: None,
            })
        );
        assert_eq!(session.turns.len(), 1);
        assert_eq!(session.turns[0].assistant_text.as_deref(), Some("没有发现拼写问题。"));
        // 规格 trace-model「来源未提供分支与成败」的前半句：这个文件的记录都没有分支
        assert_eq!(session.git_branch, None);
    }

    /// 把几行虚构的记录写进临时文件再解析，给边界情况用。
    fn parse_lines(name: &str, lines: &[&str]) -> TraceSession {
        parse_bytes(name, lines.join("\n").as_bytes())
    }

    fn parse_bytes(name: &str, content: &[u8]) -> TraceSession {
        let directory = std::env::temp_dir().join(format!("codetrail-trace-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("edge-session.jsonl");
        std::fs::write(&path, content).unwrap();
        let session = parse_session_file(&path, &SessionKind::Main);
        std::fs::remove_dir_all(&directory).unwrap();
        session.unwrap()
    }

    const USER_ASKS: &str = r#"{"type":"user","uuid":"u1","sessionId":"edge-session","timestamp":"2026-03-01T10:00:02.000Z","message":{"role":"user","content":"第一个问题"}}"#;
    const ASSISTANT_CALLS: &str = r#"{"type":"assistant","uuid":"a1","sessionId":"edge-session","timestamp":"2026-03-01T10:00:03.000Z","message":{"role":"assistant","model":"claude-demo-1","content":[{"type":"tool_use","id":"c1","name":"Bash","input":{"command":"sleep 30"}}]}}"#;

    // 规格「提醒块与真实输入在同一条记录里」
    #[test]
    fn reminder_block_before_real_input_is_dropped_but_the_input_kept() {
        let session = parse_lines(
            "mixed-input",
            &[
                r#"{"type":"user","uuid":"u1","sessionId":"edge-session","timestamp":"2026-03-01T10:00:02.000Z","message":{"role":"user","content":[{"type":"text","text":"<system-reminder>附带的提醒</system-reminder>"},{"type":"text","text":"真正的问题"},{"type":"image","source":{"type":"base64","media_type":"image/png","data":"AAAA"}}]}}"#,
                r#"{"type":"assistant","uuid":"a1","sessionId":"edge-session","timestamp":"2026-03-01T10:00:03.000Z","message":{"role":"assistant","content":[{"type":"text","text":"回答"}]}}"#,
            ],
        );
        assert_eq!(session.turns.len(), 1);
        let turn = &session.turns[0];
        assert_eq!(turn.kind, TurnKind::User);
        assert_eq!(turn.user_text.as_deref(), Some("真正的问题"), "提醒块不进用户文本");
        assert_eq!(turn.image_count, 1);
        assert_eq!(turn.assistant_text.as_deref(), Some("回答"));
        assert!(session.diagnostics.records_non_human_input.is_empty(), "这条记录是真实输入，不计入非人工输入");
    }

    #[test]
    fn reminder_block_before_a_slash_command_still_gives_a_command_turn() {
        let session = parse_lines(
            "mixed-command",
            &[r#"{"type":"user","uuid":"u1","sessionId":"edge-session","message":{"role":"user","content":[{"type":"text","text":"<system-reminder>附带的提醒</system-reminder>"},{"type":"text","text":"<command-name>/clear</command-name>"}]}}"#],
        );
        assert_eq!(session.turns.len(), 1);
        assert_eq!(session.turns[0].kind, TurnKind::Command);
        assert_eq!(session.turns[0].user_text.as_deref(), Some("<command-name>/clear</command-name>"));
    }

    #[test]
    fn image_only_input_starts_a_user_turn() {
        let session = parse_lines(
            "image-only",
            &[r#"{"type":"user","uuid":"u1","sessionId":"edge-session","message":{"role":"user","content":[{"type":"image","source":{"type":"base64","media_type":"image/png","data":"AAAA"}}]}}"#],
        );
        assert_eq!(session.turns.len(), 1);
        assert_eq!(session.turns[0].kind, TurnKind::User);
        assert_eq!(session.turns[0].user_text, None);
        assert_eq!(session.turns[0].image_count, 1);
    }

    // 规格「没有内容的输入」
    #[test]
    fn empty_input_records_do_not_start_a_turn() {
        let session = parse_lines(
            "empty-input",
            &[
                USER_ASKS,
                r#"{"type":"user","uuid":"u2","sessionId":"edge-session","message":{"role":"user","content":[]}}"#,
                r#"{"type":"user","uuid":"u3","sessionId":"edge-session","message":{"role":"user","content":""}}"#,
                r#"{"type":"user","uuid":"u4","sessionId":"edge-session"}"#,
                r#"{"type":"user","uuid":"u5","sessionId":"edge-session","message":{"role":"user","content":[{"type":"text","text":"   "}]}}"#,
            ],
        );
        assert_eq!(session.turns.len(), 1, "只有第一条是真正的输入");
        assert_eq!(session.diagnostics.records_non_human_input, counts(&[("<empty>", 4)]));
    }

    // design.md D3 第 7 条：同一条记录里有工具结果时，文本块不开始轮次
    #[test]
    fn text_next_to_a_tool_result_does_not_start_a_turn() {
        let session = parse_lines(
            "result-with-text",
            &[
                USER_ASKS,
                ASSISTANT_CALLS,
                r#"{"type":"user","uuid":"u2","sessionId":"edge-session","timestamp":"2026-03-01T10:00:04.000Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"c1","content":"完成"},{"type":"text","text":"顺带的一句话"}]}}"#,
            ],
        );
        assert_eq!(session.turns.len(), 1);
        assert_eq!(session.turns[0].user_text.as_deref(), Some("第一个问题"));
        assert_eq!(session.turns[0].actions[0].output.as_deref(), Some("完成"));
    }

    // 结果晚到：它属于发起调用的那一轮，不属于当前轮
    #[test]
    fn a_late_result_extends_the_turn_that_made_the_call() {
        let session = parse_lines(
            "late-result",
            &[
                USER_ASKS,
                ASSISTANT_CALLS,
                r#"{"type":"user","uuid":"u2","sessionId":"edge-session","timestamp":"2026-03-01T10:00:10.000Z","message":{"role":"user","content":"第二个问题"}}"#,
                r#"{"type":"user","uuid":"u3","sessionId":"edge-session","timestamp":"2026-03-01T10:00:20.000Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"c1","content":"完成"}]}}"#,
            ],
        );
        assert_eq!(session.turns.len(), 2);
        assert_eq!(session.turns[0].actions[0].completed_at_ms, at(20));
        assert_eq!((session.turns[0].started_at_ms, session.turns[0].ended_at_ms), (at(2), at(20)));
        assert_eq!((session.turns[1].started_at_ms, session.turns[1].ended_at_ms), (at(10), at(10)));
    }

    #[test]
    fn a_tool_call_without_an_id_is_counted() {
        let session = parse_lines(
            "call-without-id",
            &[
                USER_ASKS,
                r#"{"type":"assistant","uuid":"a1","sessionId":"edge-session","message":{"role":"assistant","content":[{"type":"tool_use","name":"Write","input":{"file_path":"/home/demo/x.txt"}},{"type":"tool_use","id":7,"name":"Read","input":{}}]}}"#,
            ],
        );
        assert!(session.turns[0].actions.is_empty(), "没有调用标识就没有全局身份，不产生动作");
        assert_eq!(session.diagnostics.actions_without_id, 2);
    }

    #[test]
    fn session_times_span_every_kept_record() {
        let session = parse_lines(
            "session-times",
            &[
                r#"{"type":"future-record","timestamp":"2026-03-01T09:59:50.000Z"}"#,
                USER_ASKS,
                r#"{"type":"custom-title","customTitle":"演示","timestamp":"2026-03-01T10:00:40.000Z"}"#,
            ],
        );
        assert_eq!(session.started_at_ms, at(-10));
        assert_eq!(session.ended_at_ms, at(40));
        // 缺失和无效只对对话记录计数；这里三条记录的时间都有效
        assert_eq!(session.diagnostics.timestamps_missing, 0);

        let unknown_only = parse_lines(
            "session-times-degraded",
            &[r#"{"type":"future-record","timestamp":"2026-03-01T10:00:05.000Z"}"#],
        );
        assert_eq!(
            unknown_only.status,
            ParseStatus::MetadataOnly { reason: "no_conversation_records".to_string() }
        );
        assert_eq!(unknown_only.started_at_ms, at(5), "降级时时间能取到就填");
    }

    #[test]
    fn a_utf8_bom_does_not_cost_the_first_record() {
        let mut content = vec![0xEF, 0xBB, 0xBF];
        content.extend_from_slice(USER_ASKS.as_bytes());
        let session = parse_bytes("bom", &content);
        assert_eq!(session.diagnostics.lines_invalid_json, 0);
        assert_eq!(session.turns.len(), 1);
        assert_eq!(session.turns[0].kind, TurnKind::User);

        let only_bom = parse_bytes("bom-only", &[0xEF, 0xBB, 0xBF]);
        assert_eq!(only_bom.status, ParseStatus::MetadataOnly { reason: "empty".to_string() });
    }

    /// Windows 上 Git 可能把 fixture 检出成 CRLF，真实文件也可能如此：结果不应因此改变。
    #[test]
    fn crlf_line_endings_parse_the_same() {
        let source = fixture("main/demo-session-0001.jsonl");
        let text = String::from_utf8(std::fs::read(&source).unwrap()).unwrap();
        let unix = text.replace("\r\n", "\n");
        let windows = unix.replace('\n', "\r\n");
        let directory = std::env::temp_dir().join(format!("codetrail-trace-crlf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        let mut sessions = Vec::new();
        for (name, content) in [("unix", &unix), ("windows", &windows)] {
            let path = directory.join(name).join("demo-session-0001.jsonl");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, content).unwrap();
            let mut session = parse_session_file(&path, &SessionKind::Main).unwrap();
            // 两份文件只有路径不同，比较前抹掉
            session.source_ref.path.clear();
            for turn in &mut session.turns {
                turn.source_ref.path.clear();
                for action in &mut turn.actions {
                    action.source_ref.path.clear();
                }
            }
            sessions.push(session);
        }
        std::fs::remove_dir_all(&directory).unwrap();
        assert_eq!(sessions[0].turns.len(), 7);
        assert_eq!(sessions[0].diagnostics.lines_total, 47);
        assert_eq!(sessions[0], sessions[1]);
    }

    #[test]
    fn subagent_meta_that_is_not_an_object_is_ignored() {
        let directory = std::env::temp_dir().join(format!("codetrail-trace-meta-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let meta_path = directory.join("agent-a3.meta.json");
        // 合法的 JSON，但不是对象
        std::fs::write(&meta_path, "[]").unwrap();
        let kind = SessionKind::Subagent {
            parent_session_id: "demo-session-0001".to_string(),
            meta_path: Some(meta_path),
        };
        let session = parse_session_file(&fixture(SUBAGENTS).join("agent-a3.jsonl"), &kind).unwrap();
        std::fs::remove_dir_all(&directory).unwrap();
        let parent = session.parent.unwrap();
        assert_eq!(parent.tool_call_id, None);
        assert_eq!(parent.agent_type, None);
        assert_eq!(parent.agent_id.as_deref(), Some("a3"));
    }

    #[test]
    fn unreadable_subagent_meta_is_not_an_error() {
        // 元信息文件不存在，或不是 JSON 对象
        for meta in ["agent-missing.meta.json", "agent-a3.jsonl"] {
            let session = subagent("agent-a3.jsonl", Some(meta));
            let parent = session.parent.unwrap();
            assert_eq!(parent.tool_call_id, None, "{meta}");
            assert_eq!(parent.agent_type, None, "{meta}");
            assert_eq!(session.turns.len(), 1);
        }
    }

    /// 把 fixture 复制进临时目录，当作一个会话根目录。
    fn temp_projects_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("codetrail-trace-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let source = fixture("");
        // store/ 是 N2 跨文件场景的 fixture，由 store 模块的测试自己摆放，不属于这里的目录结构
        let walker = walkdir::WalkDir::new(&source).into_iter().filter_entry(|e| e.file_name() != "store");
        for entry in walker.map(Result::unwrap) {
            let target = root.join(entry.path().strip_prefix(&source).unwrap());
            if entry.file_type().is_dir() {
                std::fs::create_dir_all(&target).unwrap();
            } else {
                std::fs::copy(entry.path(), &target).unwrap();
            }
        }
        root
    }

    fn relative(root: &Path, path: &Path) -> String {
        path.strip_prefix(root).unwrap().to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/")
    }

    // 规格「主会话与子 agent 都被列出」
    #[test]
    fn discover_lists_main_sessions_and_subagents() {
        let root = temp_projects_root("discover");
        let subagents = root.join(SUBAGENTS);
        // 不该被列出的文件：不是 jsonl、层级不对、不在 subagents 目录下、不以 agent- 开头
        std::fs::write(root.join("main/notes.txt"), "x").unwrap();
        std::fs::write(root.join("stray.jsonl"), "{}").unwrap();
        std::fs::write(subagents.join("readme.md"), "x").unwrap();
        std::fs::write(subagents.join("other-a9.jsonl"), "{}").unwrap();
        std::fs::create_dir_all(root.join("main/demo-session-0001/tool-results")).unwrap();
        std::fs::write(root.join("main/demo-session-0001/tool-results/agent-a9.jsonl"), "{}").unwrap();

        let files = discover_session_files(&root);

        let mut main: Vec<String> = Vec::new();
        let mut sub: Vec<(String, String, Option<String>)> = Vec::new();
        for file in &files {
            match &file.kind {
                SessionKind::Main => main.push(relative(&root, &file.path)),
                SessionKind::Subagent { parent_session_id, meta_path } => sub.push((
                    relative(&root, &file.path),
                    parent_session_id.clone(),
                    meta_path.as_deref().map(|meta| relative(&root, meta)),
                )),
            }
        }
        assert_eq!(
            main,
            vec!["degraded/empty.jsonl", "degraded/unknown-format.jsonl", "main/demo-session-0001.jsonl"]
        );
        let parent = "demo-session-0001".to_string();
        let under = |file: &str| format!("{SUBAGENTS}/{file}");
        assert_eq!(
            sub,
            vec![
                (under("agent-a1.jsonl"), parent.clone(), Some(under("agent-a1.meta.json"))),
                (under("agent-a2.jsonl"), parent.clone(), Some(under("agent-a2.json"))),
                (under("agent-a3.jsonl"), parent.clone(), None),
            ]
        );
        let mut sorted = files.clone();
        sorted.sort_by(|a, b| a.path.cmp(&b.path));
        assert_eq!(files, sorted, "结果按路径排序");

        // 发现的结果可以直接交给解析
        let a1 = files.iter().find(|file| file.path.ends_with("agent-a1.jsonl")).unwrap();
        let session = parse_session_file(&a1.path, &a1.kind).unwrap();
        assert_eq!(session.parent.unwrap().tool_call_id.as_deref(), Some("call-agent-1"));

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn discover_prefers_the_meta_json_name() {
        let root = temp_projects_root("discover-meta");
        let subagents = root.join(SUBAGENTS);
        std::fs::write(subagents.join("agent-a1.json"), "{}").unwrap();
        let files = discover_session_files(&root);
        let a1 = files.iter().find(|file| file.path.ends_with("agent-a1.jsonl")).unwrap();
        assert_eq!(
            a1.kind,
            SessionKind::Subagent {
                parent_session_id: "demo-session-0001".to_string(),
                meta_path: Some(subagents.join("agent-a1.meta.json")),
            }
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn discover_on_a_missing_root_is_empty() {
        let root = std::env::temp_dir().join(format!("codetrail-trace-missing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        assert!(discover_session_files(&root).is_empty());
        assert!(!root.exists(), "发现不创建任何东西");
    }

    // N2 D7：遍历出错要计数，调用方据此不做“不存在”标记
    #[test]
    fn discover_with_errors_counts_walk_errors() {
        let root = std::env::temp_dir().join(format!("codetrail-trace-missing2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (files, errors) = discover_session_files_with_errors(&root);
        assert!(files.is_empty());
        assert_eq!(errors, 1, "根目录不存在算一次遍历出错");
        let root = temp_projects_root("with-errors");
        let (files, errors) = discover_session_files_with_errors(&root);
        assert_eq!(errors, 0);
        assert_eq!(files, discover_session_files(&root));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 冒烟运行（design.md D10，proposal 验收第 8 条）：只读地解析本机真实的会话目录。
    ///
    /// 这是“测试不读用户真实数据”这条项目规则的例外，经用户确认，有三道限制：
    /// 默认跳过（`#[ignore]`，并且要设 `CODETRAIL_SMOKE=1`）；只打印汇总数字，
    /// 不打印路径、内容或任何 `Debug` 输出；CI 里不运行。改这里时不要加会带出内容的断言。
    ///
    /// 运行：`CODETRAIL_SMOKE=1 cargo test smoke_real_sessions -- --ignored --nocapture`
    #[test]
    #[ignore = "读取本机真实会话目录，需要 CODETRAIL_SMOKE=1"]
    fn smoke_real_sessions() {
        if std::env::var("CODETRAIL_SMOKE").as_deref() != Ok("1") {
            return;
        }
        let Some(home) = dirs::home_dir() else {
            println!("smoke: 找不到用户主目录");
            return;
        };
        let files = discover_session_files(&home.join(".claude").join("projects"));

        let (mut main_files, mut subagent_files, mut subagents_with_meta) = (0u32, 0u32, 0u32);
        let (mut unreadable, mut full) = (0u32, 0u32);
        let mut metadata_only: BTreeMap<String, u32> = BTreeMap::new();
        let mut turns: BTreeMap<String, u32> = BTreeMap::new();
        let mut actions: BTreeMap<ActionKind, u32> = BTreeMap::new();
        let (mut touches_read, mut touches_write) = (0u32, 0u32);
        let (mut actions_without_result, mut actions_with_error) = (0u32, 0u32);
        let (mut sessions_with_copied_history, mut parents_with_call, mut parents_with_agent_id) = (0u32, 0u32, 0u32);
        let mut total = crate::trace::model::Diagnostics::default();
        let mut unknown_type_names: HashSet<String> = HashSet::new();
        let mut record_ids: HashMap<String, u32> = HashMap::new();
        let mut call_ids: HashMap<String, u32> = HashMap::new();
        let mut models: HashSet<String> = HashSet::new();

        for file in &files {
            match &file.kind {
                SessionKind::Main => main_files += 1,
                SessionKind::Subagent { meta_path, .. } => {
                    subagent_files += 1;
                    subagents_with_meta += u32::from(meta_path.is_some());
                }
            }
            let Ok(session) = parse_session_file(&file.path, &file.kind) else {
                unreadable += 1;
                continue;
            };
            match &session.status {
                ParseStatus::Full => full += 1,
                ParseStatus::MetadataOnly { reason } => *metadata_only.entry(reason.clone()).or_insert(0) += 1,
            }
            sessions_with_copied_history += u32::from(session.observed_session_ids.len() > 1);
            if let Some(parent) = &session.parent {
                parents_with_call += u32::from(parent.tool_call_id.is_some());
                parents_with_agent_id += u32::from(parent.agent_id.is_some());
            }
            models.extend(session.models.iter().cloned());
            for turn in &session.turns {
                *turns.entry(label(&turn.kind)).or_insert(0) += 1;
                if let Some(id) = &turn.record_id {
                    *record_ids.entry(id.clone()).or_insert(0) += 1;
                }
                for action in &turn.actions {
                    *actions.entry(action.kind).or_insert(0) += 1;
                    *call_ids.entry(action.call_id.clone()).or_insert(0) += 1;
                    actions_without_result += u32::from(action.completed_at_ms.is_none() && action.output.is_none());
                    actions_with_error += u32::from(action.is_error == Some(true));
                    for touch in &action.file_touches {
                        match touch.access {
                            FileAccess::Read => touches_read += 1,
                            FileAccess::Write => touches_write += 1,
                        }
                    }
                }
            }
            let d = &session.diagnostics;
            total.lines_total += d.lines_total;
            total.lines_invalid_json += d.lines_invalid_json;
            total.records_duplicate += d.records_duplicate;
            total.actions_duplicate += d.actions_duplicate;
            total.results_duplicate += d.results_duplicate;
            total.results_without_call += d.results_without_call;
            total.actions_without_id += d.actions_without_id;
            total.records_ignored_type += d.records_ignored_type;
            total.records_meta += d.records_meta;
            total.records_sidechain_in_main += d.records_sidechain_in_main;
            total.timestamps_missing += d.timestamps_missing;
            total.timestamps_invalid += d.timestamps_invalid;
            for (name, count) in &d.records_unknown_type {
                unknown_type_names.insert(name.clone());
                *total.records_unknown_type.entry("total".to_string()).or_insert(0) += count;
            }
            for (marker, count) in &d.records_non_human_input {
                *total.records_non_human_input.entry(marker.clone()).or_insert(0) += count;
            }
        }

        // 同一个标识出现在多个文件里的多余次数：出现总数减去不同标识的个数
        let repeats = |ids: &HashMap<String, u32>| ids.values().sum::<u32>() - ids.len() as u32;
        let unknown_total = total.records_unknown_type.get("total").copied().unwrap_or(0);

        println!("smoke: files main={main_files} subagent={subagent_files} subagent_with_meta={subagents_with_meta}");
        println!("smoke: status full={full} unreadable={unreadable}");
        for (reason, count) in &metadata_only {
            // reason 是解析器自己的常量，不是文件内容
            println!("smoke: status metadata_only[{reason}]={count}");
        }
        for (kind, count) in &turns {
            println!("smoke: turns {kind}={count}");
        }
        for (kind, count) in &actions {
            println!("smoke: actions {}={count}", label(kind));
        }
        println!("smoke: actions without_result={actions_without_result} with_error={actions_with_error}");
        println!("smoke: file_touches read={touches_read} write={touches_write}");
        println!("smoke: models distinct={}", models.len());
        println!("smoke: sessions_with_copied_history={sessions_with_copied_history}");
        println!("smoke: subagent parents with_tool_call_id={parents_with_call} with_agent_id={parents_with_agent_id}");
        println!(
            "smoke: cross_file repeated_turn_record_ids={} repeated_call_ids={}",
            repeats(&record_ids),
            repeats(&call_ids)
        );
        println!(
            "smoke: diag lines_total={} lines_invalid_json={} records_duplicate={} actions_duplicate={} results_duplicate={} results_without_call={} actions_without_id={}",
            total.lines_total,
            total.lines_invalid_json,
            total.records_duplicate,
            total.actions_duplicate,
            total.results_duplicate,
            total.results_without_call,
            total.actions_without_id
        );
        println!(
            "smoke: diag records_ignored_type={} records_meta={} records_sidechain_in_main={} timestamps_missing={} timestamps_invalid={}",
            total.records_ignored_type,
            total.records_meta,
            total.records_sidechain_in_main,
            total.timestamps_missing,
            total.timestamps_invalid
        );
        println!(
            "smoke: diag records_unknown_type total={unknown_total} distinct_names={}",
            unknown_type_names.len()
        );
        for (marker, count) in &total.records_non_human_input {
            // marker 是解析器自己的常量
            println!("smoke: diag non_human_input[{marker}]={count}");
        }
    }

    /// 枚举值序列化后的名字，只给冒烟运行的汇总用。
    fn label<T: serde::Serialize>(value: &T) -> String {
        serde_json::to_value(value).unwrap().as_str().unwrap().to_string()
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
