//! panic 钩子只写固定文案、不带 panic 内容：钩子是进程全局的，所以放在单独的测试进程里，
//! 并用测试程序自己再启动一次（带环境变量）作为子进程，读它的标准错误。

use std::process::Command;

use code_trail_lib::mcp::protocol::{install_panic_hook, serve, ToolHost};
use serde_json::{json, Map, Value};

const SECRET: &str = "sk-FAKEFAKEFAKEFAKEFAKE-panic-payload";
const CHILD_ENV: &str = "CODETRAIL_PANIC_CHILD";

struct Panics;

impl ToolHost for Panics {
    fn tools(&self) -> Vec<Value> {
        vec![json!({ "name": "boom" })]
    }

    fn call(&self, _name: &str, _args: &Map<String, Value>) -> Option<(String, bool)> {
        panic!("内部细节 {SECRET}");
    }
}

/// 子进程里才真正跑：装钩子、收到一次工具调用、工具 panic。
#[test]
fn child_serves_one_panicking_call() {
    if std::env::var(CHILD_ENV).is_err() {
        return;
    }
    install_panic_hook();
    let input = br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"boom","arguments":{}}}
"#;
    let mut out = Vec::new();
    serve(&input[..], &mut out, &Panics).unwrap();
    // 响应写到标准错误之外的地方；这里把它也打到标准输出让父进程检查
    println!("RESPONSE {}", String::from_utf8(out).unwrap());
}

#[test]
fn the_panic_hook_writes_only_a_fixed_message() {
    let exe = std::env::current_exe().unwrap();
    let output = Command::new(exe)
        .args(["child_serves_one_panicking_call", "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD_ENV, "1")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "子进程失败: {stderr}");
    assert!(stdout.contains("RESPONSE"), "子进程没有跑到工具调用: {stdout}");
    assert!(stderr.contains("内部错误"), "钩子应当写固定文案: {stderr}");
    for text in [&stderr, &stdout] {
        assert!(!text.contains(SECRET) && !text.contains("内部细节"), "panic 内容泄露: {text}");
    }
    assert!(stdout.contains(r#""isError":true"#), "工具 panic 变成出错结果: {stdout}");
}
