import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import path from 'path'

export default defineConfig({
  plugins: [react()],
  resolve: {
    alias: {
      '@': path.resolve(__dirname, './src'),
    },
  },
  build: {
    outDir: 'dist',
  },
  server: {
    port: 1420,
    strictPort: true,
    host: '127.0.0.1',
    watch: {
      // 不监听 Rust 端：cargo 在 src-tauri/target 下生成的 .dll 在 Windows 上被锁定，
      // 监听它会让 Vite 报 EBUSY 退出，`npm run tauri dev` 起不来（I-004）。写法同 Tauri 官方 Vite 指南
      ignored: ['**/src-tauri/**'],
    },
  },
})
