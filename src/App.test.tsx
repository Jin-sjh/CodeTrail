import { describe, it, expect, vi, beforeEach } from 'vitest'
import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { invoke } from './utils/tauri'
import App from './App'

vi.mock('./utils/tauri', () => ({ invoke: vi.fn() }))
// 工具页有 1000 多行，这里只验证页面切换，整体替换成占位
vi.mock('./pages/Tools', () => ({ default: () => <div>工具页占位</div> }))
// 设置页有自己的测试，这里同样替换成占位
vi.mock('./pages/Settings', () => ({ default: () => <div>设置页占位</div> }))

const mockInvoke = vi.mocked(invoke)

describe('App 页面切换', () => {
  beforeEach(() => {
    mockInvoke.mockReset()
    mockInvoke.mockResolvedValue([])
  })

  it('默认显示仪表盘', async () => {
    render(<App />)
    expect(await screen.findByRole('heading', { name: '仪表盘' })).toBeInTheDocument()
    expect(screen.queryByText('工具页占位')).not.toBeInTheDocument()
    expect(screen.queryByText('设置页占位')).not.toBeInTheDocument()
  })

  it('点击侧边栏的“工具管理”显示工具页', async () => {
    const user = userEvent.setup()
    render(<App />)
    await screen.findByRole('heading', { name: '仪表盘' })

    await user.click(screen.getByRole('button', { name: '工具管理' }))

    expect(screen.getByText('工具页占位')).toBeInTheDocument()
    expect(screen.queryByRole('heading', { name: '仪表盘' })).not.toBeInTheDocument()
  })

  it('点击侧边栏的“设置”显示设置页', async () => {
    const user = userEvent.setup()
    render(<App />)
    await screen.findByRole('heading', { name: '仪表盘' })

    await user.click(screen.getByRole('button', { name: '设置' }))

    expect(screen.getByText('设置页占位')).toBeInTheDocument()
    expect(screen.queryByText('工具页占位')).not.toBeInTheDocument()
  })

  it('切换到其他页面后再点“仪表盘”回到仪表盘', async () => {
    const user = userEvent.setup()
    render(<App />)
    await screen.findByRole('heading', { name: '仪表盘' })

    await user.click(screen.getByRole('button', { name: '工具管理' }))
    await user.click(screen.getByRole('button', { name: '仪表盘' }))

    expect(await screen.findByRole('heading', { name: '仪表盘' })).toBeInTheDocument()
    expect(screen.queryByText('工具页占位')).not.toBeInTheDocument()
  })
})
