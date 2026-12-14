export interface ToolInfo {
  tool_name: string;
  tool_version: string | null;
  data_path: string;
  status: string; // "found" | "not_found" | "error"
  item_count: number;
}

export interface ToolStats {
  tool_name: string;
  session_count: number;
  action_count: number;
  memory_count: number;
  last_active: number | null;
}

export interface FileInfo {
  name: string;
  path: string;
  is_dir: boolean;
  size: number;
  modified: number;
}

// read_file_content 的返回：masked_count 是被遮蔽的疑似密钥处数（reveal 为 true 时为 0）
export interface FileContent {
  content: string;
  masked_count: number;
}

export interface ProjectToolData {
  project_name: string;
  project_path: string;
  tool_name: string;
  data_items: ProjectDataItem[];
}

export interface ProjectDataItem {
  name: string;
  path: string;
  item_type: string; // "config" | "plan" | "rules" | "memory" | "session" | "claude_md" | "other"
  size: number;
  modified: number;
  preview: string | null;
}

export type TabType = 'dashboard' | 'tools' | 'settings';

export interface ActivityLog {
  id: string;
  tool: string;
  log_type: string;
  title: string;
  detail: string | null;
  model: string | null;
  project_path: string | null;
  file_path: string | null;
  timestamp: number;
  extra: string | null;
}

export interface ConversationMessage {
  bubble_id: string;
  msg_type: number; // 1=用户, 2=AI
  text: string;
  model: string | null;
  is_agentic: boolean | null;
  file_paths: string[];
}

// ── 本地 Trace 库（N2）：与 src-tauri/src/store/mod.rs 的 IngestReport、IngestStatus 对应 ──

export type IngestTrigger = 'startup' | 'manual' | 'rebuild';

export interface IngestReport {
  trigger: IngestTrigger;
  started_at_ms: number;
  finished_at_ms: number;
  files_total: number;
  files_processed: number;
  files_skipped: number;
  files_failed: number;
  files_newly_missing: number;
  walk_errors: number;
  turns_written: number;
  actions_written: number;
  duplicate_identities: number;
  masked: number;
  error: string | null;
}

// ── 项目授权（N6）：与 src-tauri/src/store/grants.rs 的 ProjectInfo 对应 ──

export interface TraceProject {
  project_path: string;
  session_count: number;
  last_active_ms: number | null;
  mcp_allowed: boolean;
}

export interface IngestStatus {
  running: boolean;
  last: IngestReport | null;
}
