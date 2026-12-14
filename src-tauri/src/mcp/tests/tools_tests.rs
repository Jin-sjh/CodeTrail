//! 工具的进程内测试：直接调 `Tools::call`，库建在临时目录。

use serde_json::{json, Map, Value};

use super::fixture::{self, ALPHA, BETA, DAY, EMPTY, HOUR};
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
            conn.execute("INSERT INTO project_access (project_path, granted_at_ms) VALUES (?1, 1)", [format!("/p/extra{i:02}")]).unwrap();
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
