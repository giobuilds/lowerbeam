import { useEffect, useState } from 'react'
import type { McpServerConfig, McpSnapshot } from '@shared/types.js'
import { useChatStore } from './chatStore.js'

export interface Mcp extends McpSnapshot {
  busy: boolean
  error: string
  clearError: () => void
  /** Keeps these servers in place of the ones there are. False when that did not work. */
  save: (configs: McpServerConfig[]) => Promise<boolean>
}

/** The MCP servers as they are set up, and how each of them is doing. */
export function useMcp(): Mcp {
  const [snapshot, setSnapshot] = useState<McpSnapshot>({ configs: [], states: [] })
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const loadTools = useChatStore((s) => s.loadTools)

  useEffect(() => {
    void window.llama.mcp.list().then(setSnapshot)
    return window.llama.mcp.onChanged((snap) => {
      setSnapshot(snap)
      // A server reaching ready adds its tools to the list chat picks from.
      void loadTools()
    })
  }, [loadTools])

  const save = async (configs: McpServerConfig[]): Promise<boolean> => {
    setBusy(true)
    setError('')
    try {
      setSnapshot(await window.llama.mcp.save(configs))
      await loadTools()
      return true
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
      return false
    } finally {
      setBusy(false)
    }
  }
  return { ...snapshot, busy, error, clearError: () => setError(''), save }
}
