import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { render, screen, act } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import type { IngestReport, IngestStatus } from '../types'
import { invoke } from '../utils/tauri'
import Settings from './Settings'

vi.mock('../utils/tauri', () => ({ invoke: vi.fn() }))

const mockInvoke = vi.mocked(invoke)

// 各个数互不相同，显示错位时测试能发现
function report(overrides: Partial<IngestReport> = {}): IngestReport {
  return {
    trigger: 'startup',
    started_at_ms: Date.UTC(2026, 2, 1, 10, 0, 0),
    finished_at_ms: Date.UTC(2026, 2, 1, 10, 0, 5),
    files_total: 12,
    files_processed: 3,
    files_skipped: 8,
    files_failed: 1,
    files_newly_missing: 2,
    walk_errors: 0,
    turns_written: 40,
    actions_written: 90,
    duplicate_identities: 6,
    masked: 7,
    error: null,
    ...overrides,
  }
}

/** 按命令名给出桩返回值；值是函数时每次调用重新求值。 */
function stubBackend(handlers: Record<string, unknown | (() => unknown)>) {
  mockInvoke.mockImplementation(async (cmd: string) => {
    if (!(cmd in handlers)) throw new Error(`未预期的命令: ${cmd}`)
    const h = handlers[cmd]
    return typeof h === 'function' ? (h as () => unknown)() : h
  })
}

function calls(cmd: string) {
  return mockInvoke.mock.calls.filter(([c]) => c === cmd).length
}

describe('设置页', () => {
  beforeEach(() => {
    mockInvoke.mockReset()
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  it('加载时显示最近一次采集的结果', async () => {
    const idle: IngestStatus = { running: false, last: report() }
    stubBackend({ get_ingest_status: idle })
    render(<Settings />)
    const summary = await screen.findByTestId('ingest-summary')
    expect(summary).toHaveTextContent('启动时采集')
    expect(summary).toHaveTextContent('文件 12 个')
    expect(summary).toHaveTextContent('处理 3')
    expect(summary).toHaveTextContent('跳过 8')
    expect(summary).toHaveTextContent('失败 1')
    expect(summary).toHaveTextContent('来源已不存在 2')
    expect(summary).toHaveTextContent('遮蔽 7 处')
  })

  it('还没有采集过时说明情况', async () => {
    stubBackend({ get_ingest_status: { running: false, last: null } })
    render(<Settings />)
    expect(await screen.findByText('还没有采集结果')).toBeInTheDocument()
  })

  it('整次失败时显示原因', async () => {
    stubBackend({ get_ingest_status: { running: false, last: report({ error: '无法读取会话目录: 拒绝访问' }) } })
    render(<Settings />)
    expect(await screen.findByText(/无法读取会话目录: 拒绝访问/)).toBeInTheDocument()
  })

  // 规格 trace-store「立即采集」
  it('点击立即采集后显示返回的结果', async () => {
    const user = userEvent.setup()
    stubBackend({
      get_ingest_status: { running: false, last: report() },
      ingest_now: report({ trigger: 'manual', files_processed: 5, files_skipped: 7 }),
    })
    render(<Settings />)
    await screen.findByTestId('ingest-summary')
    await user.click(screen.getByRole('button', { name: '立即采集' }))
    expect(calls('ingest_now')).toBe(1)
    const summary = await screen.findByText(/手动采集/)
    expect(summary.closest('[data-testid="ingest-summary"]')).toHaveTextContent('处理 5')
  })

  it('命令返回错误时显示错误文案', async () => {
    const user = userEvent.setup()
    stubBackend({
      get_ingest_status: { running: false, last: null },
      ingest_now: () => Promise.reject('采集正在进行，请稍后再试'),
    })
    render(<Settings />)
    await screen.findByText('还没有采集结果')
    await user.click(screen.getByRole('button', { name: '立即采集' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('采集正在进行，请稍后再试')
  })

  // 审查 5：第一次查状态就失败时，按钮仍可用，用户能手动重试
  it('查询状态失败时显示错误，按钮仍可用', async () => {
    stubBackend({ get_ingest_status: () => Promise.reject('读取状态失败') })
    render(<Settings />)
    expect(await screen.findByRole('alert')).toHaveTextContent('读取状态失败')
    expect(screen.getByRole('button', { name: '立即采集' })).toBeEnabled()
    expect(screen.getByRole('button', { name: '删除并重建库' })).toBeEnabled()
  })

  // 规格 trace-store「取消删除」
  it('删除并重建库要先确认，取消不调用命令', async () => {
    const user = userEvent.setup()
    stubBackend({
      get_ingest_status: { running: false, last: report() },
      rebuild_trace_store: report({ trigger: 'rebuild' }),
    })
    render(<Settings />)
    await screen.findByTestId('ingest-summary')

    await user.click(screen.getByRole('button', { name: '删除并重建库' }))
    const dialog = screen.getByRole('dialog')
    expect(dialog).toHaveTextContent('来源已被清理的会话，重建后不会再有')
    await user.click(screen.getByRole('button', { name: '取消' }))
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    expect(calls('rebuild_trace_store')).toBe(0)

    await user.click(screen.getByRole('button', { name: '删除并重建库' }))
    await user.click(screen.getByRole('button', { name: '确认重建' }))
    expect(calls('rebuild_trace_store')).toBe(1)
    expect(await screen.findByTestId('ingest-summary')).toHaveTextContent('删除并重建')
  })

  // 规格 trace-store「采集进行中打开设置页」
  it('采集进行中时禁用按钮，每 2 秒查一次直到结束', async () => {
    vi.useFakeTimers()
    let n = 0
    stubBackend({
      get_ingest_status: () => {
        n += 1
        return n < 3 ? { running: true, last: null } : { running: false, last: report() }
      },
    })
    render(<Settings />)
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0)
    })
    expect(screen.getByText('正在采集…')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: '立即采集' })).toBeDisabled()
    expect(screen.getByRole('button', { name: '删除并重建库' })).toBeDisabled()
    expect(calls('get_ingest_status')).toBe(1)

    await act(async () => {
      await vi.advanceTimersByTimeAsync(1999)
    })
    expect(calls('get_ingest_status')).toBe(1)
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1)
    })
    expect(calls('get_ingest_status')).toBe(2)
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2000)
    })
    expect(calls('get_ingest_status')).toBe(3)
    expect(screen.queryByText('正在采集…')).not.toBeInTheDocument()
    expect(screen.getByTestId('ingest-summary')).toHaveTextContent('处理 3')
    expect(screen.getByRole('button', { name: '立即采集' })).toBeEnabled()

    // 结束后不再轮询
    await act(async () => {
      await vi.advanceTimersByTimeAsync(10000)
    })
    expect(calls('get_ingest_status')).toBe(3)
  })
})
