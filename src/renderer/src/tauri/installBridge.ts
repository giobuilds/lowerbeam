import { isTauri } from '@tauri-apps/api/core'
import type { LlamaGuiApi } from '@shared/llamaApi.js'
import { createLlamaMock } from './llamaMock.js'
import { createTauriLlama, type BridgeTransport } from './llamaTauri.js'

/**
 * Which object becomes `window.llama`.
 *
 * Electron's preload runs first and has already set it; that object wins, so
 * the Tauri modules are never asked to do anything in the Electron app.
 * Inside Tauri the adapter is installed. Anywhere else (a browser tab on the
 * Vite dev server) the mock is installed, which is what lets the page paint
 * before a shell is attached.
 */
export function chooseLlamaBridge(host: {
  existing?: LlamaGuiApi
  inTauri: boolean
  transport?: BridgeTransport
}): LlamaGuiApi {
  if (host.existing) return host.existing
  if (host.inTauri) return createTauriLlama(host.transport ? { transport: host.transport } : {})
  return createLlamaMock()
}

export function installLlamaBridge(): void {
  if (typeof window === 'undefined') return
  if (window.llama) return
  const inTauri = isTauri() || '__TAURI_INTERNALS__' in window
  window.llama = chooseLlamaBridge({ inTauri })
  if (!inTauri) return
  // Tabs never call about(), and the live invoke has to happen as the window opens.
  void window.llama.app.about().catch(() => {})
}
