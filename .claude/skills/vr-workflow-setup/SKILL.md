---
name: vr-workflow-setup
description: 为新项目或历史项目配置规格驱动的工程流程：一次性的前置阶段加每个任务都走的七阶段任务流程。也用于只更新工作流。
---

# 配置工程流程

把工程流程写进用户指定的目标项目。本 Skill 只写流程正文、项目版 Engine、模板和索引；入口文件、manifest 和执行记录由 `vr-onboard` 统一写。

共享协议在已安装的 `vr-onboard` 里：[项目文件协议](../vr-onboard/references/project-contract.md)、[Engine](../vr-onboard/references/engine.md)、[安装核对](../vr-onboard/references/installation.md)。找不到 `vr-onboard` 时停下，告诉用户先安装本仓库的全部 Skill，并给出安装核对里的安装命令。

## 1. 确定项目类型

- **新项目**（没有业务代码）：[新项目前置阶段](references/greenfield-prelude.md) 加 [任务流程](references/task-workflow.md)。
- **历史项目**：[历史项目前置阶段](references/brownfield-prelude.md) 加 [任务流程](references/task-workflow.md)。

完成标准：项目类型和目标 Agent 已明确。

## 2. 生成流程正文

写到 `.viberigor/workflow/engineering.md`。内容是所选的前置阶段在前、任务流程在后，**逐字保留原文**，只做下面几处改动：

1. 删掉两份原文各自开头以“配置到项目时”起头的那一段。
2. 全文用一个一级标题“工程流程”。两份原文各自去掉自己的一级标题，其余标题都降一级，分别放在 `## 前置阶段` 和 `## 任务流程` 下面。
3. 历史项目删去任务流程里只属于新项目的句子和段落：提到 `prd.md`、`roadmap.md`、首版建设或首版交付之后的句子；整段都在讲这些内容的（阶段 1 里首版拆分和首版建设期间新需求的两段、阶段 6 里回写 `prd.md` 的一段），整段删去。
4. 在最前面加一节“项目命令与文档位置”，用表格列出构建、测试、Lint、类型检查等命令，以及架构、基线、规则正文和 PR 模板的路径；历史项目另列项目概况，新项目另列 PRD 和首版拆分。接入时还不知道的写“待前置阶段确定”。
5. 把指向本仓库文件的链接改成项目内的路径：Engine 指向 `.viberigor/workflow/engine.md`，模板指向 `.viberigor/workflow/templates/` 下的同名文件，前置阶段和任务流程之间的互相引用改成本文内的章节。项目自己有 PR 模板时，PR 模板的链接指向项目的模板。

## 3. 生成项目版 Engine、模板和索引

1. 把 Engine 写到 `.viberigor/workflow/engine.md`，逐字保留，只做这几处改动：删掉开头说明项目化做法的那一段；“表里的 Skill 都在本仓库的 `skills/` 下……见 `UPSTREAM.md`”一句改成“表里的 Skill 装在 `<目标 Agent 的项目技能目录>`”；对照表删去安装核对里记为缺失的行，并在表后列出这些缺口。
2. 把 `assets/` 下的模板复制到 `.viberigor/workflow/templates/`：验证记录、经验记录、架构、测试基线、PR 描述；新项目另加 PRD 和首版拆分，历史项目另加项目概况。项目已有 PR 模板时（如 `.github/pull_request_template.md`、`.github/PULL_REQUEST_TEMPLATE/`、`.gitlab/merge_request_templates/`）不复制 PR 描述模板，在“项目命令与文档位置”里登记项目的模板，也不在 `.github/` 等平台目录下新建模板。
3. 生成 `.viberigor/README.md`，列出各份正文的位置和读取顺序。尚未产生的文件（如前置阶段的产物）不列，等前置阶段的收尾步骤再补。

`.viberigor/changes/` 和 `.viberigor/specs/` 不在这里创建，第一个需求建立时由变更提案的 Skill 创建。

完成标准：流程正文和项目版 Engine 里的每个引用都指向项目内存在的文件；流程里出现的每个能力都能在项目版 Engine 里查到，或在 Engine 里写明由主执行者直接做。

## 4. 交接

配置完成即停。向 `vr-onboard` 或用户交付：写了哪些文件（供登记哈希）、缺口、待验证项。前置阶段和业务研发等用户提出时再按流程开始。
