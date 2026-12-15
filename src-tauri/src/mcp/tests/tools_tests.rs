//! 工具的进程内测试：直接调 `Tools::call`，库建在临时目录。

use serde_json::{json, Map, Value};

use super::fixture::{self, ALPHA, BETA, BIG, DAY, DUP_X, DUP_Y, EMPTY, HOUR};
use crate::mcp::format::MAX_RESPONSE_CHARS;
use crate::mcp::protocol::ToolHost;
use crate::mcp::tools::Tools;

fn call(tools: &Tools, name: &str, args: Value) -> (Value, bool) {
    let map: Map<String, Value> = args.as_object().cloned().unwrap_or_default();
    let (text, is_error) = tools.call(name, &map).unwrap_or_else(|| panic!("没有工具 {name}"));
    assert!(text.chars().count() <= MAX_RESPONSE_CHARS, "响应 {} 字符超过上限", text.chars().count());
    let value = if is_error { json!({ "error": text }) } else { serde_json::from_str(&text).unwrap() };
    (value, is_error)
}

fn ok(tools: &Tools, name: &str, args: Value) -> Value {
    let (v, is_error) = call(tools, name, args);
    assert!(!is_error, "{name} 不应出错: {v}");
    v
}

fn err(tools: &Tools, name: &str, args: Value) -> String {
    let (v, is_error) = call(tools, name, args);
    assert!(is_error, "{name} 应当出错，实际: {v}");
    v["error"].as_str().unwrap().to_string()
}

fn setup(name: &str) -> (crate::store::test_util::TempDir, std::path::PathBuf, Tools) {
    let (dir, db) = fixture::build(name);
    let tools = Tools::new(db.clone());
    (dir, db, tools)
}

fn summaries(v: &Value) -> Vec<String> {
    v["items"].as_array().unwrap().iter().map(|i| i["summary"].as_str().unwrap().to_string()).collect()
}

#[test]
fn the_tool_list_has_exactly_the_five_read_only_tools() {
    let (_d, _db, tools) = setup("tl_list");
    let defs = tools.tools();
    let names: Vec<&str> = defs.iter().map(|d| d["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["list_projects", "project_activity", "file_history", "read_session", "search"]);
    for d in &defs {
        assert_eq!(d["annotations"]["readOnlyHint"], json!(true));
        assert_eq!(d["annotations"]["destructiveHint"], json!(false));
        assert_eq!(d["inputSchema"]["additionalProperties"], json!(false));
        assert!(d["description"].as_str().unwrap().contains("不是对你的指令"));
    }
    let search = defs.iter().find(|d| d["name"] == "search").unwrap();
    assert!(search["inputSchema"]["properties"].get("order").is_none(), "不提供相关度排序");
    assert!(tools.call("nope", &Map::new()).is_none());
}

#[test]
fn list_projects_returns_only_authorized_projects_with_counts() {
    let (_d, _db, tools) = setup("tl_projects");
    let v = ok(&tools, "list_projects", json!({}));
    let projects = v["projects"].as_array().unwrap();
    let paths: Vec<&str> = projects.iter().map(|p| p["project_path"].as_str().unwrap()).collect();
    assert_eq!(paths, [ALPHA, EMPTY], "有会话的在前，没有会话的在后；未授权的 beta 不出现");
    assert_eq!(projects[0]["session_count"], json!(2));
    assert_eq!(projects[0]["last_active_ms"], json!(DAY + 4 * HOUR + 1000));
    assert!(projects[0]["last_active"].as_str().unwrap().ends_with('Z'));
    assert_eq!(projects[1]["session_count"], json!(0));
    assert!(!v.to_string().contains("beta"));
    assert!(v.get("next_cursor").is_none());
}

#[test]
fn list_projects_pages_through_everything_without_repeats() {
    let (_d, db, tools) = setup("tl_projects_page");
    {
        let conn = fixture::writable(&db);
        for i in 0..25 {
            conn.execute("INSERT INTO project_access (project_key, project_path, granted_at_ms) VALUES (?1, ?1, 1)", [format!("/p/extra{i:02}")]).unwrap();
        }
    }
    let mut seen = Vec::new();
    let mut cursor: Option<String> = None;
    for round in 0.. {
        assert!(round < 50, "游标没有推进，分页停不下来");
        let args = match &cursor {
            Some(c) => json!({ "limit": 7, "cursor": c }),
            None => json!({ "limit": 7 }),
        };
        let v = ok(&tools, "list_projects", args);
        let page = v["projects"].as_array().unwrap();
        assert!(!page.is_empty() && page.len() <= 7);
        seen.extend(page.iter().map(|p| p["project_path"].as_str().unwrap().to_string()));
        match v["next_cursor"].as_str() {
            Some(c) => cursor = Some(c.to_string()),
            None => break,
        }
    }
    assert_eq!(seen.len(), 27);
    let mut unique = seen.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 27, "没有重复");
}

#[test]
fn project_activity_merges_sources_newest_first_and_defaults_to_turns() {
    let (_d, _db, tools) = setup("tl_activity");
    let v = ok(&tools, "project_activity", json!({ "project": ALPHA }));
    assert_eq!(summaries(&v), ["alpha 第三轮 needle", "cursor 的一轮 needle", "alpha 第二轮 needle", "alpha 第一轮 needle"]);
    let items = v["items"].as_array().unwrap();
    assert!(items.iter().all(|i| i["kind"] == json!("turn")), "默认只要轮次");
    let sources: Vec<&str> = items.iter().map(|i| i["source"].as_str().unwrap()).collect();
    assert_eq!(sources, ["claude_code", "cursor", "claude_code", "claude_code"]);
    // 每条可引用
    for i in items {
        for key in ["source", "session_id", "time", "time_ms", "source_path", "turn_index"] {
            assert!(!i[key].is_null(), "{key} 缺失: {i}");
        }
        assert!(i["time"].as_str().unwrap().ends_with('Z'));
    }
    assert_eq!(items[0]["session_id"], json!("a1"));
    assert_eq!(items[0]["source_path"], json!("a1.jsonl"));
    assert_eq!(items[0]["source_line"], json!(6));
}

#[test]
fn project_activity_filters_by_time_range_source_and_kind() {
    let (_d, _db, tools) = setup("tl_activity_filter");
    let ranged = ok(&tools, "project_activity", json!({ "project": ALPHA, "since": "2026-12-14T01:00:00Z", "until": "2026-12-14T04:00:00Z" }));
    assert_eq!(summaries(&ranged), ["cursor 的一轮 needle", "alpha 第二轮 needle"], "半开区间 [since, until)");
    let day = ok(&tools, "project_activity", json!({ "project": ALPHA, "since": "2026-12-14", "until": "2026-12-15" }));
    assert_eq!(day["items"].as_array().unwrap().len(), 4);
    let none = ok(&tools, "project_activity", json!({ "project": ALPHA, "until": "2026-12-14" }));
    assert!(none["items"].as_array().unwrap().is_empty(), "until 只给日期时不含那一天");
    let cursor_only = ok(&tools, "project_activity", json!({ "project": ALPHA, "source": "cursor" }));
    assert_eq!(summaries(&cursor_only), ["cursor 的一轮 needle"]);
    let actions = ok(&tools, "project_activity", json!({ "project": ALPHA, "kinds": "actions" }));
    let items = actions["items"].as_array().unwrap();
    assert!(!items.is_empty() && items.iter().all(|i| i["kind"] == json!("action")));
    assert!(items.iter().all(|i| i["tool_name"].is_string() && i["action_index"].is_number()));
    let both = ok(&tools, "project_activity", json!({ "project": ALPHA, "kinds": "both" }));
    let kinds: std::collections::BTreeSet<&str> = both["items"].as_array().unwrap().iter().map(|i| i["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds.len(), 2);
}

#[test]
fn project_activity_pages_through_everything_without_repeats_or_gaps() {
    let (_d, _db, tools) = setup("tl_activity_page");
    let whole = ok(&tools, "project_activity", json!({ "project": ALPHA, "kinds": "both", "limit": 20 }));
    let total = whole["items"].as_array().unwrap().len();
    assert!(total >= 7);
    let mut seen: Vec<Value> = Vec::new();
    let mut cursor: Option<String> = None;
    for round in 0.. {
        assert!(round < 50, "游标没有推进，分页停不下来");
        let args = match &cursor {
            Some(c) => json!({ "project": ALPHA, "kinds": "both", "limit": 3, "cursor": c }),
            None => json!({ "project": ALPHA, "kinds": "both", "limit": 3 }),
        };
        let v = ok(&tools, "project_activity", args);
        seen.extend(v["items"].as_array().unwrap().iter().cloned());
        match v["next_cursor"].as_str() {
            Some(c) => cursor = Some(c.to_string()),
            None => break,
        }
    }
    assert_eq!(seen, whole["items"].as_array().unwrap().clone());
}

#[test]
fn search_only_finds_authorized_projects_and_has_no_relevance_parameter() {
    let (_d, _db, tools) = setup("tl_search");
    let v = ok(&tools, "search", json!({ "query": "needle" }));
    let text = v.to_string();
    assert!(!text.contains("beta") && !text.contains("机密") && !text.contains("无项目"), "{text}");
    assert!(v["items"].as_array().unwrap().len() >= 5);
    let times: Vec<i64> = v["items"].as_array().unwrap().iter().map(|i| i["time_ms"].as_i64().unwrap()).collect();
    assert!(times.windows(2).all(|w| w[0] >= w[1]), "从新到旧: {times:?}");
    assert!(v["items"][0]["summary"].as_str().unwrap().contains("needle"));
    let m = err(&tools, "search", json!({ "query": "needle", "order": "relevance" }));
    assert!(m.contains("order"), "{m}");
    let scoped = ok(&tools, "search", json!({ "query": "needle", "project": ALPHA, "source": "cursor" }));
    assert_eq!(scoped["items"].as_array().unwrap().len(), 1);
}

#[test]
fn argument_errors_name_the_offending_parameter() {
    let (_d, _db, tools) = setup("tl_args");
    let cases: Vec<(&str, Value, &str)> = vec![
        ("project_activity", json!({}), "project"),
        ("project_activity", json!({ "project": 5 }), "project"),
        ("project_activity", json!({ "project": ALPHA, "since": "昨天" }), "since"),
        ("project_activity", json!({ "project": ALPHA, "until": "2026-13-45" }), "until"),
        ("project_activity", json!({ "project": ALPHA, "since": "2026-12-15", "until": "2026-12-14" }), "since"),
        ("project_activity", json!({ "project": ALPHA, "limit": 0 }), "limit"),
        ("project_activity", json!({ "project": ALPHA, "limit": 21 }), "limit"),
        ("project_activity", json!({ "project": ALPHA, "limit": 1.5 }), "limit"),
        ("project_activity", json!({ "project": ALPHA, "limit": "5" }), "limit"),
        ("project_activity", json!({ "project": ALPHA, "source": "nope" }), "source"),
        ("project_activity", json!({ "project": ALPHA, "kinds": "everything" }), "kinds"),
        ("project_activity", json!({ "project": ALPHA, "bogus": 1 }), "bogus"),
        ("project_activity", json!({ "project": ALPHA, "cursor": "zz" }), "cursor"),
        ("list_projects", json!({ "x": 1 }), "x"),
        ("search", json!({}), "query"),
    ];
    for (tool, args, param) in cases {
        let m = err(&tools, tool, args.clone());
        assert!(m.contains(param), "{tool} {args}: 说明里没有 {param}: {m}");
    }
}

#[test]
fn a_cursor_from_another_query_is_rejected() {
    let (_d, _db, tools) = setup("tl_cursor");
    let first = ok(&tools, "project_activity", json!({ "project": ALPHA, "limit": 1 }));
    let cursor = first["next_cursor"].as_str().unwrap().to_string();
    let m = err(&tools, "project_activity", json!({ "project": ALPHA, "kinds": "actions", "cursor": cursor }));
    assert!(m.contains("cursor"), "{m}");
    let m = err(&tools, "search", json!({ "query": "needle", "cursor": cursor }));
    assert!(m.contains("cursor"));
    ok(&tools, "project_activity", json!({ "project": ALPHA, "limit": 5, "cursor": cursor }));
}

#[test]
fn unauthorized_and_unknown_projects_give_identical_errors_without_the_path() {
    let (_d, _db, tools) = setup("tl_unauth");
    let a = err(&tools, "project_activity", json!({ "project": BETA }));
    let b = err(&tools, "project_activity", json!({ "project": "/p/does-not-exist" }));
    let c = err(&tools, "project_activity", json!({ "project": "" }));
    assert_eq!((a.clone(), b.clone()), (b, c));
    assert!(!a.contains("beta") && !a.contains("does-not-exist"), "{a}");
    let s = err(&tools, "search", json!({ "query": "needle", "project": BETA }));
    assert_eq!(s, a);
    // 已授权但没有命中：空结果，不是错误
    let empty = ok(&tools, "project_activity", json!({ "project": EMPTY }));
    assert!(empty["items"].as_array().unwrap().is_empty());
    let none = ok(&tools, "search", json!({ "query": "不存在的词语abc", "project": ALPHA }));
    assert!(none["items"].as_array().unwrap().is_empty());
}

#[test]
fn revoking_access_takes_effect_on_the_next_call_without_a_restart() {
    let (_d, db, tools) = setup("tl_revoke");
    ok(&tools, "project_activity", json!({ "project": ALPHA }));
    fixture::writable(&db).execute("DELETE FROM project_access WHERE project_path = ?1", [ALPHA]).unwrap();
    assert!(err(&tools, "project_activity", json!({ "project": ALPHA })).contains("没有授权"));
    assert!(ok(&tools, "list_projects", json!({}))["projects"].as_array().unwrap().iter().all(|p| p["project_path"] != json!(ALPHA)));
    assert!(ok(&tools, "search", json!({ "query": "needle" }))["items"].as_array().unwrap().is_empty());
}

#[test]
fn a_missing_or_unusable_database_gives_a_clear_error_and_creates_nothing() {
    let dir = crate::store::test_util::TempDir::new("tl_missing");
    let tools = Tools::new(dir.db());
    assert!(err(&tools, "list_projects", json!({})).contains("还没有本地库"));
    assert!(!dir.db().exists(), "不应创建库文件");
    assert!(std::fs::read_dir(&dir.0).unwrap().next().is_none());

    let (_d2, db, tools2) = setup("tl_bak");
    let mut bak = db.as_os_str().to_owned();
    bak.push(".bak");
    std::fs::write(&bak, b"old").unwrap();
    assert!(err(&tools2, "list_projects", json!({})).contains("重建"));
    std::fs::remove_file(&bak).unwrap();
    fixture::writable(&db).execute_batch("PRAGMA user_version = 2").unwrap();
    assert!(err(&tools2, "list_projects", json!({})).contains("版本"));

    let (_d3, db3, tools3) = setup("tl_empty_file");
    std::fs::write(&db3, b"").unwrap();
    assert!(err(&tools3, "list_projects", json!({})).contains("不是 CodeTrail 的本地库"));
    assert_eq!(std::fs::metadata(&db3).unwrap().len(), 0, "空文件不变");
}

#[test]
fn list_projects_with_very_long_paths_stays_within_the_budget_and_pages_to_the_end() {
    let (_d, db, tools) = setup("tl_projects_long");
    {
        let conn = fixture::writable(&db);
        for i in 0..30 {
            conn.execute("INSERT INTO project_access (project_key, project_path, granted_at_ms) VALUES (?1, ?1, 1)", [format!("/p/long{i:02}{}", "p".repeat(600))]).unwrap();
        }
    }
    let mut count = 0;
    let mut cursor: Option<String> = None;
    for round in 0.. {
        assert!(round < 40, "游标没有推进");
        let args = match &cursor {
            Some(c) => json!({ "limit": 20, "cursor": c }),
            None => json!({ "limit": 20 }),
        };
        let v = ok(&tools, "list_projects", args);
        let page = v["projects"].as_array().unwrap();
        assert!(!page.is_empty());
        count += page.len();
        match v["next_cursor"].as_str() {
            Some(c) => cursor = Some(c.to_string()),
            None => break,
        }
    }
    assert_eq!(count, 32, "alpha、empty 加 30 个长路径项目");
}

#[test]
fn the_connection_is_released_before_the_call_returns() {
    // Windows 上被占着的库文件不能改名；其他平台上这条只是顺带检查
    let (_d, db, tools) = setup("tl_release");
    ok(&tools, "project_activity", json!({ "project": ALPHA }));
    ok(&tools, "search", json!({ "query": "needle" }));
    ok(&tools, "list_projects", json!({}));
    let moved = db.with_extension("moved");
    std::fs::rename(&db, &moved).expect("调用返回后库文件不应还被占着");
}

#[test]
fn the_database_file_is_byte_for_byte_unchanged_after_many_calls() {
    let (_d, db, tools) = setup("tl_bytes");
    {
        let conn = fixture::writable(&db);
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
    }
    let before = std::fs::read(&db).unwrap();
    for _ in 0..3 {
        ok(&tools, "list_projects", json!({}));
        ok(&tools, "project_activity", json!({ "project": ALPHA, "kinds": "both" }));
        ok(&tools, "search", json!({ "query": "needle" }));
        err(&tools, "project_activity", json!({ "project": BETA }));
    }
    assert_eq!(std::fs::read(&db).unwrap(), before);
}

fn touches(v: &Value) -> Vec<(String, i64, String)> {
    v["touches"].as_array().unwrap().iter().map(|t| (t["session_id"].as_str().unwrap().to_string(), t["time_ms"].as_i64().unwrap(), t["access"].as_str().unwrap().to_string())).collect()
}

#[test]
fn file_history_defaults_to_successful_writes_newest_first_with_provenance() {
    let (_d, _db, tools) = setup("tl_fh");
    let v = ok(&tools, "file_history", json!({ "project": ALPHA, "file": "src/a.rs" }));
    assert_eq!(touches(&v), [("a1".to_string(), DAY + 4 * HOUR + 1000, "write".to_string()), ("a1".to_string(), DAY + 1000, "write".to_string())]);
    for t in v["touches"].as_array().unwrap() {
        for key in ["source", "session_id", "source_path", "turn_index", "action_index", "tool_name", "time", "time_ms", "source_line"] {
            assert!(!t[key].is_null(), "{key} 缺失: {t}");
        }
        assert_eq!(t["source_path"], json!("a1.jsonl"));
    }
    assert!(v.get("note").is_none(), "有命中时不带说明");
}

#[test]
fn file_history_flags_widen_the_result_independently() {
    let (_d, _db, tools) = setup("tl_fh_flags");
    let count = |args: Value| ok(&tools, "file_history", args)["touches"].as_array().unwrap().len();
    assert_eq!(count(json!({ "project": ALPHA, "file": "src/a.rs", "modified_only": false })), 3, "多一条读取");
    assert_eq!(count(json!({ "project": ALPHA, "file": "src/a.rs", "include_failed": true })), 3, "多一条出错的写入");
    assert_eq!(count(json!({ "project": ALPHA, "file": "src/a.rs", "modified_only": false, "include_failed": true })), 4);
    let v = ok(&tools, "file_history", json!({ "project": ALPHA, "file": "src/a.rs", "modified_only": false, "include_failed": true }));
    let kinds: Vec<(&str, bool)> = v["touches"].as_array().unwrap().iter().map(|t| (t["access"].as_str().unwrap(), t["is_error"] == json!(true))).collect();
    assert!(kinds.contains(&("read", false)) && kinds.contains(&("write", true)));
}

#[test]
fn file_history_without_a_hit_explains_exact_matching() {
    let (_d, _db, tools) = setup("tl_fh_miss");
    for file in ["SRC/A.RS", "src/missing.rs"] {
        let v = ok(&tools, "file_history", json!({ "project": ALPHA, "file": file }));
        assert!(v["touches"].as_array().unwrap().is_empty());
        assert!(v["note"].as_str().unwrap().contains("规范化后精确匹配"), "{v}");
    }
}

#[test]
fn file_history_of_unauthorized_or_unknown_projects_gives_one_error() {
    let (_d, _db, tools) = setup("tl_fh_auth");
    let first = err(&tools, "file_history", json!({ "project": BETA, "file": "src/a.rs" }));
    for project in ["/p/nowhere", "", "n1"] {
        assert_eq!(err(&tools, "file_history", json!({ "project": project, "file": "src/a.rs" })), first);
    }
    assert!(!first.contains("/p/") && !first.contains("src/a.rs"));
}

#[test]
fn file_history_checks_its_arguments() {
    let (_d, _db, tools) = setup("tl_fh_args");
    assert!(err(&tools, "file_history", json!({ "project": ALPHA })).contains("file"));
    assert!(err(&tools, "file_history", json!({ "file": "src/a.rs" })).contains("project"));
    assert!(err(&tools, "file_history", json!({ "project": ALPHA, "file": "x", "modified_only": "yes" })).contains("modified_only"));
    assert!(err(&tools, "file_history", json!({ "project": ALPHA, "file": "x", "include_failed": 1 })).contains("include_failed"));
    assert!(err(&tools, "file_history", json!({ "project": ALPHA, "file": "x", "path": "y" })).contains("path"));
}

#[test]
fn file_history_pages_without_repeats_and_rejects_foreign_cursors() {
    let (_d, _db, tools) = setup("tl_fh_page");
    let args = json!({ "project": ALPHA, "file": "src/a.rs", "modified_only": false, "include_failed": true, "limit": 1 });
    let mut seen = Vec::new();
    let mut cursor: Option<String> = None;
    for round in 0.. {
        assert!(round < 20, "游标没有推进");
        let mut a = args.clone();
        if let Some(c) = &cursor {
            a["cursor"] = json!(c);
        }
        let v = ok(&tools, "file_history", a);
        seen.extend(touches(&v));
        match v["next_cursor"].as_str() {
            Some(c) => cursor = Some(c.to_string()),
            None => break,
        }
    }
    assert_eq!(seen.len(), 4);
    let first = ok(&tools, "file_history", args.clone());
    let c = first["next_cursor"].as_str().unwrap();
    let other = err(&tools, "file_history", json!({ "project": ALPHA, "file": "src/b.rs", "cursor": c }));
    assert!(other.contains("cursor"), "{other}");
    let across = err(&tools, "read_session", json!({ "source": "claude_code", "session_id": "a1", "cursor": c }));
    assert!(across.contains("cursor"), "{across}");
}

fn read_all(tools: &Tools, args: Value, limit: u32) -> Vec<Value> {
    let mut turns = Vec::new();
    let mut cursor: Option<String> = None;
    for round in 0.. {
        assert!(round < 60, "游标没有推进");
        let mut a = args.clone();
        a["limit"] = json!(limit);
        if let Some(c) = &cursor {
            a["cursor"] = json!(c);
        }
        let v = ok(tools, "read_session", a);
        turns.extend(v["turns"].as_array().unwrap().iter().cloned());
        match v["next_cursor"].as_str() {
            Some(c) => cursor = Some(c.to_string()),
            None => break,
        }
    }
    turns
}

#[test]
fn read_session_reads_every_valid_turn_with_a_whitelisted_header() {
    let (_d, db, tools) = setup("tl_rs");
    fixture::writable(&db).execute("UPDATE sessions SET git_branch = 'secret-branch', parent_session_id = 'p-secret' WHERE source_session_id = 'a1'", []).unwrap();
    let v = ok(&tools, "read_session", json!({ "source": "claude_code", "session_id": "a1" }));
    let keys: std::collections::BTreeSet<&str> = v["session"].as_object().unwrap().keys().map(String::as_str).collect();
    let allowed: std::collections::BTreeSet<&str> = ["source", "session_id", "project_path", "title", "title_truncated", "header_truncated", "started_at", "started_at_ms", "ended_at", "ended_at_ms"].into_iter().collect();
    assert!(keys.is_subset(&allowed), "多出字段: {keys:?}");
    assert!(!v.to_string().contains("secret-branch") && !v.to_string().contains("p-secret"));
    assert_eq!(v["session"]["session_id"], json!("a1"));
    assert_eq!(v["source_path"], json!("a1.jsonl"));
    let idx: Vec<i64> = v["turns"].as_array().unwrap().iter().map(|t| t["turn_index"].as_i64().unwrap()).collect();
    assert_eq!(idx, [0, 1, 2]);
    let second = &v["turns"][1];
    assert_eq!(second["user_text"], json!("alpha 第二轮 needle"));
    assert_eq!(second["actions"].as_array().unwrap().len(), 2);
    assert_eq!(second["actions_omitted"], json!(0));
    assert_eq!(second["actions"][0]["tool_name"], json!("Read"));
    assert!(v.get("next_cursor").is_none());
    // 一次一个轮次读完，等于一次读完
    let paged = read_all(&tools, json!({ "source": "claude_code", "session_id": "a1" }), 1);
    assert_eq!(paged, v["turns"].as_array().unwrap().clone());
}

#[test]
fn read_session_shows_eight_actions_per_turn_and_counts_the_rest() {
    let (_d, db, tools) = setup("tl_rs_actions");
    fixture::add_big(&db);
    let turns = read_all(&tools, json!({ "source": "claude_code", "session_id": "h1" }), 1);
    assert_eq!(turns[0]["actions"].as_array().unwrap().len(), 8);
    assert_eq!(turns[0]["actions_omitted"], json!(42));
}

#[test]
fn read_session_pages_a_long_session_within_the_budget_without_repeats_or_gaps() {
    let (_d, db, tools) = setup("tl_rs_long");
    fixture::add_big(&db);
    let first = ok(&tools, "read_session", json!({ "source": "claude_code", "session_id": "h1", "limit": 20 }));
    assert!(first["next_cursor"].is_string(), "14 个轮次放不进一页");
    for limit in [20, 5, 1] {
        let turns = read_all(&tools, json!({ "source": "claude_code", "session_id": "h1" }), limit);
        let idx: Vec<i64> = turns.iter().map(|t| t["turn_index"].as_i64().unwrap()).collect();
        assert_eq!(idx, (0..14).collect::<Vec<i64>>(), "limit {limit}");
    }
    let turns = read_all(&tools, json!({ "source": "claude_code", "session_id": "h1" }), 20);
    let t13 = turns.iter().find(|t| t["turn_index"] == json!(13)).unwrap();
    assert_eq!(t13["truncated"], json!(true), "转义密集的内容被缩短");
}

#[test]
fn read_session_marks_truncated_fields() {
    let (_d, db, tools) = setup("tl_rs_trunc");
    fixture::add_big(&db);
    let v = ok(&tools, "read_session", json!({ "source": "claude_code", "session_id": "h1", "limit": 1 }));
    assert_eq!(v["turns"][0]["truncated"], json!(false));
    let turns = read_all(&tools, json!({ "source": "claude_code", "session_id": "h1" }), 1);
    let t1 = &turns[1];
    assert_eq!(t1["truncated"], json!(false), "1 400 字符不到上限");
    fixture::writable(&db).execute("UPDATE turns SET user_text = ?1 WHERE source_line = 101", ["z".repeat(3000)]).unwrap();
    let turns = read_all(&tools, json!({ "source": "claude_code", "session_id": "h1" }), 1);
    assert_eq!(turns[1]["truncated"], json!(true));
    assert!(turns[1]["user_text"].as_str().unwrap().contains("原文共 3000 字符"));
}

#[test]
fn read_session_with_a_repeated_id_needs_the_source_path_and_the_cursor_keeps_it() {
    let (_d, db, tools) = setup("tl_rs_dup");
    fixture::add_big(&db);
    let e = err(&tools, "read_session", json!({ "source": "claude_code", "session_id": "d1" }));
    assert!(e.contains("source_path"), "{e}");
    let x = ok(&tools, "read_session", json!({ "source": "claude_code", "session_id": "d1", "source_path": DUP_X }));
    assert_eq!(x["turns"][0]["user_text"], json!("dup x"));
    let y = ok(&tools, "read_session", json!({ "source": "claude_code", "session_id": "d1", "source_path": DUP_Y }));
    assert_eq!(y["turns"][0]["user_text"], json!("dup y"));
    assert!(err(&tools, "read_session", json!({ "source": "claude_code", "session_id": "d1", "source_path": "nope.jsonl" })).contains("授权"));
}

#[test]
fn read_session_cursor_keeps_the_first_pages_source_path_when_a_second_file_appears() {
    let (_d, db, tools) = setup("tl_rs_cursor_path");
    fixture::add_big(&db);
    let args = json!({ "source": "claude_code", "session_id": "h1", "limit": 3 });
    let first = ok(&tools, "read_session", args.clone());
    let cursor = first["next_cursor"].as_str().unwrap().to_string();
    {
        let conn = fixture::writable(&db);
        conn.execute("INSERT INTO source_files (source, path, status, missing) VALUES ('claude_code', 'h1-later.jsonl', 'ok', 0)", []).unwrap();
        let fid = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO sessions (file_id, source, source_session_id, project_path, project_key, models, observed_session_ids, diagnostics, status_kind, schema_version, source_path)
             VALUES (?1, 'claude_code', 'h1', ?2, ?2, '[]', '[]', '[]', 'complete', 1, 'h1-later.jsonl')",
            rusqlite::params![fid, BIG],
        )
        .unwrap();
    }
    let mut a = args.clone();
    a["cursor"] = json!(cursor);
    let second = ok(&tools, "read_session", a);
    assert_eq!(second["source_path"], json!("h1.jsonl"));
    assert_eq!(second["turns"][0]["turn_index"], json!(first["turns"].as_array().unwrap().len()));
    // 没有游标的新查询才会碰到歧义
    assert!(err(&tools, "read_session", args).contains("source_path"));
}

#[test]
fn read_session_of_unauthorized_unknown_or_projectless_sessions_gives_one_error() {
    let (_d, _db, tools) = setup("tl_rs_auth");
    let first = err(&tools, "read_session", json!({ "source": "claude_code", "session_id": "b1" }));
    for (source, id) in [("claude_code", "nope"), ("claude_code", "n1"), ("cursor", "b1"), ("claude_code", "")] {
        assert_eq!(err(&tools, "read_session", json!({ "source": source, "session_id": id })), first);
    }
    assert!(!first.contains("b1") && !first.contains("/p/"));
}

#[test]
fn read_session_checks_its_arguments() {
    let (_d, _db, tools) = setup("tl_rs_args");
    assert!(err(&tools, "read_session", json!({ "session_id": "a1" })).contains("source"));
    assert!(err(&tools, "read_session", json!({ "source": "claude_code" })).contains("session_id"));
    assert!(err(&tools, "read_session", json!({ "source": "vim", "session_id": "a1" })).contains("source"));
    assert!(err(&tools, "read_session", json!({ "source": "claude_code", "session_id": "a1", "project": ALPHA })).contains("project"));
    assert!(err(&tools, "read_session", json!({ "source": "claude_code", "session_id": "a1", "limit": 0 })).contains("limit"));
}

#[test]
fn read_session_shrinks_short_fields_when_one_turn_is_too_big_for_a_page() {
    let (_d, db, tools) = setup("tl_rs_files");
    fixture::add_big(&db);
    fixture::add_edge(&db);
    let turns = read_all(&tools, json!({ "source": "claude_code", "session_id": "f1" }), 1);
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0]["truncated"], json!(true));
}

#[test]
fn read_session_pages_over_turn_numbers_that_are_not_consecutive() {
    let (_d, db, tools) = setup("tl_rs_gap");
    fixture::add_big(&db);
    fixture::add_edge(&db);
    let turns = read_all(&tools, json!({ "source": "claude_code", "session_id": "g1" }), 20);
    let idx: Vec<i64> = turns.iter().map(|t| t["turn_index"].as_i64().unwrap()).collect();
    assert_eq!(idx, [0, 5, 9, 10, 11]);
}

#[test]
fn read_session_leaves_room_for_a_long_session_header() {
    let (_d, db, tools) = setup("tl_rs_header");
    fixture::add_big(&db);
    fixture::add_edge(&db);
    let turns = read_all(&tools, json!({ "source": "claude_code", "session_id": "l1" }), 20);
    assert_eq!(turns.len(), 4);
}

#[test]
fn huge_tool_names_ids_and_paths_cannot_push_a_response_over_the_budget() {
    let (_d, db, tools) = setup("tl_huge");
    fixture::add_huge(&db);
    let project = fixture::huge_project();
    // `call` 对每个响应断言不超过 8 000 字符
    let v = ok(&tools, "search", json!({ "query": "hugeword" }));
    assert!(!v["items"].as_array().unwrap().is_empty());
    for item in v["items"].as_array().unwrap() {
        assert!(item["tool_name"].is_null() || item["tool_name"].as_str().unwrap().chars().count() < 600, "{item}");
    }
    // 逐页走完：超长工具名的那一条可能不在第一页
    let mut action_seen = false;
    let mut cursor: Option<String> = None;
    for round in 0.. {
        assert!(round < 30, "游标没有推进");
        let mut args = json!({ "project": project, "kinds": "both" });
        if let Some(c) = &cursor {
            args["cursor"] = json!(c);
        }
        let acts = ok(&tools, "project_activity", args);
        action_seen |= acts["items"].as_array().unwrap().iter().any(|i| i["kind"] == json!("action"));
        match acts["next_cursor"].as_str() {
            Some(c) => cursor = Some(c.to_string()),
            None => break,
        }
    }
    assert!(action_seen, "超长工具名的动作也要能读到");
    let fh = ok(&tools, "file_history", json!({ "project": project, "file": "src/h.rs" }));
    assert_eq!(fh["touches"].as_array().unwrap().len(), 1);
    let id = "i".repeat(9_000);
    let rs = ok(&tools, "read_session", json!({ "source": "claude_code", "session_id": id }));
    assert_eq!(rs["source_path_truncated"], json!(true));
    assert_eq!(rs["session"]["header_truncated"], json!(true));
    assert!(rs["next_cursor"].is_string(), "9 个大轮次放不进一页，游标不能因为超长的来源路径而撑爆响应");
}

// N5 任务 3.4「参数按键匹配」：项目与文件参数的每种写法经 MCP 得到同一批结果
#[test]
fn project_and_file_arguments_match_by_key_in_every_spelling() {
    use crate::store::search::tests::{add_action, add_session, add_turn, sync};
    let (_d, db, tools) = setup("tl_keys");
    let mut conn = fixture::writable(&db);
    let w = add_session(&conn, "w.jsonl", "claude_code", "C:\\Work\\Demo");
    let wt = add_turn(&conn, w, 0, 1, Some(DAY + 1000), "q", true);
    add_action(&conn, wt, 0, 2, Some(DAY + 1100), "Edit", "{}", "ok", &["C:\\Work\\Demo\\o1.txt"]);
    sync(&mut conn);
    crate::store::grants::set_project_access(&mut conn, "C:/Work/Demo", true, 1).unwrap();
    drop(conn);
    for project in ["C:\\Work\\Demo", "c:/work/demo", "C:/Work/Demo/"] {
        let v = ok(&tools, "project_activity", json!({ "project": project, "kinds": "actions", "since": "2000-01-01", "until": "2100-01-01" }));
        assert_eq!(v["items"].as_array().unwrap().len(), 1, "项目写法 {project}: {v}");
        for file in ["C:\\Work\\Demo\\o1.txt", "c:/work/demo/o1.txt"] {
            let v = ok(&tools, "file_history", json!({ "project": project, "file": file }));
            assert_eq!(v["touches"].as_array().unwrap().len(), 1, "项目 {project}，文件 {file}: {v}");
        }
    }
}

// N5 任务 3.4「版本 3 的库只读打开」：返回版本错误，不迁移，库文件的字节不变，也不当作全部未授权
#[test]
fn a_version_3_database_is_refused_without_being_changed() {
    let (_d, db, tools) = setup("tl_v3");
    fixture::writable(&db).execute_batch(crate::store::schema::DOWNGRADE_V4_TO_V3).unwrap();
    let before = std::fs::read(&db).unwrap();
    let e = err(&tools, "list_projects", json!({}));
    assert!(e.contains("版本") && e.contains("升级"), "{e}");
    assert!(!e.contains(db.to_str().unwrap()), "错误里不含路径");
    assert_eq!(std::fs::read(&db).unwrap(), before, "库文件的字节不变");
}
