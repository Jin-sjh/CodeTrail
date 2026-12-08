# Tauri 后端目录规则（`src-tauri/**`）

适用路径：`src-tauri/**`。全局规则见 [project.md](../project.md)。

依据：`src-tauri/src/main.rs`、`src-tauri/Cargo.toml`、`src-tauri/tauri.conf.json`。

## 命令与契约

- 对前端暴露的接口是 `#[tauri::command]` 函数，全部在 `main.rs` 的 `tauri::generate_handler![...]` 里注册。新增命令必须同时注册，漏注册前端调用会在运行时失败。
- 命令返回 `Result<T, String>`，错误信息是面向用户的中文文案（如 `无法读取文件内容: ...`），与现有命令一致。
- 返回给前端的结构体派生 `Serialize, Deserialize`，字段用 `snake_case`，并与前端 `src/types.ts` 的同名类型逐字段对应。改字段时两边在同一个任务里改完，同时读 [前端规则](frontend.md)。
- 接受路径的命令沿用现有的 `~/` 展开写法（`dirs::home_dir()`）。

## 平台与构建

- `open_path` 调用系统的 `open` 命令，这是 macOS 的行为；`tauri.conf.json` 的打包目标只有 `dmg`。改动平台相关行为前先问用户目标平台。
- `src-tauri/src/main.rs.bak` 是被跟踪的历史遗留文件，不修改、不删除，也不要把它当作代码依据。
- `src-tauri/target/`、`src-tauri/gen/` 是构建产物，已被 `.gitignore` 忽略。

## 安全

文件系统相关命令的路径范围约束见 [全局规则的安全一节](../project.md)：新增或修改前先在设计里写明可访问范围。

## 验证

改动后运行 `cargo check --manifest-path src-tauri/Cargo.toml`；涉及命令契约时再用 `npm run tauri dev` 从前端实际触发。后端有 24 个 Rust 测试（`main.rs` 的 `mod tests` 与 `mod feature_tests`），改动后也运行 `cargo test --manifest-path src-tauri/Cargo.toml`；新增测试只用临时目录，不读取用户真实数据。
