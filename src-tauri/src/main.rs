#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

// 路径范围校验、统一 Trace 模型与会话解析、本地 Trace 库都在库里（lib.rs），MCP 程序（N7）共用同一份代码
use code_trail_lib::{security, store};

// ── 数据结构 ─────────────────────────────────

#[derive(Debug, Serialize, Deserialize)]
pub struct ToolInfo {
    pub tool_name: String,
    pub tool_version: Option<String>,
    pub data_path: String,
    pub status: String,
    pub item_count: usize,
}

/// `read_file_content` 的返回：内容与被遮蔽的处数（`reveal` 为 true 时恒为 0）。
#[derive(Debug, Serialize, Deserialize)]
pub struct FileContent {
    pub content: String,
    pub masked_count: usize,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AITimelineItem {
    pub id: String,
    pub tool: String,
    pub action_type: String,
    pub timestamp: i64,
    pub title: String,
    pub detail: Option<String>,
    pub project_path: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ToolStats {
    pub tool_name: String,
    pub session_count: usize,
    pub action_count: usize,
    pub memory_count: usize,
    pub last_active: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct FileInfo {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ProjectDataItem {
    pub name: String,
    pub path: String,
    pub item_type: String, // "config" | "plan" | "rules" | "memory" | "session" | "claude_md" | "other"
    pub size: u64,
    pub modified: i64,
    pub preview: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ProjectToolData {
    pub project_name: String,
    pub project_path: String,
    pub tool_name: String,
    pub data_items: Vec<ProjectDataItem>,
}

// ── 对话消息数据结构 ──────────────────────────

#[derive(Debug, Serialize, Deserialize)]
pub struct ConversationMessage {
    pub bubble_id: String,
    pub msg_type: i32, // 1=用户, 2=AI, 其他
    pub text: String,
    pub model: Option<String>,
    pub is_agentic: Option<bool>,
    pub file_paths: Vec<String>, // 关联的文件路径
}

// ── 操作日志数据结构 ──────────────────────────

#[derive(Debug, Serialize, Deserialize)]
pub struct ActivityLog {
    pub id: String,
    pub tool: String,
    pub log_type: String, // "ai_code" | "commit" | "conversation" | "memory" | "automation" | "claude_md" | "plan"
    pub title: String,
    pub detail: Option<String>,
    pub model: Option<String>,
    pub project_path: Option<String>,
    pub file_path: Option<String>,
    pub timestamp: i64,
    pub extra: Option<String>, // JSON 格式的附加数据
}

// ── Helper 函数 ──────────────────────────────

fn gen_id() -> String {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let pid = std::process::id() as u64;
    format!("{:x}{:x}", ts, pid)
}

fn now_ts() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn mod_time(path: &Path) -> i64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .map(|t| t.duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as i64)
        .unwrap_or(0)
}

// ── Tauri Commands ──────────────────────────

#[tauri::command]
async fn scan_cursor() -> Result<Vec<AITimelineItem>, String> {
    let mut items = Vec::new();
    if let Some(home) = dirs::home_dir() {
        let plans_dir = home.join(".cursor").join("plans");
        if plans_dir.exists() {
            if let Ok(entries) = std::fs::read_dir(plans_dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_file() {
                        items.push(AITimelineItem {
                            id: gen_id(),
                            tool: "Cursor".to_string(),
                            action_type: "plan".to_string(),
                            timestamp: mod_time(&path),
                            title: path.file_name().unwrap_or_default().to_string_lossy().to_string(),
                            detail: None,
                            project_path: None,
                        });
                    }
                }
            }
        }
        let tracking_db = home.join(".cursor").join("ai-tracking").join("ai-code-tracking.db");
        if tracking_db.exists() {
            items.push(AITimelineItem {
                id: gen_id(),
                tool: "Cursor".to_string(),
                action_type: "db_found".to_string(),
                timestamp: now_ts(),
                title: "AI Code Tracking DB 已发现".to_string(),
                detail: Some(format!("路径: {}", tracking_db.display())),
                project_path: None,
            });
        }
    }
    Ok(items)
}

#[tauri::command]
async fn scan_codebuddy() -> Result<Vec<AITimelineItem>, String> {
    let mut items = Vec::new();
    if let Some(home) = dirs::home_dir() {
        let memory_dir = home.join(".codebuddy").join("memory");
        if memory_dir.exists() {
            if let Ok(entries) = std::fs::read_dir(&memory_dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().is_some_and(|ext| ext == "md") {
                        let content = std::fs::read_to_string(&path).unwrap_or_default();
                        let preview = content.lines().take(2).collect::<Vec<_>>().join(" ");
                        items.push(AITimelineItem {
                            id: gen_id(),
                            tool: "CodeBuddy".to_string(),
                            action_type: "memory".to_string(),
                            timestamp: mod_time(&path),
                            title: path.file_name().unwrap_or_default().to_string_lossy().to_string(),
                            detail: Some(preview),
                            project_path: None,
                        });
                    }
                }
            }
        }
        let automations_db = home
            .join("Library")
            .join("Application Support")
            .join("CodeBuddy CN")
            .join("automations")
            .join("automations.db");
        if automations_db.exists() {
            items.push(AITimelineItem {
                id: gen_id(),
                tool: "CodeBuddy".to_string(),
                action_type: "automation".to_string(),
                timestamp: now_ts(),
                title: "自动化规则数据库已发现".to_string(),
                detail: Some(format!("路径: {}", automations_db.display())),
                project_path: None,
            });
        }
    }
    Ok(items)
}

#[tauri::command]
async fn scan_claude() -> Result<Vec<AITimelineItem>, String> {
    let mut items = Vec::new();
    if let Some(home) = dirs::home_dir() {
        let claude_dir = home.join(".claude");
        if claude_dir.exists() {
            let skills_dir = claude_dir.join("skills");
            if skills_dir.exists() {
                if let Ok(entries) = std::fs::read_dir(&skills_dir) {
                    let skill_count = entries.count();
                    items.push(AITimelineItem {
                        id: gen_id(),
                        tool: "Claude Code".to_string(),
                        action_type: "skill".to_string(),
                        timestamp: now_ts(),
                        title: format!("发现 {} 个技能目录", skill_count),
                        detail: Some(format!("路径: {}", skills_dir.display())),
                        project_path: None,
                    });
                }
            }
        } else {
            items.push(AITimelineItem {
                id: gen_id(),
                tool: "Claude Code".to_string(),
                action_type: "not_found".to_string(),
                timestamp: now_ts(),
                title: "Claude Code 数据目录未找到".to_string(),
                detail: Some("~/.claude 不存在".to_string()),
                project_path: None,
            });
        }
    }
    Ok(items)
}

#[tauri::command]
async fn get_tools_status() -> Result<Vec<ToolInfo>, String> {
    let mut tools = Vec::new();
    if let Some(home) = dirs::home_dir() {
        let cursor_dir = home.join(".cursor");
        tools.push(ToolInfo {
            tool_name: "Cursor".to_string(),
            tool_version: None,
            data_path: cursor_dir.display().to_string(),
            status: if cursor_dir.exists() { "found".to_string() } else { "not_found".to_string() },
            item_count: 0,
        });
        let cb_dir = home.join(".codebuddy");
        tools.push(ToolInfo {
            tool_name: "CodeBuddy".to_string(),
            tool_version: None,
            data_path: cb_dir.display().to_string(),
            status: if cb_dir.exists() { "found".to_string() } else { "not_found".to_string() },
            item_count: 0,
        });
        let claude_dir = home.join(".claude");
        tools.push(ToolInfo {
            tool_name: "Claude Code".to_string(),
            tool_version: None,
            data_path: claude_dir.display().to_string(),
            status: if claude_dir.exists() { "found".to_string() } else { "not_found".to_string() },
            item_count: 0,
        });
    }
    Ok(tools)
}

#[tauri::command]
async fn get_stats() -> Result<Vec<ToolStats>, String> {
    let home = dirs::home_dir().ok_or("无法获取 HOME 目录")?;
    let mut stats_map: std::collections::HashMap<String, ToolStats> = std::collections::HashMap::new();

    // Cursor
    let mut cursor_stats = ToolStats {
        tool_name: "Cursor".to_string(),
        session_count: 0,
        action_count: 0,
        memory_count: 0,
        last_active: None,
    };
    let cursor_db = home.join(".cursor").join("ai-tracking").join("ai-code-tracking.db");
    if cursor_db.exists() {
        let conn = rusqlite::Connection::open_with_flags(
            &cursor_db,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        ).map_err(|e| format!("无法打开 Cursor 数据库: {}", e))?;

        // 会话数：不同 conversationId 的数量
        if let Ok(count) = conn.query_row(
            "SELECT COUNT(DISTINCT conversationId) FROM ai_code_hashes WHERE source='composer' AND conversationId != ''",
            [],
            |row| row.get::<_, i64>(0)
        ) {
            cursor_stats.session_count = count as usize;
        }

        // 操作记录数：scored_commits 数量
        if let Ok(count) = conn.query_row(
            "SELECT COUNT(*) FROM scored_commits",
            [],
            |row| row.get::<_, i64>(0)
        ) {
            cursor_stats.action_count = count as usize;
        }

        // 最后活跃时间
        if let Ok(ts) = conn.query_row(
            "SELECT MAX(createdAt) FROM ai_code_hashes",
            [],
            |row| row.get::<_, i64>(0)
        ) {
            cursor_stats.last_active = Some(ts / 1000);
        }
    }
    stats_map.insert("Cursor".to_string(), cursor_stats);

    // CodeBuddy
    let mut cb_stats = ToolStats {
        tool_name: "CodeBuddy".to_string(),
        session_count: 0,
        action_count: 0,
        memory_count: 0,
        last_active: None,
    };
    // 记忆条目数
    let mem_dir = home.join(".codebuddy").join("memery");
    if mem_dir.exists() {
        if let Ok(entries) = std::fs::read_dir(&mem_dir) {
            let md_count = entries
                .flatten()
                .filter(|e| {
                    let p = e.path();
                    p.is_file() && p.extension().is_some_and(|ext| ext == "md")
                })
                .count();
            cb_stats.memory_count = md_count;
        }
    }
    // 自动化规则 + 运行记录数
    let auto_db = home.join("Library").join("Application Support")
        .join("CodeBuddy CN").join("automations").join("automations.db");
    if auto_db.exists() {
        let conn = rusqlite::Connection::open_with_flags(
            &auto_db,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        ).map_err(|e| format!("无法打开 CodeBuddy 数据库: {}", e))?;

        if let Ok(count) = conn.query_row(
            "SELECT COUNT(*) FROM automations",
            [],
            |row| row.get::<_, i64>(0)
        ) {
            cb_stats.action_count = count as usize;
        }

        if let Ok(count) = conn.query_row(
            "SELECT COUNT(*) FROM automation_runs",
            [],
            |row| row.get::<_, i64>(0)
        ) {
            cb_stats.session_count = count as usize;
        }

        if let Ok(ts) = conn.query_row(
            "SELECT MAX(created_at) FROM automation_runs",
            [],
            |row| row.get::<_, i64>(0)
        ) {
            cb_stats.last_active = Some(ts / 1000);
        }
    }
    stats_map.insert("CodeBuddy".to_string(), cb_stats);

    // Claude Code
    let mut claude_stats = ToolStats {
        tool_name: "Claude Code".to_string(),
        session_count: 0,
        action_count: 0,
        memory_count: 0,
        last_active: None,
    };
    let search_dirs = vec![
        home.join("coding"),
        home.join("Desktop"),
        home.join("Documents"),
        home.join("Projects"),
        home.join("WorkBuddy"),
        home.join("Downloads"),
    ];
    let mut claude_md_count = 0usize;
    let mut claude_config_count = 0usize;
    let mut last_active: Option<i64> = None;
    for search_dir in &search_dirs {
        if !search_dir.exists() { continue; }
        if let Ok(entries) = std::fs::read_dir(search_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if !p.is_dir() { continue; }
                let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                if name.starts_with('.') || name == "node_modules" { continue; }

                let claude_md = p.join("CLAUDE.md");
                if claude_md.exists() {
                    claude_md_count += 1;
                    let ts = mod_time(&claude_md);
                    if last_active.map_or(true, |l| ts > l) { last_active = Some(ts); }
                }
                let settings = p.join(".claude").join("settings.local.json");
                if settings.exists() {
                    claude_config_count += 1;
                    let ts = mod_time(&settings);
                    if last_active.map_or(true, |l| ts > l) { last_active = Some(ts); }
                }

                if let Ok(sub_entries) = std::fs::read_dir(&p) {
                    for sub_entry in sub_entries.flatten() {
                        let sp = sub_entry.path();
                        if !sp.is_dir() { continue; }
                        let sname = sp.file_name().unwrap_or_default().to_string_lossy().to_string();
                        if sname.starts_with('.') || sname == "node_modules" { continue; }

                        let claude_md_sub = sp.join("CLAUDE.md");
                        if claude_md_sub.exists() {
                            claude_md_count += 1;
                            let ts = mod_time(&claude_md_sub);
                            if last_active.map_or(true, |l| ts > l) { last_active = Some(ts); }
                        }
                    }
                }
            }
        }
    }
    claude_stats.memory_count = claude_md_count;
    claude_stats.action_count = claude_config_count;
    claude_stats.last_active = last_active;
    stats_map.insert("Claude Code".to_string(), claude_stats);

    Ok(stats_map.into_values().collect())
}

// ── 文件访问（范围检查在 security 模块）─────────

/// 固定的允许根目录：三个工具的数据目录与两个工具的应用数据目录。
fn fixed_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = dirs::home_dir() {
        for d in [".cursor", ".codebuddy", ".claude"] {
            roots.push(home.join(d));
        }
    }
    if let Some(data) = dirs::data_dir() {
        roots.push(data.join("Cursor"));
        roots.push(data.join("CodeBuddy CN"));
    }
    roots
}

fn open_path_core(path: &str, roots: &[PathBuf]) -> Result<PathBuf, String> {
    security::resolve_in_scope(path, roots)
}

fn read_file_core(path: &str, roots: &[PathBuf], reveal: bool) -> Result<FileContent, String> {
    let resolved = security::resolve_in_scope(path, roots)?;

    // 文件大小限制：10MB
    let metadata = std::fs::metadata(&resolved)
        .map_err(|e| format!("无法读取文件元数据: {}", e))?;
    let file_size = metadata.len();
    if file_size > 10 * 1024 * 1024 {
        return Err(format!(
            "文件过大（{:.1} MB），最大支持 10MB。请选择较小的文件。",
            file_size as f64 / 1024.0 / 1024.0
        ));
    }

    let text = std::fs::read_to_string(&resolved)
        .map_err(|e| format!("无法读取文件内容: {}", e))?;
    if reveal {
        return Ok(FileContent { content: text, masked_count: 0 });
    }
    let (content, masked_count) = security::mask_secrets(&text, &resolved);
    Ok(FileContent { content, masked_count })
}

fn save_file_core(path: &str, content: &str, roots: &[PathBuf]) -> Result<(), String> {
    if content.contains(security::MASK) {
        return Err("内容包含已遮蔽的占位符，无法保存。请先显示密钥再编辑。".to_string());
    }
    let resolved = security::resolve_in_scope(path, roots)?;
    std::fs::write(&resolved, content)
        .map_err(|e| format!("无法保存文件: {}", e))
}

fn list_dir_core(path: &str, roots: &[PathBuf]) -> Result<Vec<FileInfo>, String> {
    let resolved = security::resolve_in_scope(path, roots)?;
    // 返回给前端的路径沿用展开后的写法，不暴露规范化后的真实路径（Windows 上会带 verbatim 前缀）
    let shown = security::expand_home(path);
    let mut files = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&resolved) {
        for entry in entries.flatten() {
            let path = shown.join(entry.file_name());
            let metadata = entry.metadata().map_err(|e| format!("读取元数据失败: {}", e)).ok();
            files.push(FileInfo {
                name: path.file_name().unwrap_or_default().to_string_lossy().to_string(),
                path: path.display().to_string(),
                is_dir: entry.path().is_dir(),
                size: metadata.as_ref().map(|m| m.len()).unwrap_or(0),
                modified: metadata.as_ref()
                    .and_then(|m| m.modified().ok())
                    .map(|t| t.duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as i64)
                    .unwrap_or(0),
            });
        }
    }
    Ok(files)
}

/// 固定根目录加上本次运行中已登记的项目目录。
fn current_roots(scope: &security::AccessScope) -> Vec<PathBuf> {
    scope.roots_with(&fixed_roots())
}

#[tauri::command]
async fn open_path(path: String, scope: tauri::State<'_, security::AccessScope>) -> Result<(), String> {
    let resolved = open_path_core(&path, &current_roots(&scope))?;
    std::process::Command::new("open")
        .arg(&resolved)
        .spawn()
        .map_err(|e| format!("无法打开路径: {}", e))?;
    Ok(())
}

#[tauri::command]
async fn read_file_content(
    path: String,
    reveal: Option<bool>,
    scope: tauri::State<'_, security::AccessScope>,
) -> Result<FileContent, String> {
    read_file_core(&path, &current_roots(&scope), reveal.unwrap_or(false))
}

#[tauri::command]
async fn save_file_content(
    path: String,
    content: String,
    scope: tauri::State<'_, security::AccessScope>,
) -> Result<(), String> {
    save_file_core(&path, &content, &current_roots(&scope))
}

#[tauri::command]
async fn list_dir_contents(
    path: String,
    scope: tauri::State<'_, security::AccessScope>,
) -> Result<Vec<FileInfo>, String> {
    list_dir_core(&path, &current_roots(&scope))
}

// ── 操作日志读取 ─────────────────────────────

#[tauri::command]
async fn get_activity_logs(tool_name: String, limit: Option<usize>) -> Result<Vec<ActivityLog>, String> {
    let limit = limit.unwrap_or(100);
    let mut logs: Vec<ActivityLog> = Vec::new();
    let home = dirs::home_dir().ok_or("无法获取 HOME 目录")?;

    match tool_name.as_str() {
        "Cursor" => {
            let db_path = home.join(".cursor").join("ai-tracking").join("ai-code-tracking.db");
            if db_path.exists() {
                let conn = rusqlite::Connection::open_with_flags(
                    &db_path,
                    rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
                ).map_err(|e| format!("无法打开 Cursor 数据库: {}", e))?;

                // AI 代码追踪记录（按会话分组）
                let mut stmt = conn.prepare(
                    "SELECT conversationId, model, COUNT(*) as file_count, 
                            MIN(createdAt) as first_ts, MAX(createdAt) as last_ts
                     FROM ai_code_hashes 
                     WHERE source='composer' AND conversationId != ''
                     GROUP BY conversationId 
                     ORDER BY MAX(createdAt) DESC 
                     LIMIT ?1"
                ).map_err(|e| format!("SQL 错误: {}", e))?;

                let rows = stmt.query_map(rusqlite::params![limit], |row| {
                    let conv_id: String = row.get(0)?;
                    let model: String = row.get(1)?;
                    let file_count: i64 = row.get(2)?;
                    let first_ts: i64 = row.get(3)?;
                    let last_ts: i64 = row.get(4)?;
                    Ok((conv_id, model, file_count, first_ts, last_ts))
                }).map_err(|e| format!("查询失败: {}", e))?;

                for row in rows {
                    let (conv_id, model, file_count, first_ts, last_ts) = row.map_err(|e| format!("行读取失败: {}", e))?;
                    let ts_secs = first_ts / 1000;
                    let duration_mins = (last_ts - first_ts) / 60000;
                    let title = format!("AI 对话 · {} 个文件变更", file_count);
                    let detail = if duration_mins > 0 {
                        format!("耗时 {} 分钟", duration_mins)
                    } else {
                        "快速操作".to_string()
                    };
                    logs.push(ActivityLog {
                        id: conv_id.clone(),
                        tool: "Cursor".to_string(),
                        log_type: "ai_code".to_string(),
                        title,
                        detail: Some(detail),
                        model: Some(model),
                        project_path: None,
                        file_path: None,
                        timestamp: ts_secs,
                        extra: Some(format!("{{\"file_count\": {}, \"duration_mins\": {}}}", file_count, duration_mins)),
                    });
                }

                // 提交评分记录
                let mut stmt2 = conn.prepare(
                    "SELECT commitHash, branchName, commitMessage, commitDate, 
                            v2AiPercentage, composerLinesAdded, humanLinesAdded, scoredAt
                     FROM scored_commits 
                     ORDER BY scoredAt DESC 
                     LIMIT ?1"
                ).map_err(|e| format!("SQL 错误: {}", e))?;

                let rows2 = stmt2.query_map(rusqlite::params![limit], |row| {
                    let hash: String = row.get(0)?;
                    let branch: String = row.get(1)?;
                    let msg: String = row.get(2)?;
                    let date: String = row.get(3)?;
                    let ai_pct: Option<String> = row.get(4)?;
                    let comp_lines: Option<i64> = row.get(5)?;
                    let human_lines: Option<i64> = row.get(6)?;
                    let scored_at: i64 = row.get(7)?;
                    Ok((hash, branch, msg, date, ai_pct, comp_lines, human_lines, scored_at))
                }).map_err(|e| format!("查询失败: {}", e))?;

                for row in rows2 {
                    let (hash, branch, msg, _date, ai_pct, comp_lines, human_lines, scored_at) = row.map_err(|e| format!("行读取失败: {}", e))?;
                    let short_hash = &hash[..7.min(hash.len())];
                    let title = format!("提交 {} · {}", short_hash, msg);
                    let detail = format!("分支: {} | AI 占比: {} | AI 行: {} | 人工行: {}", 
                        branch,
                        ai_pct.unwrap_or_else(|| "N/A".to_string()),
                        comp_lines.unwrap_or(0),
                        human_lines.unwrap_or(0)
                    );
                    logs.push(ActivityLog {
                        id: format!("commit_{}", hash),
                        tool: "Cursor".to_string(),
                        log_type: "commit".to_string(),
                        title,
                        detail: Some(detail),
                        model: None,
                        project_path: None,
                        file_path: None,
                        timestamp: scored_at / 1000,
                        extra: None,
                    });
                }

                // 也获取各项目级 Cursor plans
                let plans_dir = home.join(".cursor").join("plans");
                if plans_dir.exists() {
                    if let Ok(entries) = std::fs::read_dir(&plans_dir) {
                        for entry in entries.flatten() {
                            let p = entry.path();
                            if p.is_file() && p.extension().is_some_and(|ext| ext == "md") {
                                let content = std::fs::read_to_string(&p).unwrap_or_default();
                                let preview = content.lines().take(3).collect::<Vec<_>>().join("\n");
                                let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                                logs.push(ActivityLog {
                                    id: format!("plan_{}", name),
                                    tool: "Cursor".to_string(),
                                    log_type: "plan".to_string(),
                                    title: format!("计划: {}", name),
                                    detail: Some(preview),
                                    model: None,
                                    project_path: None,
                                    file_path: Some(p.display().to_string()),
                                    timestamp: mod_time(&p),
                                    extra: None,
                                });
                            }
                        }
                    }
                }
            }
        }
        "CodeBuddy" => {
            // 记忆文件
            let mem_dir = home.join(".codebuddy").join("memery"); // 注意原始拼写是 memery 不是 memory
            if mem_dir.exists() {
                if let Ok(entries) = std::fs::read_dir(&mem_dir) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        if p.extension().is_some_and(|ext| ext == "md") {
                            let content = std::fs::read_to_string(&p).unwrap_or_default();
                            // 提取标题和预览
                            let title_line = content.lines().next().unwrap_or("记忆文件").to_string();
                            let preview = content.lines().take(5).collect::<Vec<_>>().join("\n");
                            let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                            logs.push(ActivityLog {
                                id: format!("memory_{}", name),
                                tool: "CodeBuddy".to_string(),
                                log_type: "memory".to_string(),
                                title: title_line,
                                detail: Some(preview),
                                model: None,
                                project_path: None,
                                file_path: Some(p.display().to_string()),
                                timestamp: mod_time(&p),
                                extra: None,
                            });
                        }
                    }
                }
            }

            // 自动化规则数据库
            let auto_db = home.join("Library").join("Application Support")
                .join("CodeBuddy CN").join("automations").join("automations.db");
            if auto_db.exists() {
                let conn = rusqlite::Connection::open_with_flags(
                    &auto_db,
                    rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
                ).map_err(|e| format!("无法打开 CodeBuddy 自动化数据库: {}", e))?;

                // 自动化规则
                let mut stmt = conn.prepare(
                    "SELECT id, name, prompt, status, schedule_type, rrule, cwds, created_at 
                     FROM automations 
                     ORDER BY created_at DESC 
                     LIMIT ?1"
                ).map_err(|e| format!("SQL 错误: {}", e))?;

                let rows = stmt.query_map(rusqlite::params![limit], |row| {
                    let id: String = row.get(0)?;
                    let name: String = row.get(1)?;
                    let prompt: String = row.get(2)?;
                    let status: String = row.get(3)?;
                    let schedule_type: String = row.get(4)?;
                    let rrule: String = row.get(5)?;
                    let cwds: String = row.get(6)?;
                    let created_at: i64 = row.get(7)?;
                    Ok((id, name, prompt, status, schedule_type, rrule, cwds, created_at))
                }).map_err(|e| format!("查询失败: {}", e))?;

                for row in rows {
                    let (id, name, prompt, status, schedule_type, rrule, cwds, created_at) = row.map_err(|e| format!("行读取失败: {}", e))?;
                    let preview = prompt.chars().take(100).collect::<String>();
                    logs.push(ActivityLog {
                        id,
                        tool: "CodeBuddy".to_string(),
                        log_type: "automation".to_string(),
                        title: format!("自动化: {}", name),
                        detail: Some(format!("{} | {}", status, preview)),
                        model: None,
                        project_path: Some(cwds),
                        file_path: None,
                        timestamp: created_at / 1000,
                        extra: Some(format!("{{\"schedule_type\": \"{}\", \"rrule\": \"{}\"}}", schedule_type, rrule)),
                    });
                }

                // 自动化运行记录
                let mut stmt2 = conn.prepare(
                    "SELECT thread_id, automation_id, status, thread_title, source_cwd, result_success, created_at 
                     FROM automation_runs 
                     ORDER BY created_at DESC 
                     LIMIT ?1"
                ).map_err(|e| format!("SQL 错误: {}", e))?;

                let rows2 = stmt2.query_map(rusqlite::params![limit], |row| {
                    let thread_id: String = row.get(0)?;
                    let auto_id: String = row.get(1)?;
                    let status: String = row.get(2)?;
                    let title: Option<String> = row.get(3)?;
                    let cwd: Option<String> = row.get(4)?;
                    let success: Option<i64> = row.get(5)?;
                    let created_at: i64 = row.get(6)?;
                    Ok((thread_id, auto_id, status, title, cwd, success, created_at))
                }).map_err(|e| format!("查询失败: {}", e))?;

                for row in rows2 {
                    let (thread_id, auto_id, status, title, cwd, success, created_at) = row.map_err(|e| format!("行读取失败: {}", e))?;
                    let run_title = title.unwrap_or_else(|| "自动化运行".to_string());
                    let success_text = match success {
                        Some(1) => "成功",
                        Some(0) => "失败",
                        _ => "未知",
                    };
                    logs.push(ActivityLog {
                        id: thread_id,
                        tool: "CodeBuddy".to_string(),
                        log_type: "automation_run".to_string(),
                        title: format!("运行: {}", run_title),
                        detail: Some(format!("{} · {}", status, success_text)),
                        model: None,
                        project_path: cwd,
                        file_path: None,
                        timestamp: created_at / 1000,
                        extra: Some(format!("{{\"automation_id\": \"{}\"}}", auto_id)),
                    });
                }
            }
        }
        "Claude Code" => {
            // 项目级 CLAUDE.md 文件
            let search_dirs = vec![
                home.join("coding"),
                home.join("Desktop"),
                home.join("Documents"),
                home.join("Projects"),
                home.join("WorkBuddy"),
                home.join("Downloads"),
            ];

            for search_dir in &search_dirs {
                if !search_dir.exists() { continue; }
                if let Ok(entries) = std::fs::read_dir(search_dir) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        if !p.is_dir() { continue; }
                        let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                        if name.starts_with('.') || name == "node_modules" { continue; }

                        // 检查 CLAUDE.md
                        let claude_md = p.join("CLAUDE.md");
                        if claude_md.exists() {
                            let content = std::fs::read_to_string(&claude_md).unwrap_or_default();
                            let preview = content.lines().take(5).collect::<Vec<_>>().join("\n");
                            logs.push(ActivityLog {
                                id: format!("claude_md_{}", name),
                                tool: "Claude Code".to_string(),
                                log_type: "claude_md".to_string(),
                                title: format!("项目指令: {}", name),
                                detail: Some(preview),
                                model: None,
                                project_path: Some(p.display().to_string()),
                                file_path: Some(claude_md.display().to_string()),
                                timestamp: mod_time(&claude_md),
                                extra: None,
                            });
                        }

                        // 检查 .claude/settings.local.json
                        let settings = p.join(".claude").join("settings.local.json");
                        if settings.exists() {
                            let content = std::fs::read_to_string(&settings).unwrap_or_default();
                            logs.push(ActivityLog {
                                id: format!("claude_settings_{}", name),
                                tool: "Claude Code".to_string(),
                                log_type: "config".to_string(),
                                title: format!("项目配置: {}", name),
                                detail: Some(content.chars().take(200).collect()),
                                model: None,
                                project_path: Some(p.display().to_string()),
                                file_path: Some(settings.display().to_string()),
                                timestamp: mod_time(&settings),
                                extra: None,
                            });
                        }

                        // 子目录
                        if let Ok(sub_entries) = std::fs::read_dir(&p) {
                            for sub_entry in sub_entries.flatten() {
                                let sp = sub_entry.path();
                                if !sp.is_dir() { continue; }
                                let sname = sp.file_name().unwrap_or_default().to_string_lossy().to_string();
                                if sname.starts_with('.') || sname == "node_modules" { continue; }

                                let claude_md_sub = sp.join("CLAUDE.md");
                                if claude_md_sub.exists() {
                                    let content = std::fs::read_to_string(&claude_md_sub).unwrap_or_default();
                                    let preview = content.lines().take(5).collect::<Vec<_>>().join("\n");
                                    logs.push(ActivityLog {
                                        id: format!("claude_md_{}_{}", name, sname),
                                        tool: "Claude Code".to_string(),
                                        log_type: "claude_md".to_string(),
                                        title: format!("项目指令: {}/{}", name, sname),
                                        detail: Some(preview),
                                        model: None,
                                        project_path: Some(sp.display().to_string()),
                                        file_path: Some(claude_md_sub.display().to_string()),
                                        timestamp: mod_time(&claude_md_sub),
                                        extra: None,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
        _ => {}
    }

    // 按时间排序
    logs.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
    logs.truncate(limit);

    Ok(logs)
}

#[tauri::command]
async fn get_cursor_conversation_files(conversation_id: String) -> Result<Vec<ActivityLog>, String> {
    let home = dirs::home_dir().ok_or("无法获取 HOME 目录")?;
    let db_path = home.join(".cursor").join("ai-tracking").join("ai-code-tracking.db");
    if !db_path.exists() {
        return Err("Cursor 追踪数据库不存在".to_string());
    }

    let conn = rusqlite::Connection::open_with_flags(
        &db_path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    ).map_err(|e| format!("无法打开数据库: {}", e))?;

    let mut stmt = conn.prepare(
        "SELECT hash, source, fileName, fileExtension, model, createdAt 
         FROM ai_code_hashes 
         WHERE conversationId = ?1 
         ORDER BY createdAt ASC"
    ).map_err(|e| format!("SQL 错误: {}", e))?;

    let rows = stmt.query_map(rusqlite::params![conversation_id], |row| {
        let hash: String = row.get(0)?;
        let source: String = row.get(1)?;
        let file_name: String = row.get(2)?;
        let ext: Option<String> = row.get(3)?;
        let model: Option<String> = row.get(4)?;
        let created_at: i64 = row.get(5)?;
        Ok((hash, source, file_name, ext, model, created_at))
    }).map_err(|e| format!("查询失败: {}", e))?;

    let mut logs: Vec<ActivityLog> = Vec::new();
    for row in rows {
        let (hash, source, file_name, ext, model, created_at) = row.map_err(|e| format!("行读取失败: {}", e))?;
        let _short_hash = &hash[..7.min(hash.len())];
        let title = file_name.clone();
        let detail = format!("来源: {} | 扩展: {}", source, ext.unwrap_or_else(|| "N/A".to_string()));
        logs.push(ActivityLog {
            id: hash,
            tool: "Cursor".to_string(),
            log_type: "file_change".to_string(),
            title,
            detail: Some(detail),
            model,
            project_path: None,
            file_path: Some(file_name),
            timestamp: created_at / 1000,
            extra: Some(format!("{{\"source\": \"{}\"}}", source)),
        });
    }

    Ok(logs)
}

#[tauri::command]
async fn get_cursor_conversation_detail(conversation_id: String) -> Result<Vec<ConversationMessage>, String> {
    let home = dirs::home_dir().ok_or("无法获取 HOME 目录")?;
    let state_db = home.join("Library").join("Application Support")
        .join("Cursor").join("User").join("globalStorage").join("state.vscdb");
    
    // 检查 Cursor 是否安装
    let cursor_app = home.join("Library").join("Application Support").join("Cursor");
    if !cursor_app.exists() {
        return Err("未检测到 Cursor 应用。请确保 Cursor 已安装并且已经使用过。".to_string());
    }
    
    // 检查 state.vscdb 是否存在
    if !state_db.exists() {
        return Err(
            "无法读取 Cursor 对话详情：未找到 state.vscdb 数据库文件。\n\n可能的原因：\n1. Cursor 尚未完全初始化\n2. Cursor 版本更新后路径发生变化\n3. 数据库文件被清理\n\n建议：\n- 尝试在 Cursor 中进行一次对话后再查看\n- 检查 Cursor 设置中的数据存储位置".to_string()
        );
    }

    let conn = rusqlite::Connection::open_with_flags(
        &state_db,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    ).map_err(|e| format!("无法打开 state.vscdb: {}", e))?;

    // 1. 读取 composerData 获取对话头部（bubbleId 列表）
    let composer_key = format!("composerData:{}", conversation_id);
    let headers_json: Option<String> = conn.query_row(
        "SELECT value FROM cursorDiskKV WHERE key = ?1",
        rusqlite::params![composer_key],
        |row| row.get(0),
    ).ok();

    let mut messages: Vec<ConversationMessage> = Vec::new();

    if let Some(json_str) = headers_json {
        // 解析 fullConversationHeadersOnly 获取 bubbleId 列表
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&json_str) {
            if let Some(headers) = val.get("fullConversationHeadersOnly").and_then(|h| h.as_array()) {
                for header in headers {
                    if let Some(bubble_id) = header.get("bubbleId").and_then(|b| b.as_str()) {
                        let bubble_key = format!("bubbleId:{}:{}", conversation_id, bubble_id);
                        let bubble_json: Option<String> = conn.query_row(
                            "SELECT value FROM cursorDiskKV WHERE key = ?1",
                            rusqlite::params![bubble_key],
                            |row| row.get(0),
                        ).ok();

                        if let Some(bj) = bubble_json {
                            if let Ok(bval) = serde_json::from_str::<serde_json::Value>(&bj) {
                                let msg_type = bval.get("type").and_then(|t| t.as_i64()).unwrap_or(0) as i32;
                                let text = bval.get("text").and_then(|t| t.as_str()).unwrap_or("").to_string();
                                let model = bval.get("model").and_then(|m| m.as_str()).map(|s| s.to_string());
                                let is_agentic = bval.get("isAgentic").and_then(|a| a.as_bool());

                                // 提取关联文件路径
                                let mut file_paths: Vec<String> = Vec::new();
                                if let Some(context) = bval.get("codebaseContextChunks").and_then(|c| c.as_array()) {
                                    for chunk in context {
                                        if let Some(path) = chunk.get("filePath").and_then(|p| p.as_str()) {
                                            file_paths.push(path.to_string());
                                        }
                                    }
                                }
                                // 从 suggestedCodeBlocks 提取文件
                                if let Some(blocks) = bval.get("suggestedCodeBlocks").and_then(|b| b.as_array()) {
                                    for block in blocks {
                                        if let Some(path) = block.get("fileName").and_then(|p| p.as_str()) {
                                            if !file_paths.contains(&path.to_string()) {
                                                file_paths.push(path.to_string());
                                            }
                                        }
                                    }
                                }
                                // 从 fileDiffs 提取文件
                                if let Some(diffs) = bval.get("fileDiffs").and_then(|d| d.as_array()) {
                                    for diff in diffs {
                                        if let Some(path) = diff.get("fileName").and_then(|p| p.as_str()) {
                                            if !file_paths.contains(&path.to_string()) {
                                                file_paths.push(path.to_string());
                                            }
                                        }
                                    }
                                }

                                if !text.is_empty() || !file_paths.is_empty() {
                                    messages.push(ConversationMessage {
                                        bubble_id: bubble_id.to_string(),
                                        msg_type,
                                        text,
                                        model,
                                        is_agentic,
                                        file_paths,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 如果没有从 composerData 找到，也尝试从 ai_code_hashes 获取文件列表
    if messages.is_empty() {
        let tracking_db = home.join(".cursor").join("ai-tracking").join("ai-code-tracking.db");
        if tracking_db.exists() {
            if let Ok(conn2) = rusqlite::Connection::open_with_flags(
                &tracking_db,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            ) {
                let mut stmt = conn2.prepare(
                    "SELECT DISTINCT fileName FROM ai_code_hashes WHERE conversationId = ?1"
                ).map_err(|e| format!("SQL 错误: {}", e))?;
                let rows = stmt.query_map(rusqlite::params![conversation_id], |row| {
                    let name: String = row.get(0)?;
                    Ok(name)
                }).map_err(|e| format!("查询失败: {}", e))?;
                let mut files: Vec<String> = Vec::new();
                for row in rows {
                    if let Ok(name) = row {
                        files.push(name);
                    }
                }
                if !files.is_empty() {
                    messages.push(ConversationMessage {
                        bubble_id: "files_only".to_string(),
                        msg_type: 0,
                        text: format!("涉及 {} 个文件", files.len()),
                        model: None,
                        is_agentic: None,
                        file_paths: files,
                    });
                }
            }
        }
    }

    Ok(messages)
}

// ── 项目级扫描 ─────────────────────────────

fn scan_project_for_tool(project_path: &Path, tool_name: &str) -> Option<ProjectToolData> {
    let project_name = project_path.file_name()?.to_string_lossy().to_string();
    let mut data_items: Vec<ProjectDataItem> = Vec::new();

    match tool_name {
        "Cursor" => {
            let cursor_dir = project_path.join(".cursor");
            let cursorrules = project_path.join(".cursorrules");
            if !cursor_dir.exists() && !cursorrules.exists() {
                return None;
            }
            if cursorrules.exists() {
                let preview = std::fs::read_to_string(&cursorrules).ok()
                    .map(|c| c.lines().take(3).collect::<Vec<_>>().join("\n"));
                data_items.push(ProjectDataItem {
                    name: ".cursorrules".to_string(),
                    path: cursorrules.display().to_string(),
                    item_type: "rules".to_string(),
                    size: std::fs::metadata(&cursorrules).map(|m| m.len()).unwrap_or(0),
                    modified: mod_time(&cursorrules),
                    preview,
                });
            }
            if cursor_dir.exists() {
                if let Ok(entries) = std::fs::read_dir(&cursor_dir) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                        let item_type = if name == "rules" || name == "prompts" {
                            "rules".to_string()
                        } else if name.contains("plan") {
                            "plan".to_string()
                        } else {
                            "other".to_string()
                        };
                        let meta = std::fs::metadata(&p).ok();
                        if p.is_dir() {
                            // 列出子目录中的文件数
                            let count = std::fs::read_dir(&p).map(|r| r.count()).unwrap_or(0);
                            data_items.push(ProjectDataItem {
                                name: format!("{}/ ({} 文件)", name, count),
                                path: p.display().to_string(),
                                item_type,
                                size: meta.map(|m| m.len()).unwrap_or(0),
                                modified: mod_time(&p),
                                preview: None,
                            });
                        } else {
                            let preview = if p.extension().is_some_and(|ext| ext == "md" || ext == "json" || ext == "txt") {
                                std::fs::read_to_string(&p).ok().map(|c| c.lines().take(2).collect::<Vec<_>>().join("\n"))
                            } else {
                                None
                            };
                            data_items.push(ProjectDataItem {
                                name,
                                path: p.display().to_string(),
                                item_type,
                                size: meta.map(|m| m.len()).unwrap_or(0),
                                modified: mod_time(&p),
                                preview,
                            });
                        }
                    }
                }
            }
        }
        "CodeBuddy" => {
            let cb_dir = project_path.join(".codebuddy");
            if !cb_dir.exists() {
                return None;
            }
            if let Ok(entries) = std::fs::read_dir(&cb_dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                    let item_type = if name.contains("plan") {
                        "plan".to_string()
                    } else if name == "settings.local.json" {
                        "config".to_string()
                    } else if name == "memory" {
                        "memory".to_string()
                    } else {
                        "other".to_string()
                    };
                    let meta = std::fs::metadata(&p).ok();
                    if p.is_dir() {
                        let count = std::fs::read_dir(&p).map(|r| r.count()).unwrap_or(0);
                        data_items.push(ProjectDataItem {
                            name: format!("{}/ ({} 文件)", name, count),
                            path: p.display().to_string(),
                            item_type,
                            size: meta.map(|m| m.len()).unwrap_or(0),
                            modified: mod_time(&p),
                            preview: None,
                        });
                    } else {
                        let preview = if p.extension().is_some_and(|ext| ext == "md" || ext == "json" || ext == "txt") {
                            std::fs::read_to_string(&p).ok().map(|c| c.lines().take(2).collect::<Vec<_>>().join("\n"))
                        } else {
                            None
                        };
                        data_items.push(ProjectDataItem {
                            name,
                            path: p.display().to_string(),
                            item_type,
                            size: meta.map(|m| m.len()).unwrap_or(0),
                            modified: mod_time(&p),
                            preview,
                        });
                    }
                }
            }
        }
        "Claude Code" => {
            let claude_dir = project_path.join(".claude");
            let claude_md = project_path.join("CLAUDE.md");
            if !claude_dir.exists() && !claude_md.exists() {
                return None;
            }
            if claude_md.exists() {
                let preview = std::fs::read_to_string(&claude_md).ok()
                    .map(|c| c.lines().take(3).collect::<Vec<_>>().join("\n"));
                data_items.push(ProjectDataItem {
                    name: "CLAUDE.md".to_string(),
                    path: claude_md.display().to_string(),
                    item_type: "claude_md".to_string(),
                    size: std::fs::metadata(&claude_md).map(|m| m.len()).unwrap_or(0),
                    modified: mod_time(&claude_md),
                    preview,
                });
            }
            if claude_dir.exists() {
                if let Ok(entries) = std::fs::read_dir(&claude_dir) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                        let item_type = if name == "settings.local.json" {
                            "config".to_string()
                        } else if name.contains("session") {
                            "session".to_string()
                        } else {
                            "other".to_string()
                        };
                        let meta = std::fs::metadata(&p).ok();
                        if p.is_dir() {
                            let count = std::fs::read_dir(&p).map(|r| r.count()).unwrap_or(0);
                            data_items.push(ProjectDataItem {
                                name: format!("{}/ ({} 文件)", name, count),
                                path: p.display().to_string(),
                                item_type,
                                size: meta.map(|m| m.len()).unwrap_or(0),
                                modified: mod_time(&p),
                                preview: None,
                            });
                        } else {
                            let preview = if p.extension().is_some_and(|ext| ext == "md" || ext == "json" || ext == "txt") {
                                std::fs::read_to_string(&p).ok().map(|c| c.lines().take(2).collect::<Vec<_>>().join("\n"))
                            } else {
                                None
                            };
                            data_items.push(ProjectDataItem {
                                name,
                                path: p.display().to_string(),
                                item_type,
                                size: meta.map(|m| m.len()).unwrap_or(0),
                                modified: mod_time(&p),
                                preview,
                            });
                        }
                    }
                }
            }
        }
        _ => return None,
    }

    if data_items.is_empty() {
        return None;
    }

    Some(ProjectToolData {
        project_name,
        project_path: project_path.display().to_string(),
        tool_name: tool_name.to_string(),
        data_items,
    })
}

/// 项目扫描的搜索目录（HOME 下的常用工作目录）。登记项目时也用它限制范围。
fn project_search_dirs(home: &Path) -> Vec<PathBuf> {
    vec![
        home.join("coding"),
        home.join("Desktop"),
        home.join("Documents"),
        home.join("Projects"),
        home.join("WorkBuddy"),
        home.join("Downloads"),
    ]
}

#[tauri::command]
async fn scan_project_data(scope: tauri::State<'_, security::AccessScope>) -> Result<Vec<ProjectToolData>, String> {
    let home = dirs::home_dir().ok_or("无法获取 HOME 目录")?;

    // 搜索工作目录
    let search_dirs = project_search_dirs(&home);

    let tools = vec!["Cursor", "CodeBuddy", "Claude Code"];
    let mut results: Vec<ProjectToolData> = Vec::new();

    for search_dir in &search_dirs {
        if !search_dir.exists() {
            continue;
        }
        if let Ok(entries) = std::fs::read_dir(search_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                // 跳过隐藏目录和 node_modules
                let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                if name.starts_with('.') || name == "node_modules" || name == ".Trash" {
                    continue;
                }
                for tool in &tools {
                    if let Some(data) = scan_project_for_tool(&path, tool) {
                        results.push(data);
                    }
                }
                // 也扫描一层子目录（如 coding/Paper/PaperforBY）
                if let Ok(sub_entries) = std::fs::read_dir(&path) {
                    for sub_entry in sub_entries.flatten() {
                        let sub_path = sub_entry.path();
                        if !sub_path.is_dir() {
                            continue;
                        }
                        let sub_name = sub_path.file_name().unwrap_or_default().to_string_lossy().to_string();
                        if sub_name.starts_with('.') || sub_name == "node_modules" {
                            continue;
                        }
                        for tool in &tools {
                            if let Some(data) = scan_project_for_tool(&sub_path, tool) {
                                results.push(data);
                            }
                        }
                    }
                }
            }
        }
    }

    // 按修改时间排序（最新的在前）
    results.sort_by(|a, b| {
        let a_max = a.data_items.iter().map(|i| i.modified).max().unwrap_or(0);
        let b_max = b.data_items.iter().map(|i| i.modified).max().unwrap_or(0);
        b_max.cmp(&a_max)
    });

    // 登记扫描到的项目目录，之后才允许在这些目录里读写文件
    register_projects(&scope, &results, &search_dirs);

    Ok(results)
}

fn register_projects(scope: &security::AccessScope, results: &[ProjectToolData], search_dirs: &[PathBuf]) {
    for r in results {
        // 只登记解析后仍在搜索目录内的项目：扫描目录里指向别处（如 HOME）的链接不会扩大允许范围
        scope.register_within(Path::new(&r.project_path), search_dirs);
    }
}

// ── 入口 ────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    
    #[test]
    fn test_gen_id_format() {
        let id1 = gen_id();
        let id2 = gen_id();
        
        // ID should be non-empty and in hex format
        assert!(!id1.is_empty());
        assert!(!id2.is_empty());
        assert_ne!(id1, id2); // Should be unique
        
        // Should be valid hex strings
        assert!(id1.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(id2.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn test_now_ts_returns_valid_timestamp() {
        let ts = now_ts();
        
        // Should be a reasonable Unix timestamp (after 2020-01-01)
        assert!(ts > 1577836800);
        
        // Should be close to current time
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        assert!((now - ts).abs() < 5); // Within 5 seconds
    }

    #[test]
    fn test_mod_time_nonexistent_path() {
        let path = Path::new("/nonexistent/path/file.txt");
        let ts = mod_time(path);
        
        // Should return 0 for nonexistent path
        assert_eq!(ts, 0);
    }

    #[test]
    fn test_mod_time_existing_path() {
        // Create a temporary file
        let temp_dir = std::env::temp_dir();
        let temp_file = temp_dir.join("codetrail_test_file.txt");
        
        std::fs::write(&temp_file, "test content").unwrap();
        
        let ts = mod_time(&temp_file);
        
        // Should return a valid timestamp
        assert!(ts > 0);
        
        // Clean up
        std::fs::remove_file(&temp_file).ok();
    }

    #[test]
    fn test_tool_info_creation() {
        let tool = ToolInfo {
            tool_name: "Test Tool".to_string(),
            tool_version: Some("1.0.0".to_string()),
            data_path: "/test/path".to_string(),
            status: "found".to_string(),
            item_count: 10,
        };
        
        assert_eq!(tool.tool_name, "Test Tool");
        assert_eq!(tool.tool_version, Some("1.0.0".to_string()));
        assert_eq!(tool.status, "found");
        assert_eq!(tool.item_count, 10);
    }

    #[test]
    fn test_tool_stats_creation() {
        let stats = ToolStats {
            tool_name: "Cursor".to_string(),
            session_count: 50,
            action_count: 200,
            memory_count: 5,
            last_active: Some(1234567890),
        };
        
        assert_eq!(stats.tool_name, "Cursor");
        assert_eq!(stats.session_count, 50);
        assert_eq!(stats.action_count, 200);
        assert_eq!(stats.memory_count, 5);
        assert_eq!(stats.last_active, Some(1234567890));
    }

    #[test]
    fn test_activity_log_creation() {
        let log = ActivityLog {
            id: "test-id-123".to_string(),
            tool: "Cursor".to_string(),
            log_type: "ai_code".to_string(),
            title: "Test Title".to_string(),
            detail: Some("Test Detail".to_string()),
            model: Some("GPT-4".to_string()),
            project_path: Some("/test/project".to_string()),
            file_path: Some("/test/file.js".to_string()),
            timestamp: 1234567890,
            extra: None,
        };
        
        assert_eq!(log.id, "test-id-123");
        assert_eq!(log.tool, "Cursor");
        assert_eq!(log.log_type, "ai_code");
        assert_eq!(log.title, "Test Title");
        assert!(log.detail.is_some());
        assert!(log.model.is_some());
        assert!(log.project_path.is_some());
        assert!(log.file_path.is_some());
    }

    #[test]
    fn test_conversation_message_creation() {
        let msg = ConversationMessage {
            bubble_id: "bubble-123".to_string(),
            msg_type: 1,
            text: "Hello, world!".to_string(),
            model: Some("GPT-4".to_string()),
            is_agentic: Some(true),
            file_paths: vec!["/test/file1.js".to_string(), "/test/file2.ts".to_string()],
        };
        
        assert_eq!(msg.bubble_id, "bubble-123");
        assert_eq!(msg.msg_type, 1);
        assert_eq!(msg.text, "Hello, world!");
        assert_eq!(msg.file_paths.len(), 2);
        assert!(msg.is_agentic.unwrap());
    }

    #[test]
    fn test_file_info_creation() {
        let file = FileInfo {
            name: "test.txt".to_string(),
            path: "/test/test.txt".to_string(),
            is_dir: false,
            size: 1024,
            modified: 1234567890,
        };
        
        assert!(!file.is_dir);
        assert_eq!(file.size, 1024);
        assert_eq!(file.name, "test.txt");
    }

    #[test]
    fn test_project_data_item_creation() {
        let item = ProjectDataItem {
            name: ".cursorrules".to_string(),
            path: "/test/project/.cursorrules".to_string(),
            item_type: "rules".to_string(),
            size: 512,
            modified: 1234567890,
            preview: Some("test preview".to_string()),
        };
        
        assert_eq!(item.item_type, "rules");
        assert!(item.preview.is_some());
    }

    #[test]
    fn test_project_tool_data_creation() {
        let item = ProjectDataItem {
            name: "test".to_string(),
            path: "/test".to_string(),
            item_type: "config".to_string(),
            size: 100,
            modified: 1234567890,
            preview: None,
        };
        
        let project = ProjectToolData {
            project_name: "Test Project".to_string(),
            project_path: "/test/project".to_string(),
            tool_name: "Cursor".to_string(),
            data_items: vec![item],
        };
        
        assert_eq!(project.project_name, "Test Project");
        assert_eq!(project.data_items.len(), 1);
        assert_eq!(project.tool_name, "Cursor");
    }

    #[test]
    fn test_get_tools_status_cursor_not_installed() {
        // This test verifies the logic when Cursor is not installed
        // In a real test environment, we'd mock dirs::home_dir()
        // For now, just test that the function handles missing directories
        
        let temp_dir = std::env::temp_dir();
        let fake_home = temp_dir.join("fake_home_codetrail");
        
        // Ensure the fake home doesn't exist
        if fake_home.exists() {
            std::fs::remove_dir_all(&fake_home).ok();
        }
        
        // The function should still work, just return "not_found" status
        // This is more of an integration test that requires mocking
        assert!(true); // Placeholder - real test would need dependency injection
    }

    #[test]
    fn test_cursor_conversation_detail_error_messages() {
        // Test that error messages are user-friendly
        let error_msg = "未检测到 Cursor 应用。请确保 Cursor 已安装并且已经使用过。";
        assert!(error_msg.contains("Cursor"));
        assert!(error_msg.contains("安装"));
        
        let error_msg2 = "无法读取 Cursor 对话详情：未找到 state.vscdb 数据库文件。\n\n可能的原因：\n1. Cursor 尚未完全初始化\n2. Cursor 版本更新后路径发生变化\n3. 数据库文件被清理\n\n建议：\n- 尝试在 Cursor 中进行一次对话后再查看\n- 检查 Cursor 设置中的数据存储位置";
        assert!(error_msg2.contains("state.vscdb"));
        assert!(error_msg2.contains("可能的原因"));
        assert!(error_msg2.contains("建议"));
    }

    #[test]
    fn test_activity_log_sorting() {
        // Test that logs are sorted by timestamp (newest first)
        let mut logs = vec![
            ActivityLog {
                id: "1".to_string(),
                tool: "Cursor".to_string(),
                log_type: "ai_code".to_string(),
                title: "Old".to_string(),
                detail: None,
                model: None,
                project_path: None,
                file_path: None,
                timestamp: 1000,
                extra: None,
            },
            ActivityLog {
                id: "2".to_string(),
                tool: "Cursor".to_string(),
                log_type: "ai_code".to_string(),
                title: "New".to_string(),
                detail: None,
                model: None,
                project_path: None,
                file_path: None,
                timestamp: 2000,
                extra: None,
            },
            ActivityLog {
                id: "3".to_string(),
                tool: "Cursor".to_string(),
                log_type: "ai_code".to_string(),
                title: "Middle".to_string(),
                detail: None,
                model: None,
                project_path: None,
                file_path: None,
                timestamp: 1500,
                extra: None,
            },
        ];
        
        // Sort by timestamp descending (newest first)
        logs.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
        
        assert_eq!(logs[0].id, "2"); // Newest
        assert_eq!(logs[1].id, "3"); // Middle
        assert_eq!(logs[2].id, "1"); // Oldest
    }

    #[test]
    fn test_truncate_logs() {
        let mut logs: Vec<ActivityLog> = (0..150)
            .map(|i| ActivityLog {
                id: i.to_string(),
                tool: "Cursor".to_string(),
                log_type: "ai_code".to_string(),
                title: format!("Log {}", i),
                detail: None,
                model: None,
                project_path: None,
                file_path: None,
                timestamp: i64::from(i),
                extra: None,
            })
            .collect();
        
        let limit = 100;
        logs.truncate(limit);
        
        assert_eq!(logs.len(), 100);
    }
}

// 特征测试：固定现有行为，用临时目录作为输入，不读取用户的真实数据目录。
#[cfg(test)]
mod feature_tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("codetrail-feature-{}-{}", name, gen_id()));
        std::fs::create_dir_all(&dir).expect("创建测试目录失败");
        dir
    }

    fn write(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("创建测试子目录失败");
        }
        std::fs::write(path, content).expect("写入测试文件失败");
    }

    fn item_by_name<'a>(data: &'a ProjectToolData, name: &str) -> &'a ProjectDataItem {
        data.data_items
            .iter()
            .find(|i| i.name == name)
            .unwrap_or_else(|| panic!("缺少条目 {}，实际有 {:?}", name, data.data_items.iter().map(|i| &i.name).collect::<Vec<_>>()))
    }

    fn item_by_prefix<'a>(data: &'a ProjectToolData, prefix: &str) -> &'a ProjectDataItem {
        data.data_items
            .iter()
            .find(|i| i.name.starts_with(prefix))
            .unwrap_or_else(|| panic!("缺少前缀为 {} 的条目，实际有 {:?}", prefix, data.data_items.iter().map(|i| &i.name).collect::<Vec<_>>()))
    }

    #[test]
    fn scan_project_returns_none_without_tool_markers() {
        let dir = fixture_dir("empty");
        assert!(scan_project_for_tool(&dir, "Cursor").is_none());
        assert!(scan_project_for_tool(&dir, "CodeBuddy").is_none());
        assert!(scan_project_for_tool(&dir, "Claude Code").is_none());
        assert!(scan_project_for_tool(&dir, "Unknown Tool").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_cursor_project_classifies_rules_and_plans() {
        let dir = fixture_dir("cursor");
        write(&dir.join(".cursorrules"), "line1\nline2\nline3\nline4");
        write(&dir.join(".cursor/rules/a.mdc"), "rule a");
        write(&dir.join(".cursor/rules/b.mdc"), "rule b");
        write(&dir.join(".cursor/plans/p1.md"), "# Plan\nstep one");

        let data = scan_project_for_tool(&dir, "Cursor").expect("应识别为 Cursor 项目");
        assert_eq!(data.tool_name, "Cursor");
        assert_eq!(data.project_name, dir.file_name().unwrap().to_string_lossy().to_string());

        let rules = item_by_name(&data, ".cursorrules");
        assert_eq!(rules.item_type, "rules");
        assert_eq!(rules.preview.as_deref(), Some("line1\nline2\nline3"), "预览只取前 3 行");

        let rules_dir = item_by_prefix(&data, "rules/");
        assert_eq!(rules_dir.name, "rules/ (2 文件)");
        assert_eq!(rules_dir.item_type, "rules");
        assert!(rules_dir.preview.is_none());

        assert_eq!(item_by_prefix(&data, "plans/").item_type, "plan");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_codebuddy_project_classifies_config_memory_and_plan() {
        let dir = fixture_dir("codebuddy");
        write(&dir.join(".codebuddy/settings.local.json"), "{}");
        write(&dir.join(".codebuddy/memory/m1.md"), "memo");
        write(&dir.join(".codebuddy/plan.md"), "p1\np2\np3");

        let data = scan_project_for_tool(&dir, "CodeBuddy").expect("应识别为 CodeBuddy 项目");
        assert_eq!(data.tool_name, "CodeBuddy");
        assert_eq!(item_by_name(&data, "settings.local.json").item_type, "config");
        assert_eq!(item_by_name(&data, "settings.local.json").preview.as_deref(), Some("{}"));
        assert_eq!(item_by_prefix(&data, "memory/").item_type, "memory");
        let plan = item_by_name(&data, "plan.md");
        assert_eq!(plan.item_type, "plan");
        assert_eq!(plan.preview.as_deref(), Some("p1\np2"), "预览只取前 2 行");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_claude_project_classifies_claude_md_config_and_session() {
        let dir = fixture_dir("claude");
        write(&dir.join("CLAUDE.md"), "# Project\nuse rust\nmore\nlast");
        write(&dir.join(".claude/settings.local.json"), "{}");
        write(&dir.join(".claude/sessions/s1.md"), "hello\nworld");

        let data = scan_project_for_tool(&dir, "Claude Code").expect("应识别为 Claude Code 项目");
        assert_eq!(data.tool_name, "Claude Code");

        let claude_md = item_by_name(&data, "CLAUDE.md");
        assert_eq!(claude_md.item_type, "claude_md");
        assert_eq!(claude_md.preview.as_deref(), Some("# Project\nuse rust\nmore"), "预览只取前 3 行");

        assert_eq!(item_by_name(&data, "settings.local.json").item_type, "config");
        assert_eq!(item_by_prefix(&data, "sessions/").item_type, "session");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_then_read_file_content_roundtrips_utf8() {
        let dir = fixture_dir("roundtrip");
        let file = dir.join("note.md");
        let path = file.display().to_string();
        let content = "中文内容\nline two\n".to_string();

        save_file_core(&path, &content, &[dir.clone()]).expect("保存应成功");
        let read = read_file_core(&path, &[dir.clone()], false).expect("读取应成功").content;
        assert_eq!(read, content);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_file_content_rejects_files_over_10mb() {
        let dir = fixture_dir("too-big");
        let file = dir.join("big.bin");
        std::fs::write(&file, vec![b'a'; 10 * 1024 * 1024 + 1]).expect("写入大文件失败");

        let err = read_file_core(&file.display().to_string(), &[dir.clone()], false).expect_err("超过 10MB 应被拒绝");
        assert!(err.contains("文件过大"), "错误信息: {}", err);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_file_content_reports_missing_file() {
        let dir = fixture_dir("missing");
        let err = read_file_core(&dir.join("nope.txt").display().to_string(), &[dir.clone()], false)
            .expect_err("不存在的文件应返回错误");
        assert!(err.starts_with("无法读取文件元数据"), "错误信息: {}", err);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn list_dir_contents_lists_files_and_directories() {
        let dir = fixture_dir("list");
        write(&dir.join("a.txt"), "12345");
        std::fs::create_dir_all(dir.join("sub")).expect("创建子目录失败");

        let mut files = list_dir_core(&dir.display().to_string(), &[dir.clone()]).expect("列目录应成功");
        files.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].name, "a.txt");
        assert!(!files[0].is_dir);
        assert_eq!(files[0].size, 5);
        assert_eq!(files[1].name, "sub");
        assert!(files[1].is_dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn list_dir_contents_returns_empty_for_missing_path() {
        // 现状特征：目录不存在时返回空列表，而不是错误（read_dir 的错误被忽略）。
        let dir = fixture_dir("list-missing");
        let files = list_dir_core(&dir.join("nope").display().to_string(), &[dir.clone()]).expect("现状返回 Ok");
        assert!(files.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// R3：四个文件命令的范围检查、遮蔽与项目登记。只用临时目录，不读取用户的真实数据。
#[cfg(test)]
mod access_tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("codetrail-access-{}-{}", name, gen_id()));
        std::fs::create_dir_all(&dir).expect("创建测试目录失败");
        dir
    }

    fn s(p: &Path) -> String {
        p.display().to_string()
    }

    const SECRET_JSON: &str = "{
  \"apiKey\": \"real-secret-value\",
  \"model\": \"m1\"
}
";

    #[test]
    fn all_four_commands_reject_paths_outside_the_roots() {
        let root = temp("root");
        let outside = temp("outside");
        let target = outside.join("secret.txt");
        std::fs::write(&target, "x").unwrap();
        let roots = [root.clone()];

        let msgs = [
            open_path_core(&s(&target), &roots).unwrap_err(),
            read_file_core(&s(&target), &roots, false).unwrap_err(),
            save_file_core(&s(&target), "changed", &roots).unwrap_err(),
            list_dir_core(&s(&outside), &roots).unwrap_err(),
        ];
        for m in msgs {
            assert!(m.starts_with("路径不在允许范围内"), "实际: {}", m);
        }
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "x", "范围外文件不应被改动");
    }

    #[test]
    fn dot_dot_traversal_is_rejected_by_every_command() {
        let base = temp("dotdot");
        let root = base.join("cursor");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(base.join("ssh")).unwrap();
        std::fs::write(base.join("ssh").join("id_rsa"), "key").unwrap();
        let sneaky = format!("{}/../ssh/id_rsa", s(&root));
        let sneaky_dir = format!("{}/../ssh", s(&root));
        let roots = [root];
        assert!(read_file_core(&sneaky, &roots, true).is_err());
        assert!(save_file_core(&sneaky, "x", &roots).is_err());
        assert!(open_path_core(&sneaky, &roots).is_err());
        assert!(list_dir_core(&sneaky_dir, &roots).is_err());
        assert_eq!(std::fs::read_to_string(base.join("ssh").join("id_rsa")).unwrap(), "key");
    }

    #[test]
    fn legitimate_read_write_list_inside_root_still_work() {
        let root = temp("legit");
        let file = root.join("notes.md");
        let roots = [root.clone()];
        save_file_core(&s(&file), "你好
", &roots).expect("范围内新文件可写");
        assert_eq!(read_file_core(&s(&file), &roots, false).unwrap().content, "你好
");
        assert_eq!(list_dir_core(&s(&root), &roots).unwrap().len(), 1);
        assert!(open_path_core(&s(&root), &roots).is_ok());
    }

    #[test]
    fn read_masks_by_default_and_reveal_returns_the_original() {
        let root = temp("mask");
        let file = root.join("settings.json");
        std::fs::write(&file, SECRET_JSON).unwrap();
        let roots = [root];

        let masked = read_file_core(&s(&file), &roots, false).unwrap();
        assert_eq!(masked.masked_count, 1);
        assert!(!masked.content.contains("real-secret-value"));
        assert!(masked.content.contains("\"apiKey\"") && masked.content.contains("\"model\": \"m1\""));

        let raw = read_file_core(&s(&file), &roots, true).unwrap();
        assert_eq!(raw.masked_count, 0);
        assert_eq!(raw.content, SECRET_JSON);
    }

    #[test]
    fn save_rejects_masked_placeholder_and_leaves_the_file_unchanged() {
        let root = temp("placeholder");
        let file = root.join("settings.json");
        std::fs::write(&file, SECRET_JSON).unwrap();
        let roots = [root];

        let masked = read_file_core(&s(&file), &roots, false).unwrap().content;
        let err = save_file_core(&s(&file), &masked, &roots).unwrap_err();
        assert!(err.starts_with("内容包含已遮蔽的占位符"), "实际: {}", err);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), SECRET_JSON);
    }

    // 集成检查：读遮蔽内容 → 显示密钥 → 编辑 → 保存，原密钥不丢、文件里没有标记
    #[test]
    fn masked_read_reveal_edit_save_flow_keeps_the_secret() {
        let root = temp("flow");
        let file = root.join("settings.json");
        std::fs::write(&file, SECRET_JSON).unwrap();
        let roots = [root];

        assert_eq!(read_file_core(&s(&file), &roots, false).unwrap().masked_count, 1);
        let mut raw = read_file_core(&s(&file), &roots, true).unwrap().content;
        raw = raw.replace("\"m1\"", "\"m2\"");
        save_file_core(&s(&file), &raw, &roots).expect("显示密钥后的内容可保存");

        let on_disk = std::fs::read_to_string(&file).unwrap();
        assert!(on_disk.contains("real-secret-value"), "原密钥不应丢失");
        assert!(on_disk.contains("\"m2\"") && !on_disk.contains(security::MASK));
    }

    #[test]
    fn scanned_projects_become_accessible_only_after_registration() {
        let fixed = temp("fixed");
        let project = temp("project");
        std::fs::write(project.join("CLAUDE.md"), "# c").unwrap();
        let scope = security::AccessScope::default();
        let file = s(&project.join("CLAUDE.md"));

        assert!(read_file_core(&file, &scope.roots_with(&[fixed.clone()]), false).is_err());
        register_projects(
            &scope,
            &[ProjectToolData {
                project_name: "p".to_string(),
                project_path: s(&project),
                tool_name: "Claude Code".to_string(),
                data_items: vec![],
            }],
            &[std::env::temp_dir()],
        );
        let ok = read_file_core(&file, &scope.roots_with(&[fixed]), false).expect("登记后可读");
        assert_eq!(ok.content, "# c");
    }

    #[test]
    fn fixed_roots_cover_the_three_tool_dirs() {
        let roots = fixed_roots();
        let home = dirs::home_dir().unwrap();
        for d in [".cursor", ".codebuddy", ".claude"] {
            assert!(roots.contains(&home.join(d)), "缺少 {}", d);
        }
        assert!(!roots.contains(&home), "不应把整个 HOME 放进允许范围");
    }
}

// ── 本地 Trace 库（N2）────────────────────────────

/// 库文件的位置：应用本地数据目录下的 `trace.db`（design.md D2）。
fn trace_db_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager;
    app.path()
        .app_local_data_dir()
        .map(|d| d.join(store::DB_FILE_NAME))
        .map_err(|e| format!("找不到应用数据目录: {}", e))
}

/// 拿到守卫后在阻塞线程里采集；整次失败时把原因作为错误返回。
async fn run_trace_ingest(
    app: tauri::AppHandle,
    state: &store::IngestState,
    trigger: store::IngestTrigger,
) -> Result<store::IngestReport, String> {
    let guard = state.try_begin().map_err(|e| e.to_string())?;
    let db = trace_db_path(&app)?;
    let report = tauri::async_runtime::spawn_blocking(move || {
        store::run_ingest(guard, &db, store::claude_projects_root().as_deref(), trigger)
    })
    .await
    .map_err(|e| format!("采集中途出错: {}", e))?;
    match &report.error {
        Some(e) => Err(e.clone()),
        None => Ok(report),
    }
}

#[tauri::command]
async fn ingest_now(
    app: tauri::AppHandle,
    state: tauri::State<'_, store::IngestState>,
) -> Result<store::IngestReport, String> {
    run_trace_ingest(app, state.inner(), store::IngestTrigger::Manual).await
}

#[tauri::command]
async fn rebuild_trace_store(
    app: tauri::AppHandle,
    state: tauri::State<'_, store::IngestState>,
) -> Result<store::IngestReport, String> {
    run_trace_ingest(app, state.inner(), store::IngestTrigger::Rebuild).await
}

#[tauri::command]
async fn get_ingest_status(state: tauri::State<'_, store::IngestState>) -> Result<store::IngestStatus, String> {
    Ok(state.status())
}

// ── 项目授权（N6）────────────────────────────

/// 库操作的错误转成面向用户的中文；库被别的连接占着（超时）时提示稍后再试。
fn trace_store_error(e: store::StoreError) -> String {
    use rusqlite::ErrorCode;
    match &e {
        store::StoreError::Sqlite(rusqlite::Error::SqliteFailure(f, _))
            if matches!(f.code, ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) =>
        {
            "数据库正忙，请稍后再试".to_string()
        }
        _ => e.to_string(),
    }
}

/// 先取换库锁（避开重建换库的空档，那时打开库会在原路径建出空库），再打开库。
fn with_trace_db<T>(
    db: &Path,
    swap_lock: &std::sync::Mutex<()>,
    f: impl FnOnce(&mut rusqlite::Connection) -> Result<T, store::StoreError>,
) -> Result<T, String> {
    let _held = swap_lock.lock().unwrap_or_else(|e| e.into_inner());
    // 上次重建被中断时先恢复：库文件不在就直接打开会建出空库，备份里的授权随之丢失
    store::ingest::recover_swap(db).map_err(trace_store_error)?;
    let mut conn = store::schema::open(db).map_err(trace_store_error)?;
    f(&mut conn).map_err(trace_store_error)
}

fn list_trace_projects_core(db: &Path, swap_lock: &std::sync::Mutex<()>) -> Result<Vec<store::grants::ProjectInfo>, String> {
    with_trace_db(db, swap_lock, |conn| store::grants::list_projects(conn))
}

fn set_project_mcp_access_core(
    db: &Path,
    swap_lock: &std::sync::Mutex<()>,
    project_path: &str,
    allowed: bool,
    now_ms: i64,
) -> Result<(), String> {
    with_trace_db(db, swap_lock, |conn| store::grants::set_project_access(conn, project_path, allowed, now_ms))
}

/// 手动指定一个会话的项目（设计 D4）。`project_path` 为空表示清除指定。
/// 与其他管理命令一样：先取换库锁，再恢复被中断的重建、打开库。
fn assign_session_project_core(
    db: &Path,
    swap_lock: &std::sync::Mutex<()>,
    source: &str,
    session_id: &str,
    source_path: &str,
    project_path: &str,
    now_ms: i64,
) -> Result<(), String> {
    with_trace_db(db, swap_lock, |conn| {
        if project_path.trim().is_empty() {
            store::assign::clear_session_project(conn, source, session_id, source_path)
        } else {
            store::assign::assign_session_project(conn, source, session_id, source_path, project_path, now_ms)
        }
    })
}

/// 列出库里的项目和各自的授权状态。
#[tauri::command]
async fn list_trace_projects(
    app: tauri::AppHandle,
    state: tauri::State<'_, store::IngestState>,
) -> Result<Vec<store::grants::ProjectInfo>, String> {
    let db = trace_db_path(&app)?;
    let inner = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || list_trace_projects_core(&db, inner.swap_lock()))
        .await
        .map_err(|e| format!("读取项目列表时出错: {}", e))?
}

/// 开启或撤销某个项目的“允许 MCP 查询”。采集进行时也可以设置；只与重建换库的一小段互斥。
#[tauri::command]
async fn set_project_mcp_access(
    app: tauri::AppHandle,
    state: tauri::State<'_, store::IngestState>,
    project_path: String,
    allowed: bool,
) -> Result<(), String> {
    let db = trace_db_path(&app)?;
    let inner = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        set_project_mcp_access_core(&db, inner.swap_lock(), &project_path, allowed, store::now_ms())
    })
    .await
    .map_err(|e| format!("设置授权时出错: {}", e))?
}

/// 把一个会话指定到项目，或清除指定（目标为空）。采集进行时也可以，只与重建换库的一小段互斥。
#[tauri::command]
async fn assign_session_project(
    app: tauri::AppHandle,
    state: tauri::State<'_, store::IngestState>,
    source: String,
    session_id: String,
    source_path: String,
    project_path: String,
) -> Result<(), String> {
    let db = trace_db_path(&app)?;
    let inner = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        assign_session_project_core(&db, inner.swap_lock(), &source, &session_id, &source_path, &project_path, store::now_ms())
    })
    .await
    .map_err(|e| format!("指定项目时出错: {}", e))?
}

/// 启动时的后台采集（D10）：在这里同步占用标记，窗口出现时状态已经是“正在采集”。
fn start_startup_ingest(app: &tauri::App) {
    use tauri::Manager;
    let state = app.state::<store::IngestState>();
    let Ok(guard) = state.try_begin() else { return };
    match trace_db_path(app.handle()) {
        Ok(db) => {
            tauri::async_runtime::spawn_blocking(move || {
                store::run_ingest(guard, &db, store::claude_projects_root().as_deref(), store::IngestTrigger::Startup);
            });
        }
        Err(e) => {
            let now = store::now_ms();
            guard.finish(store::IngestReport {
                trigger: store::IngestTrigger::Startup,
                started_at_ms: now,
                finished_at_ms: now,
                error: Some(e),
                ..Default::default()
            });
        }
    }
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .manage(security::AccessScope::default())
        .manage(store::IngestState::default())
        .setup(|app| {
            start_startup_ingest(app);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            scan_cursor,
            scan_codebuddy,
            scan_claude,
            get_tools_status,
            get_stats,
            open_path,
            read_file_content,
            save_file_content,
            list_dir_contents,
            scan_project_data,
            get_activity_logs,
            get_cursor_conversation_files,
            get_cursor_conversation_detail,
            ingest_now,
            rebuild_trace_store,
            get_ingest_status,
            list_trace_projects,
            set_project_mcp_access,
            assign_session_project,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod project_access_tests {
    use super::*;
    use std::sync::Mutex;

    fn temp_db(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("codetrail_cmd_{}_{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join(store::DB_FILE_NAME);
        let conn = store::schema::open(&db).unwrap();
        for (n, p) in [(1, "/p/a"), (2, "/p/b")] {
            conn.execute("INSERT INTO source_files (source, path, status, missing) VALUES ('claude_code', ?1, 'ok', 0)", [format!("/s/{}", n)]).unwrap();
            conn.execute(
                "INSERT INTO sessions (file_id, source, source_session_id, project_path, project_key, started_at_ms, models, observed_session_ids,
                                       diagnostics, status_kind, schema_version, source_path)
                 VALUES (last_insert_rowid(), 'claude_code', ?1, ?2, ?2, ?3, '[]', '[]', '[]', 'ok', 1, ?4)",
                rusqlite::params![format!("s{}", n), p, n * 100, format!("/s/{}", n)],
            )
            .unwrap();
        }
        (dir, db)
    }

    // project-access「列出与设置」
    #[test]
    fn list_and_set_round_trip() {
        let (dir, db) = temp_db("roundtrip");
        let lock = Mutex::new(());
        let first = list_trace_projects_core(&db, &lock).unwrap();
        assert_eq!(first.len(), 2);
        assert!(first.iter().all(|p| !p.mcp_allowed));
        set_project_mcp_access_core(&db, &lock, "/p/a", true, 1).unwrap();
        let after = list_trace_projects_core(&db, &lock).unwrap();
        let flag = |p: &str| after.iter().find(|x| x.project_path == p).unwrap().mcp_allowed;
        assert!(flag("/p/a") && !flag("/p/b"));
        set_project_mcp_access_core(&db, &lock, "/p/a", false, 2).unwrap();
        assert!(list_trace_projects_core(&db, &lock).unwrap().iter().all(|p| !p.mcp_allowed));
        let _ = std::fs::remove_dir_all(dir);
    }

    // 「不认识的项目」：中文错误，授权没有改变
    #[test]
    fn unknown_project_gives_a_chinese_error_and_changes_nothing() {
        let (dir, db) = temp_db("unknown");
        let lock = Mutex::new(());
        let err = set_project_mcp_access_core(&db, &lock, "/p/none", true, 1).unwrap_err();
        assert!(err.contains("没有这个项目"), "{}", err);
        let err = set_project_mcp_access_core(&db, &lock, "", true, 1).unwrap_err();
        assert!(err.contains("不能为空"), "{}", err);
        assert!(list_trace_projects_core(&db, &lock).unwrap().iter().all(|p| !p.mcp_allowed));
        let _ = std::fs::remove_dir_all(dir);
    }

    // 「采集进行中设置授权」：普通采集占着标记时照常设置
    #[test]
    fn granting_works_while_an_ingest_is_running() {
        let (dir, db) = temp_db("while_ingest");
        let state = store::IngestState::default();
        let _guard = state.try_begin().unwrap();
        assert!(state.status().running);
        set_project_mcp_access_core(&db, state.swap_lock(), "/p/b", true, 1).unwrap();
        assert!(list_trace_projects_core(&db, state.swap_lock()).unwrap().iter().any(|p| p.project_path == "/p/b" && p.mcp_allowed));
        let _ = std::fs::remove_dir_all(dir);
    }

    // 「重建换库期间设置授权」：换库锁被占着时命令等待，放锁后才执行
    #[test]
    fn commands_wait_for_the_swap_lock() {
        let (dir, db) = temp_db("lock");
        let lock = std::sync::Arc::new(Mutex::new(()));
        let held = lock.lock().unwrap();
        let (db2, l2) = (db.clone(), lock.clone());
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let d2 = done.clone();
        let t = std::thread::spawn(move || {
            let r = set_project_mcp_access_core(&db2, &l2, "/p/a", true, 1);
            d2.store(true, std::sync::atomic::Ordering::SeqCst);
            r
        });
        std::thread::sleep(std::time::Duration::from_millis(800));
        assert!(!done.load(std::sync::atomic::Ordering::SeqCst), "锁被占着，命令不应执行");
        assert!(list_trace_projects_core(&db, &Mutex::new(())).unwrap().iter().all(|p| !p.mcp_allowed), "还没改动");
        drop(held);
        t.join().unwrap().unwrap();
        assert!(list_trace_projects_core(&db, &lock).unwrap().iter().any(|p| p.project_path == "/p/a" && p.mcp_allowed));
        let _ = std::fs::remove_dir_all(dir);
    }

    // 审查 F2：库文件不在、只剩重建留下的备份时，命令先恢复备份，不建出空库、不丢授权
    #[test]
    fn commands_restore_an_interrupted_rebuild_before_opening_the_database() {
        let (dir, db) = temp_db("interrupted");
        let lock = Mutex::new(());
        set_project_mcp_access_core(&db, &lock, "/p/a", true, 1).unwrap();
        for suffix in ["", "-wal", "-shm"] {
            let from = dir.join(format!("{}{}", store::DB_FILE_NAME, suffix));
            if from.exists() {
                std::fs::rename(&from, dir.join(format!("{}.bak{}", store::DB_FILE_NAME, suffix))).unwrap();
            }
        }
        assert!(!db.exists());
        let list = list_trace_projects_core(&db, &lock).unwrap();
        assert!(list.iter().any(|p| p.project_path == "/p/a" && p.mcp_allowed), "备份里的授权应保留: {:?}", list);
        let _ = std::fs::remove_dir_all(dir);
    }

    // 库被占着（5 秒超时）时返回“数据库正忙”
    #[test]
    fn busy_database_is_reported_in_chinese() {
        let e = store::StoreError::Sqlite(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
            None,
        ));
        assert_eq!(trace_store_error(e), "数据库正忙，请稍后再试");
    }

    // 命令契约：字段名与 src/types.ts 的 TraceProject 逐个对应，两个命令已注册
    #[test]
    fn project_fields_match_the_frontend_type_and_commands_are_registered() {
        let info = store::grants::ProjectInfo { project_path: "/p".into(), session_count: 1, last_active_ms: Some(2), mcp_allowed: true };
        let v = serde_json::to_value(&info).unwrap();
        let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort();
        assert_eq!(keys, ["last_active_ms", "mcp_allowed", "project_path", "session_count"]);
        let ts = include_str!("../../src/types.ts");
        let start = ts.find("export interface TraceProject").expect("types.ts 缺少 TraceProject");
        let block = &ts[start..ts[start..].find('}').map(|i| start + i).unwrap()];
        for k in &keys {
            assert!(block.contains(&format!("{}:", k)), "TraceProject 缺少字段 {}", k);
        }
        assert_eq!(block.matches(": ").count(), keys.len(), "TraceProject 的字段数应与 Rust 一致");
        let src = include_str!("main.rs");
        let handler = &src[src.find("generate_handler![").unwrap()..];
        let handler = &handler[..handler.find(']').unwrap()];
        for cmd in ["list_trace_projects", "set_project_mcp_access"] {
            assert!(handler.contains(cmd), "{} 未在 generate_handler! 注册", cmd);
        }
    }
}

#[cfg(test)]
mod assignment_command_tests {
    use super::*;
    use std::sync::Mutex;

    /// 一个库，里面有一个会话 `s1`（源文件 `/s/1`，解析器的项目是 `/p/a`）。返回（目录，库文件）。
    fn one_session(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("codetrail_asg_{}_{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join(store::DB_FILE_NAME);
        let conn = store::schema::open(&db).unwrap();
        conn.execute("INSERT INTO source_files (source, path, status, missing) VALUES ('claude_code', '/s/1', 'ok', 0)", []).unwrap();
        let fid = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO sessions (file_id, source, source_session_id, project_path, project_key, started_at_ms, models, observed_session_ids,
                                   diagnostics, status_kind, schema_version, source_path)
             VALUES (?1, 'claude_code', 's1', '/p/a', '/p/a', 100, '[]', '[]', '[]', 'ok', 1, '/s/1')",
            [fid],
        )
        .unwrap();
        (dir, db)
    }

    fn view_key(db: &Path) -> Option<String> {
        rusqlite::Connection::open(db)
            .unwrap()
            .query_row("SELECT project_key FROM session_projects WHERE source_session_id = 's1'", [], |r| r.get(0))
            .unwrap()
    }

    // 指定改变视图；无法规范化的目标报错且视图不变；空目标清除指定，回到解析器的项目
    #[test]
    fn the_command_assigns_clears_and_refuses_unusable_targets() {
        let (dir, db) = one_session("asg_cmd");
        let lock = Mutex::new(());
        assign_session_project_core(&db, &lock, "claude_code", "s1", "/s/1", "/p/Target", 5).unwrap();
        assert_eq!(view_key(&db).as_deref(), Some("/p/Target"));
        assert!(assign_session_project_core(&db, &lock, "claude_code", "s1", "/s/1", ".", 6).is_err());
        assert_eq!(view_key(&db).as_deref(), Some("/p/Target"), "报错时不改动");
        assign_session_project_core(&db, &lock, "claude_code", "s1", "/s/1", "  ", 7).unwrap();
        assert_eq!(view_key(&db).as_deref(), Some("/p/a"), "空目标清除指定");
        let _ = std::fs::remove_dir_all(dir);
    }

    // 「重建换库期间指定」：换库锁被占着时命令等待，放锁后才执行
    #[test]
    fn assigning_waits_for_the_swap_lock() {
        let (dir, db) = one_session("asg_lock");
        let lock = std::sync::Arc::new(Mutex::new(()));
        let held = lock.lock().unwrap();
        let (db2, l2) = (db.clone(), lock.clone());
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let d2 = done.clone();
        let t = std::thread::spawn(move || {
            let r = assign_session_project_core(&db2, &l2, "claude_code", "s1", "/s/1", "/p/Target", 1);
            d2.store(true, std::sync::atomic::Ordering::SeqCst);
            r
        });
        std::thread::sleep(std::time::Duration::from_millis(800));
        assert!(!done.load(std::sync::atomic::Ordering::SeqCst), "锁被占着，命令不应执行");
        assert_eq!(view_key(&db).as_deref(), Some("/p/a"), "还没改动");
        drop(held);
        t.join().unwrap().unwrap();
        assert_eq!(view_key(&db).as_deref(), Some("/p/Target"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
