import { resolve } from 'node:path'
import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'

const shared = resolve('src/shared')
const context = resolve('src/context')

/** Standalone renderer build for the Tauri shell. Electron keeps electron-vite. */
export default defineConfig({
  root: resolve('src/renderer'),
  base: './',
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: { '@shared': shared, '@context': context, '@renderer': resolve('src/renderer/src') }
  },
  server: {
    port: 1420,
    strictPort: true
  },
  build: {
    outDir: resolve('dist-tauri'),
    emptyOutDir: true,
    rollupOptions: { input: resolve('src/renderer/index.html') }
  }
})
