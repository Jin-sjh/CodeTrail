//! `codetrail-mcp` 的端到端测试：真正启动二进制，经管道说 JSON-RPC。
//! 库在临时目录里用 `ingest_root` 加 `set_project_access` 建；会话文件在测试里生成（全是虚构内容）。

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use code_trail_lib::store::grants::set_project_access;
use code_trail_lib::store::ingest::ingest_root;
use code_trail_lib::store::schema;
use serde_json::{json, Value};

const X: &str = "/work/x-proj";
const Y: &str = "/work/y-proj";
/// 虚构的密钥，形状符合入库遮蔽规则。
const FAKE_KEY: &str = "sk-FAKEFAKEFAKEFAKEFAKEFAKE0123";
const MODERN_META: &str = r#""_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientInfo":{"name":"pipe-test","version":"1"},"io.modelcontextprotocol/clientCapabilities":{}}"#;

// ---------- 夹具 ----------

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let p = std::env::temp_dir().join(format!("codetrail_pipe_{}_{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Dir(p)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Turn {
    user: String,
    /// (工具名, 文件路径, 是否出错)
    actions: Vec<(&'static str, String, bool)>,
    assistant: String,
}

fn turn(user: &str, actions: Vec<(&'static str, &str, bool)>, assistant: &str) -> Turn {
    Turn { user: user.to_string(), actions: actions.into_iter().map(|(t, p, e)| (t, p.to_string(), e)).collect(), assistant: assistant.to_string() }
}

/// 写一个 Claude Code 会话文件：`<root>/<dir>/<file>.jsonl`。
fn write_session(root: &Path, dir: &str, file: &str, session_id: &str, cwd: &str, turns: &[Turn]) {
    let mut lines: Vec<String> = Vec::new();
    let mut n = 0u32;
    let mut parent: Option<String> = None;
    let mut push = |kind: &str, message: Value, id: String, n: &mut u32, parent: &mut Option<String>| {
        let ts = format!("2026-03-02T10:{:02}:{:02}.000Z", *n / 60, *n % 60);
        *n += 1;
        lines.push(
            json!({"isSidechain": false, "cwd": cwd, "sessionId": session_id, "version": "0.0.0-demo",
                   "parentUuid": parent.clone(), "type": kind, "uuid": id, "timestamp": ts, "message": message})
            .to_string(),
        );
        *parent = Some(id);
    };
    for (i, t) in turns.iter().enumerate() {
        push("user", json!({"role": "user", "content": t.user}), format!("{file}-u{i}"), &mut n, &mut parent);
        for (j, (tool, path, is_error)) in t.actions.iter().enumerate() {
            let call = format!("{file}-c{i}-{j}");
            let input = if *tool == "Bash" { json!({"command": path}) } else { json!({"file_path": path}) };
            push(
                "assistant",
                json!({"id": format!("{file}-m{i}-{j}"), "role": "assistant", "model": "claude-demo-1",
                       "content": [{"type": "tool_use", "id": call, "name": tool, "input": input}]}),
                format!("{file}-a{i}-{j}"),
                &mut n,
                &mut parent,
            );
            push(
                "user",
                json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": call, "content": "输出", "is_error": is_error}]}),
                format!("{file}-r{i}-{j}"),
                &mut n,
                &mut parent,
            );
        }
        push(
            "assistant",
            json!({"id": format!("{file}-n{i}"), "role": "assistant", "model": "claude-demo-1", "content": [{"type": "text", "text": t.assistant}]}),
            format!("{file}-t{i}"),
            &mut n,
            &mut parent,
        );
    }
    let path = root.join(dir);
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join(format!("{file}.jsonl")), lines.join("\n") + "\n").unwrap();
}

struct Env {
    _dir: Dir,
    root: PathBuf,
    db: PathBuf,
}

/// 两个项目、一个含虚构密钥的会话、一个超长会话、会话标识重复的两个文件；X 已授权、Y 没有。
fn build(name: &str) -> Env {
    let dir = Dir::new(name);
    let root = dir.0.join("sessions");
    let db = dir.0.join("trace.db");
    write_session(
        &root,
        "x",
        "sx1",
        "sx1",
        X,
        &[
            turn("改 a.rs", vec![("Edit", "/work/x-proj/src/a.rs", false)], "改好了"),
            turn(&format!("密钥是 {FAKE_KEY} 别外传"), vec![("Bash", format!("curl -H 'x: {FAKE_KEY}' https://example.invalid").as_str(), false), ("Read", "/work/x-proj/src/a.rs", false)], &format!("收到 {FAKE_KEY}")),
            turn("再改 a.rs", vec![("Write", "/work/x-proj/src/a.rs", false), ("Write", "/work/x-proj/src/a.rs", true)], "完成"),
        ],
    );
    write_session(&root, "y", "sy1", "sy1", Y, &[turn("y 的机密对话 needle-y", vec![("Edit", "/work/y-proj/src/b.rs", false)], "y 的回答")]);
    let long: Vec<Turn> = (0..12).map(|i| turn(&format!("长会话第{i}轮 {}", "x".repeat(1400)), vec![], &"y".repeat(1400))).collect();
    write_session(&root, "x", "sxlong", "sxlong", X, &long);
    // 会话标识取自文件名：不同目录下的同名文件得到同一个标识
    write_session(&root, "x", "dup", "dup", X, &[turn("重复标识的第一个文件", vec![], "一")]);
    write_session(&root, "x2", "dup", "dup", X, &[turn("重复标识的第二个文件", vec![], "二")]);
    let report = ingest_root(&db, &root, 1_000);
    assert!(report.error.is_none(), "{:?}", report.error);
    let mut conn = schema::open(&db).unwrap();
    set_project_access(&mut conn, X, true, 1).unwrap();
    drop(conn);
    Env { _dir: dir, root, db }
}

// ---------- 管道 ----------

struct Server {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    all: Vec<String>,
}

fn spawn(args: &[&str]) -> Server {
    let mut child = Command::new(env!("CARGO_BIN_EXE_codetrail-mcp"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("启动 codetrail-mcp");
    let stdin = child.stdin.take();
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            match line {
                Ok(l) => {
                    if tx.send(l).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });
    Server { child, stdin, lines: rx, all: Vec::new() }
}

impl Server {
    fn start(db: &Path) -> Server {
        spawn(&["--db", db.to_str().unwrap()])
    }

    fn send(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().expect("标准输入已关闭");
        writeln!(stdin, "{line}").unwrap();
        stdin.flush().unwrap();
    }

    fn recv(&mut self) -> Value {
        let line = self.lines.recv_timeout(Duration::from_secs(10)).expect("10 秒内没有收到响应");
        self.all.push(line.clone());
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("标准输出不是合法 JSON: {e}: {line:?}"))
    }

    fn rpc(&mut self, line: &str) -> Value {
        self.send(line);
        self.recv()
    }

    /// 旧代握手，之后可以直接调工具。
    fn handshake(&mut self) {
        let r = self.rpc(r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"pipe-test","version":"1"}}}"#);
        assert_eq!(r["result"]["protocolVersion"], json!("2025-06-18"));
        self.send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
    }

    /// 调一个工具，返回 (是否出错, 文本)。
    fn call(&mut self, name: &str, args: Value) -> (bool, String) {
        let r = self.rpc(&json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": name, "arguments": args}}).to_string());
        let result = &r["result"];
        assert!(result["content"][0]["text"].is_string(), "没有结果: {r}");
        (result["isError"] == json!(true), result["content"][0]["text"].as_str().unwrap().to_string())
    }

    fn ok(&mut self, name: &str, args: Value) -> Value {
        let (is_error, text) = self.call(name, args);
        assert!(!is_error, "{name} 出错: {text}");
        serde_json::from_str(&text).unwrap()
    }

    fn finish(mut self) -> (Option<i32>, Vec<String>, String) {
        drop(self.stdin.take());
        let status = self.child.wait().unwrap();
        while let Ok(l) = self.lines.recv_timeout(Duration::from_millis(200)) {
            self.all.push(l);
        }
        let mut err = String::new();
        std::io::Read::read_to_string(&mut self.child.stderr.take().unwrap(), &mut err).unwrap();
        (status.code(), self.all, err)
    }
}

// ---------- 协议 ----------

#[test]
fn legacy_handshake_then_tools_list() {
    let env = build("legacy");
    let mut s = Server::start(&env.db);
    s.handshake();
    let r = s.rpc(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#);
    let names: Vec<&str> = r["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["list_projects", "project_activity", "file_history", "read_session", "search"]);
    let (code, _, _) = s.finish();
    assert_eq!(code, Some(0));
}

#[test]
fn modern_tools_list_needs_no_handshake_and_ping_follows_a_notification() {
    let env = build("modern");
    let mut s = Server::start(&env.db);
    let r = s.rpc(&format!(r#"{{"jsonrpc":"2.0","id":"a","method":"tools/list","params":{{{MODERN_META}}}}}"#));
    assert_eq!(r["result"]["resultType"], json!("complete"));
    assert_eq!(r["result"]["tools"].as_array().unwrap().len(), 5);
    s.send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
    let p = s.rpc(r#"{"jsonrpc":"2.0","id":9,"method":"ping"}"#);
    assert_eq!(p["id"], json!(9), "通知之后紧跟 ping，响应不错位");
    assert!(p["result"].is_object());
}

#[test]
fn it_keeps_serving_after_bad_input_and_every_stdout_line_is_a_protocol_message() {
    let env = build("bad_input");
    let mut s = Server::start(&env.db);
    s.handshake();
    let e = s.rpc("这不是 JSON");
    assert_eq!(e["error"]["code"], json!(-32700));
    let e = s.rpc("[1,2]");
    assert_eq!(e["error"]["code"], json!(-32600));
    let unknown = s.rpc(r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"nope","arguments":{}}}"#);
    assert_eq!(unknown["error"]["code"], json!(-32602));
    let ok = s.rpc(r#"{"jsonrpc":"2.0","id":3,"method":"ping"}"#);
    assert_eq!(ok["id"], json!(3));
    let (code, lines, _) = s.finish();
    assert_eq!(code, Some(0));
    for l in &lines {
        let v: Value = serde_json::from_str(l).unwrap_or_else(|e| panic!("非协议输出 {l:?}: {e}"));
        assert_eq!(v["jsonrpc"], json!("2.0"), "{l}");
    }
}

#[test]
fn end_of_input_exits_zero_and_unknown_arguments_exit_two() {
    let env = build("exit_codes");
    let s = Server::start(&env.db);
    let (code, lines, err) = s.finish();
    assert_eq!(code, Some(0));
    assert!(lines.is_empty(), "没有请求就没有输出");
    assert!(!err.contains(env.db.to_str().unwrap()), "日志不含库的路径: {err}");
    for args in [&["--nope"][..], &["--db"][..], &["extra"][..], &["--db", "a", "--db", "b"][..]] {
        let s = spawn(args);
        let (code, lines, err) = s.finish();
        assert_eq!(code, Some(2), "{args:?}");
        assert!(lines.is_empty(), "标准输出只能有协议消息");
        assert!(err.contains("用法"), "{err}");
    }
}

// ---------- 总场景 ----------

#[test]
fn scenario_activity_and_file_history_for_an_authorized_project_and_a_refusal_for_the_other() {
    let env = build("scenario");
    let mut s = Server::start(&env.db);
    s.handshake();
    let projects = s.ok("list_projects", json!({}));
    assert_eq!(projects["projects"].as_array().unwrap().len(), 1);
    assert_eq!(projects["projects"][0]["project_path"], json!(X));

    let activity = s.ok("project_activity", json!({ "project": X, "limit": 20 }));
    let items = activity["items"].as_array().unwrap();
    assert!(items.len() >= 3);
    for i in items {
        for key in ["source", "session_id", "time", "source_path", "turn_index"] {
            assert!(!i[key].is_null(), "{key} 缺失: {i}");
        }
        assert_eq!(i["source"], json!("claude_code"));
    }
    let history = s.ok("file_history", json!({ "project": X, "file": "/work/x-proj/src/a.rs" }));
    let touches = history["touches"].as_array().unwrap();
    assert_eq!(touches.len(), 2, "默认只含没出错的写入：第一轮的 Edit、第三轮第一个 Write；读取和出错的写入不在内");
    for t in touches {
        assert_eq!(t["session_id"], json!("sx1"));
        assert!(t["time"].is_string() && t["source_path"].is_string());
    }
    let (denied, text) = s.call("project_activity", json!({ "project": Y }));
    assert!(denied && text.contains("授权"), "{text}");
    let (denied_file, _) = s.call("file_history", json!({ "project": Y, "file": "/work/y-proj/src/b.rs" }));
    assert!(denied_file);

    // 撤销 X：下一次调用立即生效，不用重启
    let mut conn = schema::open(&env.db).unwrap();
    set_project_access(&mut conn, X, false, 2).unwrap();
    drop(conn);
    let (revoked, _) = s.call("project_activity", json!({ "project": X }));
    assert!(revoked, "撤销后立即未授权");
    let (code, _, _) = s.finish();
    assert_eq!(code, Some(0));
}

#[test]
fn the_fake_secret_never_appears_in_any_tool_output() {
    let env = build("secret");
    // 前提：来源文件里确实有这个密钥
    let source = fs::read_to_string(env.root.join("x").join("sx1.jsonl")).unwrap();
    assert!(source.contains(FAKE_KEY));
    let mut s = Server::start(&env.db);
    s.handshake();
    let mut texts = Vec::new();
    texts.push(s.ok("list_projects", json!({})).to_string());
    texts.push(s.ok("project_activity", json!({ "project": X, "kinds": "both", "limit": 20 })).to_string());
    texts.push(s.ok("search", json!({ "query": "密钥是", "limit": 20 })).to_string());
    texts.push(s.ok("file_history", json!({ "project": X, "file": "/work/x-proj/src/a.rs", "modified_only": false, "include_failed": true })).to_string());
    let session = s.ok("read_session", json!({ "source": "claude_code", "session_id": "sx1" }));
    let session_text = session.to_string();
    assert!(session_text.contains("已遮蔽"), "密钥在入库时已被遮蔽: {session_text}");
    texts.push(session_text);
    for t in &texts {
        assert!(!t.contains(FAKE_KEY) && !t.contains("FAKEFAKEFAKE"), "出现了密钥: {t}");
    }
    let (_, lines, _) = s.finish();
    assert!(lines.iter().all(|l| !l.contains("FAKEFAKEFAKE")));
}

#[test]
fn a_long_session_is_read_page_by_page_and_a_repeated_id_needs_the_source_path() {
    let env = build("long");
    let mut s = Server::start(&env.db);
    s.handshake();
    let mut turns = Vec::new();
    let mut cursor: Option<String> = None;
    for round in 0.. {
        assert!(round < 40);
        let mut args = json!({ "source": "claude_code", "session_id": "sxlong", "limit": 20 });
        if let Some(c) = &cursor {
            args["cursor"] = json!(c);
        }
        let (is_error, text) = s.call("read_session", args);
        assert!(!is_error, "{text}");
        assert!(text.chars().count() <= 8000, "一页 {} 字符", text.chars().count());
        let v: Value = serde_json::from_str(&text).unwrap();
        turns.extend(v["turns"].as_array().unwrap().iter().map(|t| t["turn_index"].as_i64().unwrap()));
        match v["next_cursor"].as_str() {
            Some(c) => cursor = Some(c.to_string()),
            None => break,
        }
    }
    assert_eq!(turns, (0..12).collect::<Vec<i64>>());
    let (is_error, text) = s.call("read_session", json!({ "source": "claude_code", "session_id": "dup" }));
    assert!(is_error && text.contains("source_path"), "{text}");
}

// ---------- 库的状态 ----------

#[test]
fn a_missing_database_gives_a_clear_error_and_creates_nothing() {
    let dir = Dir::new("nodb");
    let db = dir.0.join("missing").join("trace.db");
    let mut s = Server::start(&db);
    s.handshake();
    let (is_error, text) = s.call("list_projects", json!({}));
    assert!(is_error && text.contains("库"), "{text}");
    let (code, _, err) = s.finish();
    assert_eq!(code, Some(0));
    assert!(!err.contains("missing"), "日志不含路径: {err}");
    assert!(!db.exists() && !db.parent().unwrap().exists(), "没有创建任何文件或目录");
}

#[test]
fn the_database_file_is_byte_for_byte_unchanged_after_many_calls() {
    let env = build("bytes");
    let before = fs::read(&env.db).unwrap();
    let modified_before = fs::metadata(&env.db).unwrap().modified().unwrap();
    let mut s = Server::start(&env.db);
    s.handshake();
    for _ in 0..3 {
        s.ok("list_projects", json!({}));
        s.ok("project_activity", json!({ "project": X, "kinds": "both" }));
        s.ok("search", json!({ "query": "长会话" }));
        s.ok("file_history", json!({ "project": X, "file": "/work/x-proj/src/a.rs" }));
        s.ok("read_session", json!({ "source": "claude_code", "session_id": "sx1" }));
    }
    s.finish();
    assert_eq!(fs::read(&env.db).unwrap(), before);
    assert_eq!(fs::metadata(&env.db).unwrap().modified().unwrap(), modified_before, "修改时间也不变");
}

#[test]
fn committed_rows_still_in_the_wal_are_visible_and_a_checkpointed_database_without_a_wal_file_reads_fine() {
    let env = build("wal");
    let wal = PathBuf::from(format!("{}-wal", env.db.display()));
    assert!(!wal.exists(), "应用没在运行、也没有未并回的 WAL");
    let mut s = Server::start(&env.db);
    s.handshake();
    s.ok("list_projects", json!({}));
    // 应用持有写连接：新授权提交后还留在 WAL 里
    let writer = rusqlite::Connection::open(&env.db).unwrap();
    writer.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    let mut conn = schema::open(&env.db).unwrap();
    conn.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    set_project_access(&mut conn, Y, true, 3).unwrap();
    assert!(wal.exists() && fs::metadata(&wal).unwrap().len() > 0, "改动在 WAL 里、还没并回主库");
    let projects = s.ok("list_projects", json!({}));
    assert_eq!(projects["projects"].as_array().unwrap().len(), 2, "WAL 里已提交的授权可见");
    drop(writer);
    drop(conn);
    s.finish();
}

#[test]
fn it_exits_quietly_when_the_client_stops_reading_stdout() {
    let env = build("closed_stdout");
    let mut child = Command::new(env!("CARGO_BIN_EXE_codetrail-mcp"))
        .args(["--db", env.db.to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    drop(child.stdout.take());
    let _ = writeln!(stdin, r#"{{"jsonrpc":"2.0","id":1,"method":"ping"}}"#);
    let _ = stdin.flush();
    let started = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        assert!(started.elapsed() < Duration::from_secs(10), "写失败后没有退出");
        std::thread::sleep(Duration::from_millis(50));
    };
    let mut err = String::new();
    std::io::Read::read_to_string(&mut child.stderr.take().unwrap(), &mut err).unwrap();
    assert!(status.code().is_some(), "正常退出而不是被信号杀掉");
    assert!(!err.contains("panicked") && !err.contains("内部错误"), "安静退出: {err}");
}

/// 每次调用用完就关连接：库文件在服务运行期间可以被改名（Windows 上有打开的句柄时改名会失败，
/// 这是应用“删除并重建库”换库时需要的；别的平台上这个断言总是成立，起不到检查作用）。
#[test]
fn the_database_file_can_be_replaced_between_calls() {
    let env = build("release");
    let mut s = Server::start(&env.db);
    s.handshake();
    s.ok("list_projects", json!({}));
    s.ok("read_session", json!({ "source": "claude_code", "session_id": "sx1" }));
    let moved = env.db.with_extension("moved");
    fs::rename(&env.db, &moved).expect("服务没有关掉连接，库文件被占用");
    fs::rename(&moved, &env.db).unwrap();
    let (is_error, _) = s.call("list_projects", json!({}));
    assert!(!is_error);
    s.finish();
}
