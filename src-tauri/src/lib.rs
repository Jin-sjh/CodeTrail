// 库：桌面应用（main.rs）和 MCP 程序（bin/codetrail-mcp.rs）共用的代码（N7）。
// 原先这些模块都在 main.rs 里；lib.rs 曾只是满足 cdylib 的占位。

// 路径范围校验与密钥遮蔽
pub mod security;
// 统一 Trace 模型与 Claude Code 会话解析（N1、N3）
pub mod trace;
// 本地 Trace 库（N2）
pub mod store;
// MCP 程序的协议与工具（N7）
pub mod mcp;
