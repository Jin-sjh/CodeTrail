//! 源码白名单（design D1）。
//!
//! 库里的 `store::grants`、`store::schema`、`store::ingest` 是 `pub`（桌面应用要用），编译器拦不住
//! MCP 代码去调用它们，所以用测试扫描 `src/mcp/` 和 `src/bin/` 的源码：
//! - `store::` 后面只允许 `access`、`DB_FILE_NAME`、`default_db_dir`、`StoreError`；`crate::`、`code_trail_lib::` 后面只允许 `store`、`mcp`；
//! - `rusqlite` 只允许出现 `Connection` 这个类型名；
//! - 不允许直接执行 SQL、直接打开库、`include!`、`#[path`、宏定义、文件和进程操作；
//! - 匹配前先把源码规整成一行（去整行注释、合并空白、去掉标点旁的空格），所以换行和多余空格躲不过。
//!
//! 这是第二道防线：第一道是 `search`、`list` 只对 `store` 内部可见（编译期强制）。

use std::path::Path;

const ALLOWED_STORE_ITEMS: [&str; 4] = ["access", "DB_FILE_NAME", "default_db_dir", "StoreError"];
/// `crate::` 和 `code_trail_lib::` 后面只允许这两个模块：`trace`、`security` 里没有 MCP 需要的东西。
const ALLOWED_ROOT_ITEMS: [&str; 2] = ["store", "mcp"];

/// 这些写法在 MCP 代码里一律不允许：直接执行 SQL、直接打开或备份库、把别的文件拼进来、读写文件、起进程、
/// 绕过扫描的写法（`#[path`、宏定义、别名）。按“规整后的源码”匹配，所以换行、多余空格都躲不过。
const FORBIDDEN_CALLS: [&str; 24] = [
    ".execute",
    ".prepare",
    ".pragma",
    ".query_row",
    ".query_and_then",
    ".transaction",
    ".unchecked_transaction",
    ".backup",
    ".load_extension",
    "open_with_flags",
    "Connection::open",
    "Connection as",
    "rusqlite as",
    "include!",
    "include_str!",
    "include_bytes!",
    "#[path",
    "macro_rules",
    "extern crate",
    "std::fs",
    "std::net",
    "std::os",
    "Command::new",
    "store as",
];

/// 把源码规整成便于匹配的一行：去掉整行注释，把连续的空白（含换行）合成一个空格，
/// 再去掉 `:` `{` `}` `(` `)` `,` `.` `[` `]` `#` `!` 旁边的空格。`use a::{\n store,\n grants\n};` 和 `store ::grants` 都因此变成标准形式。
fn normalize(source: &str) -> String {
    let mut joined = String::new();
    for line in source.lines() {
        let line = line.trim();
        if line.starts_with("//") {
            continue;
        }
        joined.push_str(line);
        joined.push(' ');
    }
    let tight = |c: char| matches!(c, ':' | '{' | '}' | '(' | ')' | ',' | '.' | '[' | ']' | '#' | '!');
    let chars: Vec<char> = joined.chars().collect();
    let mut out = String::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            let prev = out.chars().next_back();
            let next = chars.get(i).copied();
            let drop = prev.is_none_or(tight) || next.is_none_or(tight);
            if !drop {
                out.push(' ');
            }
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// 返回源码里违反白名单的写法，每条是一句说明；没有违规返回空。
pub(super) fn violations(source: &str) -> Vec<String> {
    let code = normalize(source);
    let mut found = Vec::new();
    for (prefix, allowed) in [("store::", &ALLOWED_STORE_ITEMS[..]), ("crate::", &ALLOWED_ROOT_ITEMS[..]), ("code_trail_lib::", &ALLOWED_ROOT_ITEMS[..])] {
        for item in path_items(&code, prefix) {
            if !allowed.contains(&item.as_str()) {
                found.push(format!("引用了不允许的 {prefix}{item}"));
            }
        }
    }
    for path in path_items(&code, "rusqlite::") {
        if path != "Connection" {
            found.push(format!("引用了不允许的 rusqlite::{path}"));
        }
    }
    for call in FORBIDDEN_CALLS {
        if code.contains(call) {
            found.push(format!("出现了不允许的 {call}"));
        }
    }
    found
}

/// 取出所有 `prefix` 后面的第一级名字；`prefix{a, b::c}` 取每一项（按括号深度切分），`prefix*` 记为 `*`。
fn path_items(code: &str, prefix: &str) -> Vec<String> {
    let mut items = Vec::new();
    let mut rest = code;
    while let Some(at) = rest.find(prefix) {
        // 前缀必须是一个完整的路径段，不能是 `mystore::` 之类的后半截
        let before_ok = rest[..at].chars().next_back().is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
        let after = &rest[at + prefix.len()..];
        if before_ok {
            if let Some(inner) = after.strip_prefix('{') {
                for part in split_top_level(inner) {
                    let name = first_ident(part.trim());
                    if !name.is_empty() {
                        items.push(name);
                    }
                }
            } else if after.starts_with('*') {
                items.push("*".to_string());
            } else {
                items.push(first_ident(after));
            }
        }
        rest = after;
    }
    items
}

/// 在配对的右括号之前，按最外层的逗号切开。
fn split_top_level(inner: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut from = 0;
    for (i, c) in inner.char_indices() {
        match c {
            '{' => depth += 1,
            '}' if depth == 0 => {
                parts.push(&inner[from..i]);
                return parts;
            }
            '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&inner[from..i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&inner[from..]);
    parts
}

fn first_ident(s: &str) -> String {
    s.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect()
}

fn scan_tree(dir: &Path, skip_guard: bool, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            // `tests/` 目录是只在测试里编译的夹具和测试（见 `mod.rs` 里的 `#[cfg(test)]`）：夹具要写库，
            // 所以不扫；生产代码一个文件都不能放进去（`test_directory_is_only_compiled_for_tests` 守住这一点）
            if skip_guard && path.file_name().is_some_and(|n| n == "tests") {
                continue;
            }
            scan_tree(&path, skip_guard, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            if skip_guard && path.file_name().is_some_and(|n| n == "guard.rs") {
                continue;
            }
            let source = std::fs::read_to_string(&path).unwrap();
            for v in violations(&source) {
                out.push(format!("{}：{}", path.display(), v));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flagged(src: &str) -> bool {
        !violations(src).is_empty()
    }

    #[test]
    fn forbidden_store_items_are_reported() {
        for src in [
            "use code_trail_lib::store::grants::set_project_access;",
            "use code_trail_lib::store::search::search;",
            "let c = store::schema::open(p)?;",
            "store::ingest::rebuild(p);",
            "use code_trail_lib::store::*;",
            "use code_trail_lib::store::{access, grants};",
            "use code_trail_lib::{store as s, trace};",
            "use crate::store::grants::Grant;",
        ] {
            assert!(flagged(src), "应被报出: {src}");
        }
    }

    #[test]
    fn allowed_store_items_pass() {
        for src in [
            "use code_trail_lib::store::access;",
            "use code_trail_lib::store::{access, DB_FILE_NAME, default_db_dir, StoreError};",
            "let dir = store::default_db_dir();",
            "let name = store::DB_FILE_NAME;",
            "fn f() -> Result<(), store::StoreError> { Ok(()) }",
            "let hits = access::search(&conn, q, &f, o, p)?;",
            "use code_trail_lib::store;",
            "// store::grants 只是注释里提到",
        ] {
            assert!(!flagged(src), "不应被报出: {src} => {:?}", violations(src));
        }
    }

    #[test]
    fn forbidden_sqlite_use_is_reported() {
        for src in [
            "conn.execute(\"DELETE FROM sessions\", [])?;",
            "conn.execute_batch(\"PRAGMA x\")?;",
            "let s = conn.prepare(\"SELECT 1\")?;",
            "conn.query_row(\"SELECT 1\", [], |r| r.get(0))?;",
            "let c = rusqlite::Connection::open(path)?;",
            "let c = Connection::open_with_flags(path, f)?;",
            "use rusqlite::params;",
            "include!(\"x.rs\");",
        ] {
            assert!(flagged(src), "应被报出: {src}");
        }
    }

    #[test]
    fn the_connection_type_name_is_allowed() {
        for src in ["use rusqlite::Connection;", "fn f(conn: &rusqlite::Connection) {}", "fn g(conn: &Connection) {}"] {
            assert!(!flagged(src), "不应被报出: {src} => {:?}", violations(src));
        }
    }

    /// 独立评审（阶段 5）用过的绕过写法：都能编译，都必须被报出。
    #[test]
    fn formatting_and_alias_tricks_are_reported() {
        for src in [
            "use code_trail_lib::store::{\n    access,\n    grants,\n};",
            "use code_trail_lib::store::{access,\n grants};",
            "let r = store ::grants::list_projects(&conn);",
            "use code_trail_lib::{\n    store\n    as s,\n};",
            "let s = conn.prepare_cached(\"SELECT 1\")?;",
            "conn.pragma_query_value(None, \"x\", |r| r.get(0))?;",
            "let tx = conn.unchecked_transaction()?;",
            "conn.execute (\"DELETE FROM sessions\", [])?;",
            "conn\n    .execute\n    (\"DELETE FROM sessions\", [])?;",
            "use rusqlite::Connection as C;",
            "use rusqlite::{\n    params,\n};",
            "use rusqlite as r;",
            "#[path = \"../store/grants.rs\"]\nmod g;",
            "macro_rules! m { () => {} }",
            "use code_trail_lib::trace::model::TraceSession;",
            "use crate::security::mask_text;",
            "use code_trail_lib::{store, security};",
            "let s = std::fs::read_to_string(p)?;",
            "let c = std::process::Command::new(\"x\");",
            "use crate::store::{access::{a, b}, grants};",
            "extern crate rusqlite;",
        ] {
            assert!(flagged(src), "应被报出: {src:?}");
        }
    }

    #[test]
    fn normalizing_does_not_flag_ordinary_code() {
        for src in [
            "use code_trail_lib::store::{\n    access,\n    DB_FILE_NAME,\n};",
            "use crate::store::access::{self, Capped, Page};",
            "use crate::store::StoreError;",
            "std::process::exit(code_trail_lib::mcp::run(&args));",
            "let conn = access::open_readonly(&self.db_path).map_err(store_error)?;",
            "use super::protocol::ToolHost;",
        ] {
            assert!(!flagged(src), "不应被报出: {src:?} => {:?}", violations(src));
        }
    }

    #[test]
    fn a_name_that_merely_ends_in_store_is_not_confused() {
        assert!(!flagged("let x = mystore::grants::f();"));
    }

    /// 真实的源码树：`src/mcp/`（不含本文件）和 `src/bin/`。
    #[test]
    fn mcp_sources_only_use_the_allowed_store_surface() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut found = Vec::new();
        scan_tree(&root.join("mcp"), true, &mut found);
        scan_tree(&root.join("bin"), true, &mut found);
        assert!(found.is_empty(), "MCP 源码违反白名单:\n{}", found.join("\n"));
    }

    /// `tests/` 目录不扫，但只能是 `#[cfg(test)]` 下的：声明它的那一行前面必须有 `#[cfg(test)]`。
    #[test]
    fn test_directory_is_only_compiled_for_tests() {
        let src = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/mcp/mod.rs")).unwrap();
        let lines: Vec<&str> = src.lines().map(str::trim).collect();
        let at = lines.iter().position(|l| *l == "mod tests;").expect("mod.rs 里要有 mod tests;");
        assert_eq!(lines[at - 1], "#[cfg(test)]");
    }

    #[test]
    fn the_scan_skips_a_tests_directory_but_not_other_directories() {
        let dir = std::env::temp_dir().join(format!("codetrail_guard_skip_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("tests")).unwrap();
        std::fs::create_dir_all(dir.join("other")).unwrap();
        let bad = "use code_trail_lib::store::grants::x;\n";
        std::fs::write(dir.join("tests").join("a.rs"), bad).unwrap();
        std::fs::write(dir.join("other").join("b.rs"), bad).unwrap();
        let mut found = Vec::new();
        scan_tree(&dir, true, &mut found);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("other"));
    }

    /// 扫描必须真的扫到文件：目录里有一个违规文件时要报出来。
    #[test]
    fn the_tree_scan_finds_violations_in_subdirectories() {
        let dir = std::env::temp_dir().join(format!("codetrail_guard_{}", std::process::id()));
        let sub = dir.join("deep").join("er");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("bad.rs"), "use code_trail_lib::store::grants::x;\n").unwrap();
        let mut found = Vec::new();
        scan_tree(&dir, true, &mut found);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(found.len(), 1, "{found:?}");
    }
}
