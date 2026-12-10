# Design

## Context

- 后端全部在 `src-tauri/src/main.rs`（约 1800 行）。四个接受路径的命令是 `open_path`（446）、`read_file_content`（462）、`save_file_content`（487）、`list_dir_contents`（500），各自重复同一段 `~/` 展开，没有任何范围检查。其余命令（`get_tools_status`、`get_stats`、`get_activity_logs`、`scan_project_data`、`get_cursor_conversation_detail`）读固定位置，不接受路径；`conversation_id` 只用于参数化 SQL，不拼路径。
- 前端是这四个命令的唯一调用方：`Tools.tsx` 的 `handleOpenPath`（265）、`list_dir_contents`（272）、`handleViewFile`（293，读）、`handleSaveFile`（307，写）。路径来源有两类：硬编码的数据目录（`~/.cursor/`、`~/Library/Application Support/Cursor/`、`~/.codebuddy/`、`~/Library/Application Support/CodeBuddy CN/`、`~/.claude/`）和 `scan_project_data` 返回的项目路径，以及在其下逐级浏览得到的子路径。
- `scan_project_data` 扫描 `~/coding`、`~/Desktop`、`~/Documents`、`~/Projects`、`~/WorkBuddy`、`~/Downloads` 下一到两层目录，返回含工具标记文件的项目。
- 现有测试直接调用命令函数并传入临时目录（`read_file_content_reports_missing_file`、`list_dir_contents_*`），加范围检查后这些测试要迁移。
- 前端测试 `Tools.test.tsx` 的 `read_file_content` 桩返回字符串，保存测试假设点击后直接写入（I-001 回归）；契约和保存流程变化后要同步修改。
- `archive/` 里的 `knowledge.md`（R7）无直接相关经验，只引用其中两条：改了依赖就跑 `npm audit`（本任务不新增依赖，所以不触发）；提交用具体路径。
- 项目规则要求：修改文件系统命令前先在设计里写明可访问范围，不在没有用户确认的情况下扩大它（`project.md`“安全与授权”）。

## Goals / Non-Goals

**Goals:**
- 四个命令只能访问允许范围内的路径，`..` 和越界符号链接被拒绝。
- 保存前有二次确认；遮蔽值不会被写回磁盘。
- 配置类文件里的疑似密钥默认遮蔽，可手动显示。
- 合法的浏览、编辑、保存流程保持可用。

**Non-Goals:**
- 不做跨平台的 `open_path` 与各平台数据目录核实（R4）。
- 不实现自定义 agent 根目录（R5b），只让范围检查接受“额外根目录”这一输入。
- 不遮蔽活动日志与 Cursor 对话详情里的内容；不做“按密钥内容去重”之类的深度检测。
- 不新增依赖；不引入权限弹窗插件。

## Impact Analysis

**直接修改点**
- 新增 `src-tauri/src/security.rs`：路径范围校验与密钥遮蔽，全部是不依赖 Tauri 的纯函数，便于测试。`main.rs` 加 `mod security;`，四个命令改为调用它。
- `main.rs`：新增 `AccessScope`（`Mutex<Vec<PathBuf>>`，存本次运行已登记的项目根目录），用 `.manage(...)` 注册；`scan_project_data` 返回前登记所有项目路径；四个命令签名增加 `State`，`read_file_content` 增加 `reveal` 入参并改返回类型。
- 前端：`Tools.tsx`（保存二次确认、遮蔽提示条与“显示密钥”按钮、遮蔽状态下禁用“编辑”）、`types.ts`（新增 `FileContent`）、`Tools.test.tsx`。

**上下游与接口影响（公共契约，逐项见“决策”）**
- `read_file_content(path, reveal?)` 返回由 `string` 改为 `{ content: string, masked_count: number }`。唯一调用方是 `Tools.tsx`，同一任务里改完。
- `save_file_content` 新增两个拒绝条件（范围外；内容含遮蔽标记），其余不变。
- `list_dir_contents`、`open_path` 对范围外路径由“照常执行”变为返回错误；范围内行为不变。

**存量数据与状态影响**
- 不改磁盘数据、不加持久化。项目根目录登记只在内存，重启后丢失，需重新扫描。

## Decisions

1. **路径校验：先规范化再比较根目录。**
   流程：展开 `~/`（同时接受 `~\`）→ 解析为绝对路径 → `resolve`：从路径开始向上找到最深的已存在祖先，对它做 `std::fs::canonicalize`（解析符号链接与 `..`，并统一 Windows 的 `\\?\` 前缀；只对已存在的部分规范大小写，未存在部分按原样比较，所以大小写写错只会被误拒、不会被误放），再把剩余的未存在部分接回去；剩余部分若含 `..` 或根/盘符组件则拒绝 → 对每个允许根目录做同样的 `resolve` → 用 `Path::starts_with`（按组件比较，`/a/cursor-evil` 不会匹配 `/a/cursor`）判断。
   这样：存在的路径经符号链接解析后必须落在根内；新建文件按父目录校验；根目录本身不存在（如未安装的工具）时，其下的不存在路径仍视为范围内，`list_dir_contents` 继续返回空列表。
   备选：只做字符串前缀检查，会被 `..` 和符号链接绕过，否决。检查与使用之间存在竞态（TOCTOU），本地单用户桌面应用接受此风险并写入风险一节。

2. **允许根目录。**
   固定根：`~/.cursor`、`~/.codebuddy`、`~/.claude`；应用数据根：`dirs::data_dir()` 加 `Cursor` 与 `CodeBuddy CN`；动态根：`AccessScope` 里登记的项目目录。核心函数签名是 `resolve_in_scope(path, roots: &[PathBuf]) -> Result<PathBuf, String>`，命令层负责拼出 `roots`，测试直接传临时目录，不依赖用户的真实 HOME。R5b 只需往 `AccessScope` 里再登记根目录。
   说明：登记一个项目目录意味着该项目整棵树可读可写（包括项目里的 `.env`），由遮蔽和写入确认来降低风险。

3. **登记时机。** `scan_project_data` 在返回结果前登记每个 `project_path`（规范化后去重）。阶段 5 审查后补充：只登记解析后（跟随链接）仍在扫描目录之内的项目；HOME、HOME 的上级目录和文件系统根目录一律不登记，防止扫描目录里一个指向 HOME 的链接让整个 HOME 进入范围。前端总是先扫描、再浏览项目文件，所以现有流程不受影响。

4. **错误文案。** 范围外：`路径不在允许范围内: <原路径>`；包含 `..` 的未存在路径：`路径不合法: <原路径>`。不暴露规范化后的真实路径，避免泄露符号链接目标。

5. **密钥遮蔽（`security::mask_secrets(content, path) -> (String, usize)`）。** 手写逐行扫描，不引入 `regex` 依赖（它只是传递依赖，直接用要新增依赖，需你同意，且本需求的规则不需要）。两类规则：
   - **键名规则**，只对配置类文件启用（扩展名 `json`、`jsonc`、`toml`、`yaml`、`yml`、`ini`、`conf`、`cfg`、`properties`、`env`，以及以 `.env` 开头的文件名）。在行内识别 `键 : 值`、`键 = 值`、`"键": "值"`，把键名按非字母数字和驼峰边界切成片段，**最后一个片段**属于敏感词集合才遮蔽值：`key`（键名至少两个片段才算，单独的 `key` 不算，避免误伤快捷键配置 `"key": "ctrl+s"`；阶段 4 任务 2.1 时补充）、`token`、`secret`、`password`、`passwd`、`passphrase`、`credential`、`credentials`、`authorization`、`apikey`，如 `api_key`、`OPENAI_API_KEY`、`accessToken`。只看最后一个片段是为了不误伤 `tokenCount`、`keybindings`、`max_tokens`。值为布尔、`null`、空串时不遮蔽；数字值遮蔽。
   - **形态规则**，对所有文件启用：`sk-`（≥20 字符）、`ghp_`/`gho_`/`ghu_`/`ghs_`/`github_pat_`、`xoxb-`/`xoxp-`/`xoxa-`、`AKIA` 加 16 位大写字母数字、`AIza` 加 35 位、`Bearer ` 后跟 ≥16 字符的令牌、三段式 JWT（`eyJ…`.`…`.`…`）；以及 `-----BEGIN … PRIVATE KEY-----` 到 `-----END … PRIVATE KEY-----` 之间的整块。
   - 遮蔽后的值统一替换为固定标记 `•••[已遮蔽]•••`，**不保留末几位**（避免泄露）；保留键名与引号，使文件仍能读懂。返回被遮蔽的处数。
   - 取舍：键名规则只看配置类文件，避免把代码里的 `const apiKey = process.env.X` 遮蔽掉；代价是非配置文件里的 `password: xxx` 只靠形态规则兜底。这是“尽力而为”的防护，不是安全边界，界面文案不承诺“已脱敏”。

6. **遮蔽与编辑的冲突处理（双重保护）。**
   - 前端：`masked_count > 0` 且未显示密钥时，“编辑”按钮禁用并提示“内容含已遮蔽的密钥，先点‘显示密钥’才能编辑”。
   - 后端：`save_file_content` 发现内容含遮蔽标记就拒绝，错误文案 `内容包含已遮蔽的占位符，无法保存。请先显示密钥再编辑。`。代价：文件本来就含该标记字符串时保存不了，概率极低，接受。
   - 显示密钥：前端再调用 `read_file_content(path, reveal: true)` 重新读取原文；已有未保存修改时（只有编辑模式才有）该按钮不可用，所以不会丢修改。

7. **`read_file_content` 的契约变更。** 返回改为 `FileContent { content, masked_count }`，入参新增可选 `reveal: bool`（缺省 false）。备选：保留返回 `String`，另加新命令读遮蔽内容，旧命令仍返回原文——这会让“不安全的旧入口”继续存在，否决。唯一调用方在同一任务里改，不留兼容层。10 MB 上限与错误文案不变，且在遮蔽之前判断。

8. **写入二次确认放在前端的应用内弹层，不用 `window.confirm`。** 理由：`confirm` 在 Tauri 各平台 WebView 的表现不一致且难测试；应用内弹层可以显示完整路径、可被测试点击。弹层显示“将写入：<路径>”，按钮“确认保存”“取消”；保存按钮和 Ctrl/Cmd+S 走同一个入口 `requestSave`，确认后才调用 `handleSaveFile`。后端不再另设确认（后端无法弹窗，写入范围由后端检查，确认是前端 UX）。

9. **`open_path`。** 校验通过后把**规范化后的路径**传给系统命令，避免以 `-` 开头的路径被当成参数；仍调用 `open`（macOS 行为不变，跨平台在 R4）。

10. **测试迁移。** 命令函数拆成“核心函数 + 薄命令封装”：`read_file_core(path, roots, reveal)`、`save_file_core(...)`、`list_dir_core(...)`。现有两处直接调用命令的测试改为调用核心函数并传入临时根目录，断言内容不变（行为保留的证据）。

## Compatibility

- 对前端：`read_file_content` 的返回结构变化，前后端在同一个提交系列里改完，发布时一起交付；没有对外发布的第三方调用方。
- 对用户数据：无迁移。旧行为（任意路径可读写）被收紧，是需求本身。
- 迁移顺序（见检查点）：先加新模块并测试，再接入命令，最后改前端；前端接入前后端的新契约不单独发布。

## Regression Scope

- 后端：全部 24 个现有测试，其中 `read_file_content_reports_missing_file`、`list_dir_contents_*` 迁移后仍通过；新增的路径与遮蔽测试。
- 前端：`Tools.test.tsx`（更新后 3 个加新增）、`Dashboard.test.tsx`、`App.test.tsx`。
- 命令行：`cargo check`、`cargo test`、`npm run lint`、`npm test`、`npm run build`、`npm audit`。
- 手动：`npm run tauri dev` 里展开工具、打开配置文件看到遮蔽、显示密钥、编辑保存、取消保存、尝试范围外路径。**自动测试不替代这一条**，上一轮 I-001 也没有做真实窗口验证，本次若无法在桌面里运行，会在验证记录里写“未验证”。

## Rollback

- 全部提交在同一分支上，`git revert` 即可回到旧行为；无数据迁移，回退后文件读写恢复为不受限，遮蔽消失。

## Risks / Trade-offs

- **竞态（TOCTOU）**：校验后到使用前，路径可能被换成符号链接。本地单用户应用接受。
- **项目目录整树可写**：登记项目后其下所有文件（含 `.env`）可被读写。靠遮蔽和写入确认缓解，不是隔离。
- **遮蔽是尽力而为**：形态与键名规则会漏掉非常规格式的密钥，也会误遮蔽个别普通值；用户可手动显示。界面不宣称安全。
- **Windows 符号链接**：创建符号链接需要权限，测试遇到权限错误时跳过该用例并在验证记录里写明；GitHub 的 Windows runner 通常可创建。
- **`dirs::data_dir()` 在各平台的位置**：macOS 与此前硬编码一致；Windows、Linux 的真实工具目录由 R4 核实，期间这两个平台的应用数据目录可能指向不存在的位置（只会让该根目录无效，不会放宽范围）。
- **L3 检查点（分段确认并留恢复点）：**
  1. CP1：`security.rs` 的路径校验及其测试（范围内、范围外、`..`、符号链接、新建文件、根目录不存在）；
  2. CP2：遮蔽函数及其测试（键名规则、形态规则、PEM 块、不误伤、配置类文件判定）；
  3. CP3：命令接入、`AccessScope` 登记、现有测试迁移，`cargo test` 全绿；
  4. CP4：前端契约适配、遮蔽提示与显示密钥、保存二次确认，前端测试全绿；
  5. CP5：文档与基线更新，全量验证。每个检查点完成后停下，等你确认再继续，并各留一个提交作为恢复点。

## Open Questions

无会改变实现内容的未决问题。以下 4 项是公共契约或取舍，请你逐项确认：
1. `read_file_content` 返回结构改为 `{ content, masked_count }` 并新增 `reveal` 入参（决策 7）；
2. 遮蔽标记 `•••[已遮蔽]•••`，且含该标记的内容后端拒绝保存（决策 6）；
3. 不新增依赖，遮蔽用手写扫描（决策 5）；
4. 写入确认用应用内弹层而非 `window.confirm`（决策 8）。
