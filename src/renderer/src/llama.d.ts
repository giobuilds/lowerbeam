import type { LlamaGuiApi } from '@shared/llamaApi.js'

declare global {
  interface Window {
    llama: LlamaGuiApi
  }
}

export {}
