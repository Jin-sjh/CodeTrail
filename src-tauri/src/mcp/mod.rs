//! MCP 程序（N7）：只读的 stdio MCP 服务，工具只经 `store::access` 读本地库。
//! 设计见 `.viberigor/changes/add-mcp-server/design.md`。

pub mod format;
pub mod protocol;

// 源码白名单：MCP 的源码不得引用管理授权的模块或不带授权的查询（design D1）
#[cfg(test)]
mod guard;
