# 前端目录规则（`src/**`）

适用路径：`src/**`。全局规则见 [project.md](../project.md)。

依据：`src/` 现有代码、`tsconfig.json`、`vite.config.ts`、`tailwind.config.js`。

## 与 Tauri 后端的契约

- 调用后端只通过 `src/utils/tauri.ts` 导出的 `invoke`，不在页面里直接 `import '@tauri-apps/api/core'`。
- 后端返回值的 TypeScript 类型写在 `src/types.ts`，字段名与 Rust 结构体的 serde 字段一致，保持 `snake_case`（如 `tool_name`、`item_count`）。
- 传给 `invoke` 的参数对象用 `camelCase`（如 `{ toolName, limit }`、`{ conversationId }`），对应 Rust 命令里的 `snake_case` 参数，现有调用都是这样。
- 新增或修改命令参数、返回结构时，同时读 [Tauri 后端规则](tauri-backend.md)，两边在同一个任务里改完。
- `read_file_content` 返回 `FileContent`（`content`、`masked_count`），默认遮蔽密钥；有遮蔽时禁止编辑，只有用户点“显示密钥”才传 `reveal: true`。工具页的写入一律经过确认弹层（`requestSave` → “确认保存” → `handleSaveFile`），不要绕过弹层直接保存。

## 代码约定

- TypeScript 开启 `strict`，不用 `any` 绕过类型错误；`invoke` 返回值断言成 `types.ts` 里的类型，沿用现有 `as ToolInfo[]` 的写法。
- 页面放 `src/pages/`，通用组件放 `src/components/`，函数组件加 hooks，与现有文件一致。
- 样式用 Tailwind 工具类和 `tailwind.config.js` 里的 `dark-*` 色板，沿用深色主题，不引入新的样式方案。
- 路径别名 `@` 指向 `src/`（`vite.config.ts`），但现有代码用相对路径导入，新文件跟随所在文件已有的写法。

## 验证

改动后运行 `npm run lint`、`npm test` 和 `npm run build`（后者包含 `tsc -b` 类型检查，测试文件也在检查范围内）。涉及与后端交互的功能再用 `npm run tauri dev` 实际操作一遍。

测试放在被测文件旁边，命名为 `*.test.tsx`；对后端的调用只在 `src/utils/tauri.ts` 这一处打桩（`vi.mock`），桩的返回值使用 `src/types.ts` 的类型。测试只用桩数据，不读取用户真实数据。
