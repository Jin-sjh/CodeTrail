import '@testing-library/jest-dom/vitest'
import { afterEach } from 'vitest'
import { cleanup } from '@testing-library/react'

// globals 为 false，Testing Library 不会自动清理，这里手动清理每个用例渲染的 DOM
afterEach(() => {
  cleanup()
})
