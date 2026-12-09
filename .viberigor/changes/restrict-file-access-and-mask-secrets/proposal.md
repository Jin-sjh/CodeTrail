# Proposal

## Why

`read_file_content`、`save_file_content`、`list_dir_contents`、`open_path` 接受前端传入的任意路径，没有范围限制；读取配置文件时其中的密钥会原样展示。应用读的是用户机器上 AI 工具的本地数据，这两点是最大的安全缺口。R4（多平台）、R5（适配层）、R5b（自定义 agent）都要在这些命令上继续改，先把路径边界和脱敏定下来。

## Classification

- **Type**: other（安全加固；改变 4 个已有命令的行为）
- **Level**: L3（C2：后端新增路径校验与脱敏模块，前端 Tools 页的读、改、存流程要跟着变；R3：改动已有的对外命令契约，涉及用户本地敏感数据）

## What Changes

1. **路径范围（后端）**：四个命令（读、写、列目录、打开）统一先做路径校验，通过才执行。
   - 允许的根目录：
     - 三个工具的数据目录：`~/.cursor`、`~/.codebuddy`、`~/.claude`；
     - 三个工具的应用数据目录：由系统数据目录（`dirs::data_dir()`）加上 `Cursor`、`CodeBuddy CN` 得到（macOS 为 `~/Library/Application Support/...`，Windows 为 `%APPDATA%\...`，Linux 为 `~/.local/share/...`；各平台的真实位置在 R4 核实）；
     - 本次运行中 `scan_project_data` 已扫描到的项目目录（后端在内存里登记，不落盘）；
     - 自定义 agent 的根目录：R5b 才有，本版只预留登记入口，不实现。
   - 校验方式：先展开 `~/`，再规范化（解析 `..` 和符号链接），规范化后的真实路径必须落在某个允许根目录之内；不存在的路径（新建文件）按其父目录校验。拒绝 `..` 穿越和指向范围外的符号链接。
   - 范围外返回明确的中文错误（如 `路径不在允许范围内: ...`），不返回空结果。
2. **写入确认**：写入只允许在上述范围内。前端点保存（按钮和 Ctrl/Cmd+S）前弹出二次确认，显示将要写入的文件路径，确认后才调用 `save_file_content`。
3. **密钥遮蔽**：读取文件时，后端默认把疑似密钥的值换成遮蔽值（保留键名，值显示为 `••••` 加末 4 位以内的提示，具体形式在设计里定）。
   - 识别方式：按键名（含 `key`、`token`、`secret`、`password`、`authorization`、`credential` 等）和值的形态（`sk-…`、`ghp_…`、`Bearer …`、长随机串）两类规则。
   - 用户可在界面里手动“显示密钥”，此时后端返回原文。
   - **遮蔽与编辑的冲突**：遮蔽后的内容如果被保存会把真实密钥覆盖成遮蔽值。因此遮蔽状态下界面不允许进入编辑；要编辑必须先“显示密钥”，保存时后端也拒绝包含遮蔽标记的内容（双重保护）。
4. **测试**：后端用临时目录和 fixture 覆盖路径校验（范围内、范围外、`..`、越界符号链接、新建文件）和脱敏（各种键名与值形态、不误伤普通文本）；前端测试覆盖保存二次确认和遮蔽下禁止编辑。
5. 不包含：多平台的数据目录核实与 `open_path` 的跨平台实现（R4）；自定义 agent 的根目录登记与声明（R5b）；日志与对话数据（活动日志、Cursor 对话详情）的脱敏（这些命令不接受路径，本版不动，见下）。

## Existing Behavior To Preserve

- 合法场景不变：在工具页展开三个工具，浏览全局配置目录、应用数据目录、已扫描项目目录，打开、编辑、保存文件，用系统文件管理器打开目录。
- 文件大于 10 MB 的拒绝读取，错误文案不变。
- `list_dir_contents` 对**范围内但不存在**的目录仍返回空列表（已有测试 `list_dir_contents_returns_empty_for_missing_path` 依赖）。
- 其余命令（`get_tools_status`、`get_stats`、`get_activity_logs`、`scan_project_data`、`get_cursor_conversation_detail` 等）的返回结构不变；它们读的是固定位置，不接受路径。
- 现有 24 个 Rust 测试和 14 个前端测试保持通过；`open_path` 目前调用 macOS 的 `open`，本版保持，不处理跨平台。

## Acceptance Criteria

1. 对范围外路径（如 `/etc/hosts`、用户主目录下的其他文件）调用读、写、列目录、打开，均返回明确错误，测试覆盖四个命令。
2. 含 `..` 的路径（如 `~/.cursor/../.ssh/id_rsa`）被拒绝；指向范围外的符号链接被拒绝（Windows 上无权限创建符号链接时该用例跳过并说明）。
3. 范围内路径（三个工具的数据目录、已登记的项目目录）读、写、列目录保持可用；对范围内新文件可写。
4. 含密钥的 fixture（JSON、TOML、`.env` 风格各一份）默认读到的是遮蔽值，键名保留；“显示密钥”后读到原文；普通文本、普通数字、短字符串不被误遮蔽（测试覆盖）。
5. 保存内容含遮蔽标记时后端拒绝并提示；遮蔽状态下界面不能进入编辑（测试覆盖）。
6. 前端点保存或按 Ctrl/Cmd+S 时先出现二次确认，取消则不调用 `save_file_content`；确认才调用（测试覆盖，替换 I-001 回归测试里直接保存的假设）。
7. `cargo check`、`cargo test`、`npm run lint`、`npm test`、`npm run build`、`npm audit` 通过；CI 在三个平台通过（需推送并开 PR，由你同意后进行）。
8. 项目规则、后端目录规则、基线中关于“任意路径”的描述更新，`manifest verify` 全部 ok。

## Capabilities

### New Capabilities
- `file-access-scope`：文件读写与打开的路径允许范围与校验。
- `secret-masking`：配置内容中疑似密钥的识别与默认遮蔽、手动显示、禁止保存遮蔽值。

### Modified Capabilities
无（现有行为尚无正式规格，按现状补记进上面两个新能力）。

## Source

- **Document**: `source/optimization-requirements-v1.md`（R3）
- **Date or version**: 2026-12-08，提交 `48f4146`
- **Added by clarification**: 你已决定允许范围为“工具数据目录 + 已扫描项目 + 自定义 agent 根目录”，其余一律拒绝，写入需二次确认；写入类功能（切换 provider）不在本版。本提案补充的假设（待你确认）：
  1. 已扫描项目目录由后端在内存登记，应用重启后需重新扫描才能访问；
  2. 应用数据目录用系统数据目录加工具名得到，各平台的真实路径由 R4 核实；
  3. 遮蔽默认开启、可手动显示；编辑必须先显示，保存时后端再校验一次；
  4. 活动日志与 Cursor 对话详情里的密钥本版不遮蔽，登记为后续事项；
  5. 范围外路径一律报错，不做“静默返回空”。

## Impact

- 后端：`src-tauri/src/main.rs`（四个命令与新增校验、脱敏函数，可能拆出模块），新增 Rust 测试。
- 前端：`src/pages/Tools.tsx`（保存确认、遮蔽状态、显示密钥按钮、范围外错误提示）、`src/pages/Tools.test.tsx`（更新并新增）、可能涉及 `src/types.ts`。
- 命令契约：`read_file_content` 新增显示密钥相关入参或返回字段（设计阶段定，需兼容）；`save_file_content` 新增拒绝条件。
- 文档：`.viberigor/rules/project.md` 与 `scopes/tauri-backend.md` 的安全描述、`baseline.md`。
- 不新增依赖（脱敏用已有的标准库和 `regex` 是否需要在设计里确认；若需新增依赖会先问你）。
