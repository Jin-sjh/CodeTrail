import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { render, screen, waitFor } from '@testing-library/react'
import type { ToolInfo, ToolStats } from '../types'
import { invoke } from '../utils/tauri'
import Dashboard from './Dashboard'

vi.mock('../utils/tauri', () => ({ invoke: vi.fn() }))

const mockInvoke = vi.mocked(invoke)

const tools: ToolInfo[] = [
  { tool_name: 'Cursor', tool_version: '1.0', data_path: '/home/u/.cursor', status: 'found', item_count: 3 },
  { tool_name: 'CodeBuddy', tool_version: null, data_path: '/home/u/.codebuddy', status: 'found', item_count: 1 },
  { tool_name: 'Claude Code', tool_version: null, data_path: '/home/u/.claude', status: 'not_found', item_count: 0 },
]

// 三个工具的数值互不相同，求和写错时测试一定能发现
const stats: ToolStats[] = [
  { tool_name: 'Cursor', session_count: 3, action_count: 10, memory_count: 2, last_active: null },
  { tool_name: 'CodeBuddy', session_count: 4, action_count: 5, memory_count: 1, last_active: null },
  { tool_name: 'Claude Code', session_count: 0, action_count: 7, memory_count: 3, last_active: null },
]

function stubBackend(toolsRes: ToolInfo[], statsRes: ToolStats[]) {
  mockInvoke.mockImplementation(async (cmd: string) => {
    if (cmd === 'get_tools_status') return toolsRes
    if (cmd === 'get_stats') return statsRes
    throw new Error(`未预期的命令: ${cmd}`)
  })
}

// 统计卡片的结构：外层 div 里有标签 span 和数值 p
function cardValue(label: string): string {
  const card = screen.getByText(label).parentElement?.parentElement
  return card?.querySelector('p')?.textContent ?? ''
}

describe('Dashboard', () => {
  beforeEach(() => {
    mockInvoke.mockReset()
  })

  afterEach(() => {
    vi.restoreAllMocks()
  })

  it('数据返回前显示加载中', () => {
    mockInvoke.mockImplementation(() => new Promise(() => {}))
    render(<Dashboard />)
    expect(screen.getByText('加载中...')).toBeInTheDocument()
  })

  it('统计卡片的总数等于各工具之和', async () => {
    stubBackend(tools, stats)
    render(<Dashboard />)
    await screen.findByText('仪表盘')

    expect(cardValue('会话总数')).toBe('7')
    expect(cardValue('操作记录')).toBe('22')
    expect(cardValue('记忆条目')).toBe('6')
  })

  it('已发现工具显示为 已发现数 / 总数，并列出每个工具', async () => {
    stubBackend(tools, stats)
    render(<Dashboard />)
    await screen.findByText('仪表盘')

    expect(cardValue('已发现工具')).toBe('2 / 3')
    expect(screen.getAllByText('已发现')).toHaveLength(2)
    expect(screen.getByText('未安装')).toBeInTheDocument()
    expect(screen.getByText('/home/u/.claude')).toBeInTheDocument()
  })

  it('向后端请求工具状态和统计两个命令', async () => {
    stubBackend(tools, stats)
    render(<Dashboard />)
    await screen.findByText('仪表盘')

    const commands = mockInvoke.mock.calls.map(call => call[0])
    expect(commands).toContain('get_tools_status')
    expect(commands).toContain('get_stats')
  })

  it('活动趋势显示空状态，不再展示演示数据', async () => {
    stubBackend(tools, stats)
    render(<Dashboard />)
    await screen.findByText('活动趋势')

    expect(screen.getByText('暂无按日期统计的活动数据')).toBeInTheDocument()
    expect(screen.queryByText(/演示数据/)).not.toBeInTheDocument()
  })

  it('没有任何工具和统计时总数为 0，且不显示图表区', async () => {
    stubBackend([], [])
    render(<Dashboard />)
    await screen.findByText('仪表盘')

    expect(cardValue('已发现工具')).toBe('0 / 0')
    expect(cardValue('会话总数')).toBe('0')
    expect(screen.queryByText('数据统计')).not.toBeInTheDocument()
  })

  it('后端调用失败时不崩溃，并结束加载', async () => {
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {})
    mockInvoke.mockRejectedValue(new Error('boom'))
    render(<Dashboard />)

    await waitFor(() => expect(screen.queryByText('加载中...')).not.toBeInTheDocument())
    expect(screen.getByText('仪表盘')).toBeInTheDocument()
    expect(errorSpy).toHaveBeenCalled()
  })
})
