# 项目文件协议

所有接入都作用于用户指定的目标项目。目标项目与本套 Skill 的源码仓库是两回事。

## 文件布局

路径按这个顺序确定：用户本次指定 → 项目已有的同类位置 → 下表默认值。项目已有等价位置时登记并沿用。目录在有实际内容时才创建，不建空目录。

| 内容 | 默认位置 |
|---|---|
| 产物索引与读取顺序 | `.viberigor/README.md` |
| 接入清单 | `.viberigor/manifest.json` |
| 工程流程正文 | `.viberigor/workflow/engineering.md` |
| 项目版 Engine | `.viberigor/workflow/engine.md` |
| 流程用到的模板 | `.viberigor/workflow/templates/` |
| 执行记录 | `.viberigor/state/workflow-state.md` |
| 全局规则正文 | `.viberigor/rules/project.md` |
| 目录规则 | `.viberigor/rules/scopes/<模块名>.md`；Agent 原生位置只放指向它的加载入口 |
| 规则专题 | `.viberigor/rules/topics/<专题名>.md` |
| 跨需求的项目资料 | `.viberigor/artifacts/project/` |
| 单个需求的全部文档 | `.viberigor/changes/<需求名>/`，见“需求产物” |
| 正式规格 | `.viberigor/specs/<能力>/spec.md` |
| 范围外问题清单 | `.viberigor/issues.md`，第一次记录时由 `vr-issue-capture` 创建 |
| 技能、CI、检查脚本 | 各工具和 Agent 的原生位置 |

写入分工：入口文件、manifest 和执行记录由主执行者统一写；模块只写自己的正文。

## 入口受管区块

在 Agent 的项目入口（如 `AGENTS.md`、`CLAUDE.md`）里维护唯一一对标记，只改标记内的内容，区块外的用户正文原样保留。

```md
<!-- viberigor:begin -->
开始工作前先读执行记录，核对未完成步骤的实际状态，再从那里继续。
在当前工作区执行，沿用现有分支和已有改动，不使用 worktree。
- 执行记录：<实际相对路径>
- 工程流程：<实际相对路径>
- 项目规则：<实际相对路径>，并按其中的目录索引和专题索引补读命中的规则
- 其余文件的索引：<实际相对路径>（能力对应哪个 Skill 查其中列出的项目版 Engine）
<!-- viberigor:end -->
```

生成时填入真实路径，删去未接入的行。相对路径以入口文件所在目录为基准。区块里只写路径，不用任何 Agent 专有的导入语法：这样每个 Agent 的写法相同，也不会把执行记录和流程正文的全文带进每次会话。各 Agent 的入口文件：Claude Code 是 `CLAUDE.md`，Codex 是 `AGENTS.md`；接入多个 Agent 时每个入口各写一份相同的区块。


再次运行时更新同一个区块。发现单边标记、重复区块，或两份入口的规则相互矛盾时，列出具体条目和影响，暂停受影响的写入并询问用户。

## 更新前对比

manifest 的 `files` 记录每个受管文件上次写入时的 sha256。哈希按统一成 LF 换行后的内容计算，检出时换行符的变化不会被当成修改。

哈希和版本号的计算、写入和核对都用 `vr-onboard` 自带的脚本，在项目根执行，不要手工拼命令或手工改 `files` 和 `version`：

```sh
node <vr-onboard 的目录>/scripts/manifest.mjs verify                 # 核对全部受管文件
node <vr-onboard 的目录>/scripts/manifest.mjs record <键> [<键>...]   # 写入后登记哈希
node <vr-onboard 的目录>/scripts/manifest.mjs forget <键>             # 文件不再受管时移除
node <vr-onboard 的目录>/scripts/manifest.mjs version                 # 比对装着的版本与 manifest 里记的版本
node <vr-onboard 的目录>/scripts/manifest.mjs stamp                   # 把装着的版本号写进 manifest
```

键是文件相对项目根的路径。入口文件只对受管区块算哈希，键写成 `<入口文件>#viberigor`，范围是两个标记行之间的内容，不含标记行。

更新任何已有的受管文件前先运行 `verify`，按结果处理：

- `ok`：用户没有改过，直接更新。
- `CHANGED`，或文件存在但 manifest 里没有记录：有本体系之外的修改。停下来向用户展示差异，由用户决定保留自己的修改、接受新版本，还是手工合并。
- `MISSING`：文件已被删除。告诉用户，询问是重新生成还是用 `forget` 移除。

每次写入受管文件后立即用 `record` 登记。

## manifest

`.viberigor/manifest.json` 记录四类信息，初始内容见 [manifest 模板](../assets/manifest-template.json)：

- `targets`：本项目接入的 Agent。每项写 Agent 的标识和它的入口文件。
- `paths`：文件布局表各项的实际路径，未接入的填 `null`。`index`、`state`、`workflow`、`engine`、`rules` 填文件，其余填目录。
- `files`：受管文件的键到哈希的映射，只由脚本写。受管文件是本体系生成的索引（`.viberigor/README.md`）、流程正文、项目版 Engine、模板、全局规则正文、目录规则、专题，以及入口文件的受管区块。执行记录、项目资料、范围外问题清单和各需求目录里的文档不算受管文件。
- `version`：受管文件是照哪一版 Skill 生成的，只由脚本的 `stamp` 写，完整接入和升级结束时各写一次。没有这个字段或值为 `null` 的是加入版本号之前的旧接入。版本号的含义见 [升级说明](upgrade-notes.md)。

填好的例子：

```json
{
  "targets": [{ "agent": "claude-code", "entry": "CLAUDE.md" }],
  "paths": {
    "index": ".viberigor/README.md",
    "state": ".viberigor/state/workflow-state.md",
    "workflow": ".viberigor/workflow/engineering.md",
    "engine": ".viberigor/workflow/engine.md",
    "templates": ".viberigor/workflow/templates",
    "rules": ".viberigor/rules/project.md",
    "projectArtifacts": ".viberigor/artifacts/project",
    "changes": ".viberigor/changes",
    "specs": ".viberigor/specs"
  },
  "files": {
    ".viberigor/workflow/engineering.md": "sha256:3f2a…",
    "CLAUDE.md#viberigor": "sha256:9c41…"
  },
  "version": "0.1.0"
}
```

更新时保留已有字段。

## 执行记录

执行记录是中断后恢复的唯一依据，由 `vr-onboard` 按 [执行记录模板](../assets/workflow-state-template.md) 建立，之后由主执行者维护。它有三部分：

- **当前摘要**：项目分支、当前阶段、阻塞、下一动作。
- **步骤表**：每步的动作、所用 Skill、状态、产物和验证证据。
- **事件历史**：每次状态变化追加一行，写明时间、步骤和发生了什么。

一步等于流程里的一个阶段；接入时一步等于入口 Skill 的一个编号步骤。步骤 ID 写成 `S<执行段编号>-<阶段号>`，如 `S3-4`。阶段开始前把这一步标为 `进行中`，阶段结束后立即写结果；只有证据满足门禁才标 `已完成`。任务流程阶段 4 内部的进度不在这里逐条记，以需求目录里的 `tasks.md` 为准。

恢复时先核对 `进行中` 步骤的真实结果（文件是否已写、任务是否已打勾、提交是否已存在），再继续。

## 提交

本地提交是流程的一部分，按工程流程里的“提交约定”进行，不需要每次询问用户。升级是例外：全程不提交，改动留给用户检查后自己提交。推送、开 PR、合并、发布每一步都要用户当次明确同意。

## 文档语言

格式里的关键字和模板自带的标题保持原文，例如 `## ADDED Requirements`、`### Requirement:`、`SHALL`、`**WHEN**`、`Files:`、`Verify:`。其余正文跟随用户使用的语言。规格里按字符数的限制（如需求说明不超过 500 字符）对中文按字数计。

## 需求产物

一个 L2 及以上需求的全部文档放在同一个需求目录 `.viberigor/changes/<需求名>/`：

| 文件 | 内容 | 写入阶段 |
|---|---|---|
| `change.yaml` | 变更的元信息 | 1 |
| `proposal.md` | 为什么做、改什么、等级、需保留的行为、验收条件 | 1 |
| `design.md` | 影响分析、技术决策、兼容、回归范围、回退 | 2 |
| `specs/<能力>/spec.md` | 规格变更 | 3 |
| `tasks.md` | 任务清单，唯一的计划和任务状态 | 3 |
| `verification.md` | 任务验证、规格一致性、回归、审查、QA、验收证据、交付状态 | 4–6 |
| `knowledge.md` | 本需求沉淀的经验 | 7 |

目录结构和文件格式的细则见 `vr-spec-propose` 的格式说明。正式规格在 `.viberigor/specs/<能力>/spec.md`，只通过规格同步或变更归档修改；现有能力还没有正式规格时的做法见工程流程阶段 3。

需求结束时整个目录移到 `.viberigor/changes/archive/YYYY-MM-DD-<需求名>/`。跨需求共享的资料放 `.viberigor/artifacts/project/`，需求文档引用它们：

| 资料 | 位置 |
|---|---|
| 项目概况、测试基线 | `context/overview.md`、`context/baseline.md` |
| 架构、领域模型、ADR | `architecture/architecture.md`、`architecture/domain-model.md`、`architecture/decisions/` |
| PRD、首版拆分（新项目） | `product/prd.md`、`product/roadmap.md` |

同一需求的子任务、重试和跨会话恢复共用原目录。产物清单由任务等级决定，见工程流程的“任务分级”。

## 使用 Skill

- 使用 Skill 时把本需求目录和要写的具体文件路径交给它。
- 用完后查看 `git status` 和差异；出现计划外的文件时停下询问用户。

## 验收

接入、更新或升级完成前逐项核对：

- 受管区块唯一，区块外内容未变。
- 入口、流程、规则、索引里的每个引用都指向真实存在的文件。
- manifest 的每个路径与实际文件一致，`files` 里每个受管文件的哈希与磁盘上的内容一致。
- 完整接入和升级之后，`manifest.mjs version` 的 `step` 是 `none`。
- 汇报时把“文件已写入”和“已在目标 Agent 里确认加载”分开说；后者未实测就写“待验证”。
