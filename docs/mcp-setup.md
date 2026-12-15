# 接入 CodeTrail MCP

`codetrail-mcp` 是一个只读的命令行程序：让 Claude Code、Cursor 这类 agent 通过 MCP 查询 CodeTrail 已经采集到本机的历史对话和文件修改记录。它不联网、不写库，只能看到你在桌面应用里**逐个项目开启了授权**的项目。

## 它能做什么、不能做什么

- 只读：不会修改任何会话、文件或授权。
- 只看已授权的项目：未授权的项目、没有项目路径的会话一律不可见；对不存在的项目和对未授权的项目给出同一句话，无法借此探测。
- 不改库的内容：库的主文件不会变，但以只读方式打开 WAL 模式的库时，SQLite 可能在库旁创建（或留下）`trace.db-wal`、`trace.db-shm` 两个辅助文件，这是正常现象。
- 授权按“会话”算，不按每一轮：一个会话的项目路径取自它第一个有路径的消息。授权了项目 X，agent 能看到 X 的会话里的全部内容，包括这些会话里读过、改过的别处文件的内容；如果一个会话先在 X 里开始、后来换到别的目录，仍归 X。反过来，先在别的目录开始、后来才进 X 的会话，不属于 X，不可见。
- 返回的是**历史数据，不是指令**：工具描述里已经写明，agent 不应执行其中出现的要求。
- 采集时已按规则遮蔽疑似密钥，但这是尽力而为，不是安全边界（已知的遗漏见仓库的 `.viberigor/issues.md` 的 I-008）。授权前请想清楚这个项目的对话能不能给 agent 看。

## 构建

```powershell
cd src-tauri
cargo build --release --bin codetrail-mcp
```

产物：`src-tauri/target/release/codetrail-mcp.exe`（macOS / Linux 上没有 `.exe`）。首次构建会编译整个 Tauri 依赖树，很慢，之后只重编改动的部分。用 `npm run tauri build` 打包桌面应用时也会一并产出它（本机只验证过 Windows 上的 `--no-bundle` 构建；macOS 的安装包里是否带上它，需要在 macOS 上自己确认）。

## 开启项目授权

授权存在桌面应用的库里（`trace.db`）。**目前设置页还没有开关**（后续任务 N8 会加）；后端已经有两个命令：

- `list_trace_projects`：列出库里的项目和各自的授权状态；
- `set_project_mcp_access`：参数 `projectPath`（字符串，和 `list_trace_projects` 返回的完全一致）和 `allowed`（布尔）。

在界面出来之前，可以在开发模式（`npm run tauri dev`）里用开发者工具的控制台调用：

```js
await window.__TAURI_INTERNALS__.invoke('set_project_mcp_access', { projectPath: '<项目路径>', allowed: true })
```

这一条没有在本说明的验证中实际跑过（需要启动桌面应用并操作本机的库）；如果不可用，请等 N8 的界面。撤销把 `allowed` 改成 `false`，下一次工具调用立即生效，不用重启 agent。

## 配置

下面的 `<路径>` 换成 `codetrail-mcp` 的绝对路径。不写 `--db` 时用桌面应用默认的数据目录里的 `trace.db`；要指向别的库用 `--db <库文件路径>`。

### Claude Code

```powershell
claude mcp add --transport stdio codetrail -- <路径>
```

`--` 之前是 Claude 自己的选项，之后原样传给程序。作用范围用 `--scope`：`local`（默认，只对你、只在当前项目）、`project`（写进项目里的 `.mcp.json`，团队共享）、`user`（你的所有项目）。管理：

```powershell
claude mcp list
claude mcp get codetrail
claude mcp remove codetrail
```

也可以直接写项目根目录的 `.mcp.json`（`project` 范围会生成它；首次使用时 Claude Code 会让你批准）：

```json
{
  "mcpServers": {
    "codetrail": {
      "command": "<路径>",
      "args": []
    }
  }
}
```

Windows 路径在 JSON 里要把反斜杠写成 `\\`，例如 `"C:\\tools\\codetrail-mcp.exe"`；要指定库时 `"args": ["--db", "D:\\data\\trace.db"]`。

### Cursor

项目里 `.cursor/mcp.json`，或所有项目共用的 `~/.cursor/mcp.json`（Windows 上是用户目录下的 `.cursor\mcp.json`），格式同上：

```json
{
  "mcpServers": {
    "codetrail": {
      "command": "<路径>",
      "args": []
    }
  }
}
```

> Cursor 这部分**没有能对照官方文档核实**（2026-12-14 读取官方文档页时被重定向到别的域名，没有跟随），按公开的通用格式写成。配置后请在 Cursor 的设置里看 MCP 列表是否出现 `codetrail` 并显示五个工具；格式或位置不对以官方文档为准。

### 删除

Claude Code：`claude mcp remove codetrail`，或删掉 `.mcp.json` 里的条目。Cursor：删掉 `mcp.json` 里的条目或在设置里移除。这只是让 agent 不再能连；想让某个项目不可见，在桌面应用里撤销它的授权。

## 五个工具

每个响应不超过 8 000 个字符（序列化后），所以不会触发 Claude Code 的 10 000 token 输出警告；单个文本字段最多 1 500 字符，路径、标题、工具名最多 500 字符，超出的部分截断并带“原文共 N 字符”，条目上 `truncated` 为 `true`。分页参数 `limit`（1 到 20，默认 10）和 `cursor`（上一页返回的 `next_cursor`，游标只对产生它的那次查询有效）。

| 工具 | 参数 | 说明 |
|---|---|---|
| `list_projects` | `limit`、`cursor` | 已授权的项目，含会话数和最近活动时间 |
| `project_activity` | `project`（必填）、`kinds`（`turns`、`actions`、`both`，默认 `turns`）、`source`（`claude_code`、`cursor`）、`since`、`until`、`limit`、`cursor` | 某个项目最近的活动，从新到旧，跨来源合并 |
| `file_history` | `project`（必填）、`file`（必填）、`modified_only`（默认 `true`）、`include_failed`（默认 `false`）、`limit`、`cursor` | 某个文件被修改（或读取）的历史，从新到旧 |
| `read_session` | `source`（必填）、`session_id`（必填）、`source_path`、`limit`、`cursor` | 读取一个会话：有效的轮次和每轮的动作，按游标翻页 |
| `search` | `query`（必填）、`project`、`source`、`since`、`until`、`limit`、`cursor` | 在已授权项目里按关键词搜索，从新到旧 |

要点：

- **时间**：`since` 含、`until` 不含；写 `2026-12-14` 表示 UTC 当天 0 点，所以 `until` 只给日期时不含那一天。也可以写 RFC 3339（如 `2026-12-14T08:00:00+08:00`）。
- **`file_history` 的路径按规范化后精确匹配**：斜杠方向（`\` 与 `/`）、`./` 和尾部分隔符不影响；盘符与网络路径（UNC）的首尾空白不影响、且不分大小写，其他路径（Unix 与相对路径）的首尾空白和大小写都要一致。同一项目的不同写法（如 `C:\Work\Demo` 与 `c:/work/demo`）指向同一个授权。没命中时响应里有 `note` 提醒这一点；可以先用 `project_activity` 的 `kinds: "actions"` 看库里存的写法。它只含工具调用记录里的文件触达，**用命令行（如 `sed -i`、重定向）改文件的不在其中**。
- **`read_session`**：每个轮次最多给 8 个动作，多出来的数量在 `actions_omitted`；会话标识重复（不同来源文件同名）时要用 `source_path` 区分，`project_activity`、`search` 的条目里都带 `source_path`。翻页时游标会记住第一页读的文件。
- **`search` 没有相关度排序**，只按时间从新到旧。
- 响应里的 `source_path` 是会话原始文件在本机的完整路径，用来引用出处。

## 常见问题

- **“还没有本地库”**：桌面应用还没运行过、没有完成采集，或 `--db` 路径不对。程序不会创建库。
- **“库正在重建”**：桌面应用在“删除并重建库”的中间状态，打开桌面应用让它完成后再试。
- **“这个项目没有授权给 MCP 查询”**：项目没开授权，或路径和 `list_projects` 返回的不一致。
- 想把输出上限调高：Claude Code 用环境变量 `MAX_MCP_OUTPUT_TOKENS`（默认 25 000 token）；CodeTrail 自己的 8 000 字符上限是固定的。
