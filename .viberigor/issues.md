# 范围外问题

提交方式：未设置
提交位置：未设置

## I-001 工具页：Ctrl/Cmd+S 保存可能写入过期内容（键盘快捷键的 useEffect 缺少依赖）

- 状态：已修复（2026-12-08，任务“修复 I-001”，见提交信息 `fix: 修复工具页 Ctrl+S 保存过期内容`）
- 严重程度：高
- 发现于：2026-12-08，add-frontend-tests-and-ci（R7），阶段 5，提交 e1e2304
- 位置：`src/pages/Tools.tsx:265-280`（快捷键 `useEffect`）、`src/pages/Tools.tsx:325-337`（`handleSaveFile`）；行号按提交 d93027b
- 现象：ESLint 报 `react-hooks/exhaustive-deps` 警告：`useEffect` 缺少依赖 `handleSaveFile`。该 effect 的依赖只有 `isEditing`、`hasUnsavedChanges`、`currentFilePath`，而 `handleSaveFile` 读取的是 `fileContent`。按代码推断：用户进入编辑后第一次改动让 `hasUnsavedChanges` 变为 true，监听器此时重新注册并捕获当时的 `fileContent`；之后继续输入不改变这三个依赖，监听器不会更新，按 Ctrl/Cmd+S 保存的就可能是第一次改动时的旧内容，之后输入的内容没有被写入。
- 预期：快捷键保存的内容应与编辑框当前内容一致，与点击“保存”按钮（`onClick={handleSaveFile}`，每次渲染都用最新函数）的行为相同。
- 复现：已用测试复现（修复时补充）：打开文件进入编辑，先输入 `a` 再输入 `bc`，按 Ctrl+S，保存的内容是 `origa` 而不是 `origabc`。原推断步骤：打开一个文件，点编辑，输入几个字符后再输入更多字符，按 Ctrl+S，再重新读取文件看内容。
- 影响：使用快捷键保存文件的用户，可能静默丢失最后一部分编辑，而且 `save_file_content` 会把旧内容写入磁盘。
- 范围外的原因：R7 只引入测试与 Lint，不修改业务逻辑；警告已按设计保留为 warn。

## I-002 版本控制：`tsconfig.tsbuildinfo` 是被跟踪的构建缓存，每次构建都会产生改动

- 状态：待提交
- 严重程度：低
- 发现于：2026-12-08，add-frontend-tests-and-ci（R7），阶段 5，提交 e1e2304
- 位置：`tsconfig.tsbuildinfo`；`.gitignore` 里没有对应规则
- 现象：`npm run build`（`tsc -b`）会改写该文件，工作区因此变脏；本任务有两次提交曾误把它的改动带进去，审查时才恢复。
- 预期：构建缓存不应被版本控制，应加入 `.gitignore` 并从仓库中移除。
- 复现：在干净工作区运行 `npm run build`，再 `git status`。
- 影响：每个开发者每次构建后都会看到无关改动，容易误提交；会产生无意义的合并冲突。
- 范围外的原因：项目规则要求历史遗留文件先不动，且与 R7 的验收无关。

## I-003 依赖：`@types/react`、`@types/react-dom` 是 ^18.3，而运行时 react/react-dom 是 19.2.7

- 状态：待提交
- 严重程度：低
- 发现于：2026-12-08，R1/R6 依赖整理，L1，提交 13a6a91
- 位置：`package.json` 的 devDependencies
- 现象：类型包主版本与运行时不一致；README 与旧文档曾写 React 18，实际锁文件里是 19。
- 预期：类型包与运行时主版本一致（`^19`）。
- 复现：`npm ls react @types/react`。升级后类型检查是否通过：未核实。
- 影响：类型与运行时行为可能不符（React 19 的类型有变化），目前 `tsc -b` 仍通过，没有已知故障。
- 范围外的原因：R6 只声明依赖，不改类型包；升级可能需要同时修正类型错误。
