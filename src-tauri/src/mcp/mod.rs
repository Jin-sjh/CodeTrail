//! MCP 程序（N7）：只读的 stdio MCP 服务，工具只经 `store::access` 读本地库。
//! 设计见 `.viberigor/changes/add-mcp-server/design.md`。

pub mod format;
pub mod protocol;
pub mod tools;

use std::io::{self, Write};
use std::path::PathBuf;

use crate::store::{default_db_dir, DB_FILE_NAME};

const USAGE: &str = "用法：codetrail-mcp [--db <库文件路径>]";

/// 解析命令行：`Ok(Some(路径))` 是 `--db`，`Ok(None)` 是用默认位置，不认识的参数给用法。
pub fn parse_args(args: &[String]) -> Result<Option<PathBuf>, String> {
    let mut db = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--db" if db.is_none() => match it.next() {
                Some(path) if !path.is_empty() => db = Some(PathBuf::from(path)),
                _ => return Err(USAGE.to_string()),
            },
            _ => return Err(USAGE.to_string()),
        }
    }
    Ok(db)
}

/// 程序入口：返回退出码。读到输入结尾 0；参数不认识 2；没有默认数据目录 2；往标准输出写失败安静地 1。
/// 标准输出只写协议消息；日志只写标准错误，只含版本号和启动，不含库的路径和库里的内容。
pub fn run(args: &[String]) -> i32 {
    let db_path = match parse_args(args) {
        Ok(Some(path)) => path,
        Ok(None) => match default_db_dir() {
            Some(dir) => dir.join(DB_FILE_NAME),
            None => {
                let _ = writeln!(io::stderr(), "codetrail-mcp: 找不到默认的数据目录，请用 --db 指定库文件");
                return 2;
            }
        },
        Err(usage) => {
            let _ = writeln!(io::stderr(), "{usage}");
            return 2;
        }
    };
    protocol::install_panic_hook();
    let _ = writeln!(io::stderr(), "codetrail-mcp {} 已启动", env!("CARGO_PKG_VERSION"));
    let tools = tools::Tools::new(db_path);
    let stdin = io::stdin();
    let mut stdout = io::stdout().lock();
    match protocol::serve(stdin.lock(), &mut stdout, &tools) {
        Ok(()) => 0,
        Err(_) => 1,
    }
}

// 源码白名单：MCP 的源码不得引用管理授权的模块或不带授权的查询（design D1）
#[cfg(test)]
mod guard;

// 测试和夹具：要写库，不在白名单扫描范围内，只在测试里编译
#[cfg(test)]
mod tests;
