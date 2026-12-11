# CodeTrail 工程体系索引

本目录由 `vr-onboard` 生成，是项目的工程流程、规则和执行记录。路径相对项目根。

## 读取顺序

1. [执行记录](state/workflow-state.md)：开始工作前先读，核对未完成步骤的实际状态，再从那里继续。
2. [工程流程](workflow/engineering.md)：项目命令与文档位置、前置阶段、任务流程。
3. [项目规则](rules/project.md)：全局约束、目录索引、专题索引、验证命令。命中的目录规则按其中的索引补读。
4. [项目版 Engine](workflow/engine.md)：能力对应哪个 Skill，自动推进和阶段小结的做法。

## 文件

| 内容 | 位置 |
|---|---|
| 接入清单 | `manifest.json`（只用 `vr-onboard` 的 `scripts/manifest.mjs` 修改受管文件的登记） |
| 流程模板 | `workflow/templates/`（验证记录、经验记录、架构、测试基线、项目概况、PR 描述） |
| 前端目录规则 | [rules/scopes/frontend.md](rules/scopes/frontend.md) |
| Tauri 后端目录规则 | [rules/scopes/tauri-backend.md](rules/scopes/tauri-backend.md) |
| Claude Code 规则加载入口 | `.claude/rules/frontend.md`、`.claude/rules/tauri-backend.md` |

前置阶段的产物：

- [项目概况](artifacts/project/context/overview.md)
- [测试基线](artifacts/project/context/baseline.md)
- [架构](artifacts/project/architecture/architecture.md)
- [领域术语表](artifacts/project/architecture/domain-model.md)
- [Trace 数据模型](artifacts/project/architecture/trace-schema.md)（v2 的统一模型：字段、版本与兼容规则、与 OpenTelemetry 的对照）

没有生成 ADR，因为没有能从代码或文档确认的重要决策。需求目录 `changes/`、正式规格 `specs/` 尚未产生，产生后在这里补充索引。
