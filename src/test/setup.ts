import '@testing-library/jest-dom/vitest'
import { afterEach } from 'vitest'
import { cleanup } from '@testing-library/react'

// jsdom 没有 ResizeObserver，Recharts 的 ResponsiveContainer 需要它。
// 这里只提供空实现：jsdom 没有布局，图表不会真正渲染，测试只断言页面文字。
class ResizeObserverStub {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver = ResizeObserverStub

// globals 为 false，Testing Library 不会自动清理，这里手动清理每个用例渲染的 DOM
afterEach(() => {
  cleanup()
})
