import { describe, it, expect, vi, beforeEach } from 'vitest'
import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import type { FileInfo, ToolInfo } from '../types'
import { invoke } from '../utils/tauri'
import Tools from './Tools'

vi.mock('../utils/tauri', () => ({ invoke: vi.fn() }))

const mockInvoke = vi.mocked(invoke)

const tools: ToolInfo[] = [
  { tool_name: 'Cursor', tool_version: null, data_path: '/home/u/.cursor', status: 'found', item_count: 1 },
]

const files: FileInfo[] = [
  { name: 'notes.md', path: '/home/u/.cursor/notes.md', is_dir: false, size: 4, modified: 0 },
]

const ORIGINAL = 'orig'

function stubBackend() {
  mockInvoke.mockImplementation(async (cmd: string) => {
    switch (cmd) {
      case 'get_tools_status': return tools
      case 'scan_project_data': return []
      case 'list_dir_contents': return files
      case 'read_file_content': return ORIGINAL
      case 'save_file_content': return undefined
      default: throw new Error(`未预期的命令: ${cmd}`)
    }
  })
}

function savedContents(): unknown[] {
  return mockInvoke.mock.calls
    .filter(call => call[0] === 'save_file_content')
    .map(call => (call[1] as { content: string }).content)
}

// 从工具页一路点到文件的编辑模式：展开 Cursor → 全局配置目录 → 文件 → 编辑
async function openFileInEditMode(user: ReturnType<typeof userEvent.setup>) {
  render(<Tools />)
  await user.click(await screen.findByRole('heading', { name: 'Cursor' }))
  await user.click(await screen.findByText('~/.cursor/'))
  await user.click(await screen.findByRole('button', { name: /notes\.md/ }))
  await user.click(await screen.findByRole('button', { name: '编辑' }))
  return screen.findByRole('textbox')
}

describe('Tools 文件编辑的保存', () => {
  beforeEach(() => {
    mockInvoke.mockReset()
    stubBackend()
  })

  it('点击“保存”按钮写入编辑框里的最新内容', async () => {
    const user = userEvent.setup()
    const editor = await openFileInEditMode(user)

    await user.type(editor, 'ab')
    await user.click(screen.getByRole('button', { name: /保存/ }))

    expect(savedContents()).toEqual([`${ORIGINAL}ab`])
  })

  it('Ctrl+S 写入编辑框里的最新内容，而不是第一次改动时的旧内容（I-001）', async () => {
    const user = userEvent.setup()
    const editor = await openFileInEditMode(user)

    // 第一个字符让“有未保存更改”变为 true，之后继续输入这个状态不再变化
    await user.type(editor, 'a')
    await user.type(editor, 'bc')
    await user.keyboard('{Control>}s{/Control}')

    expect(savedContents()).toEqual([`${ORIGINAL}abc`])
  })

  it('没有任何改动时 Ctrl+S 不保存', async () => {
    const user = userEvent.setup()
    const editor = await openFileInEditMode(user)

    await user.click(editor)
    await user.keyboard('{Control>}s{/Control}')

    expect(savedContents()).toEqual([])
  })
})
