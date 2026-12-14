//! MCP 程序：只读的 stdio MCP 服务（N7）。逻辑在库的 `mcp` 模块里。

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(code_trail_lib::mcp::run(&args));
}
