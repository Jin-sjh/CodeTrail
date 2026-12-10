import { describe, it, expect, vi, beforeEach } from 'vitest'
import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import type { FileContent, FileInfo, ToolInfo } from '../types'
import { invoke } from '../utils/tauri'
import Tools from './Tools'

vi.mock('../utils/tauri', () => ({ invoke: vi.fn() }))

const mockInvoke = vi.mocked(invoke)

const tools: ToolInfo[] = [
  { tool_name: 'Cursor', tool_version: null, data_path: '/home/u/.cursor', status: 'found', item_count: 1 },
]

const FILE_PATH = '/home/u/.cursor/notes.md'

const files: FileInfo[] = [
  { name: 'notes.md', path: FILE_PATH, is_dir: false, size: 4, modified: 0 },
]

const ORIGINAL = 'orig'
const MASK = '•••[已遮蔽]•••'

// 每个用例可替换：默认无遮蔽；reveal 为 true 时返回 revealed
let readMasked: FileContent = { content: ORIGINAL, masked_count: 0 }
let readRevealed: FileContent = { content: ORIGINAL, masked_count: 0 }

function stubBackend() {
  mockInvoke.mockImplementation(async (cmd: string, args?: unknown) => {
    switch (cmd) {
      case 'get_tools_status': return tools
      case 'scan_project_data': return []
      case 'list_dir_contents': return files
      case 'read_file_content':
        return (args as { reveal?: boolean } | undefined)?.reveal ? readRevealed : readMasked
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

function readCalls(): unknown[] {
  return mockInvoke.mock.calls.filter(call => call[0] === 'read_file_content').map(call => call[1])
}

// 从工具页一路点到文件内容视图：展开 Cursor → 全局配置目录 → 文件
async function openFile(user: ReturnType<typeof userEvent.setup>) {
  render(<Tools />)
  await user.click(await screen.findByRole('heading', { name: 'Cursor' }))
  await user.click(await screen.findByText('~/.cursor/'))
  await user.click(await screen.findByRole('button', { name: /notes\.md/ }))
  await screen.findByRole('button', { name: '编辑' })
}

async function openFileInEditMode(user: ReturnType<typeof userEvent.setup>) {
  await openFile(user)
  await user.click(screen.getByRole('button', { name: '编辑' }))
  return screen.findByRole('textbox')
}

describe('Tools 文件编辑的保存', () => {
  beforeEach(() => {
    mockInvoke.mockReset()
    readMasked = { content: ORIGINAL, masked_count: 0 }
    readRevealed = { content: ORIGINAL, masked_count: 0 }
    stubBackend()
  })

  it('点“保存”先弹出确认并显示文件路径，确认后写入最新内容', async () => {
    const user = userEvent.setup()
    const editor = await openFileInEditMode(user)

    await user.type(editor, 'ab')
    await user.click(screen.getByRole('button', { name: '保存' }))

    const dialog = await screen.findByRole('dialog')
    expect(within(dialog).getByText(FILE_PATH)).toBeInTheDocument()
    expect(savedContents()).toEqual([])

    await user.click(within(dialog).getByRole('button', { name: '确认保存' }))
    expect(savedContents()).toEqual([`${ORIGINAL}ab`])
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })

  it('在确认弹层点“取消”不写入，内容仍是未保存状态', async () => {
    const user = userEvent.setup()
    const editor = await openFileInEditMode(user)

    await user.type(editor, 'x')
    await user.click(screen.getByRole('button', { name: '保存' }))
    await user.click(within(await screen.findByRole('dialog')).getByRole('button', { name: '取消' }))

    expect(savedContents()).toEqual([])
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    expect(screen.getByText('未保存')).toBeInTheDocument()
    expect(screen.getByRole('textbox')).toHaveValue(`${ORIGINAL}x`)
  })

  it('Ctrl+S 先弹出确认，确认后写入最新内容，而不是第一次改动时的旧内容（I-001）', async () => {
    const user = userEvent.setup()
    const editor = await openFileInEditMode(user)

    // 第一个字符让“有未保存更改”变为 true，之后继续输入这个状态不再变化
    await user.type(editor, 'a')
    await user.type(editor, 'bc')
    await user.keyboard('{Control>}s{/Control}')

    const dialog = await screen.findByRole('dialog')
    expect(savedContents()).toEqual([])
    await user.click(within(dialog).getByRole('button', { name: '确认保存' }))

    expect(savedContents()).toEqual([`${ORIGINAL}abc`])
  })

  it('没有任何改动时 Ctrl+S 不弹确认也不保存', async () => {
    const user = userEvent.setup()
    const editor = await openFileInEditMode(user)

    await user.click(editor)
    await user.keyboard('{Control>}s{/Control}')

    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    expect(savedContents()).toEqual([])
  })
})

describe('Tools 文件内容的密钥遮蔽', () => {
  beforeEach(() => {
    mockInvoke.mockReset()
    stubBackend()
  })

  it('默认以不显示密钥的方式读取', async () => {
    readMasked = { content: ORIGINAL, masked_count: 0 }
    const user = userEvent.setup()
    await openFile(user)

    expect(readCalls()).toEqual([{ path: FILE_PATH, reveal: false }])
  })

  it('有遮蔽时显示处数提示，并禁用“编辑”', async () => {
    readMasked = { content: `{"apiKey": "${MASK}"}`, masked_count: 2 }
    const user = userEvent.setup()
    await openFile(user)

    expect(screen.getByText(/已遮蔽 2 处疑似密钥/)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '编辑' })).toBeDisabled()
    expect(screen.getByRole('button', { name: '显示密钥' })).toBeInTheDocument()
  })

  it('点“显示密钥”后以 reveal 重新读取，显示原文并可以编辑', async () => {
    readMasked = { content: `{"apiKey": "${MASK}"}`, masked_count: 1 }
    readRevealed = { content: '{"apiKey": "real-secret"}', masked_count: 0 }
    const user = userEvent.setup()
    await openFile(user)

    await user.click(screen.getByRole('button', { name: '显示密钥' }))

    expect(readCalls()).toContainEqual({ path: FILE_PATH, reveal: true })
    expect(await screen.findByText(/real-secret/)).toBeInTheDocument()
    expect(screen.queryByText(/已遮蔽/)).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: '编辑' })).toBeEnabled()
  })

  it('没有遮蔽时不显示提示，“编辑”可用', async () => {
    readMasked = { content: ORIGINAL, masked_count: 0 }
    const user = userEvent.setup()
    await openFile(user)

    expect(screen.queryByText(/已遮蔽/)).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: '显示密钥' })).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: '编辑' })).toBeEnabled()
  })
})
