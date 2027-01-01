import { useEffect, useState } from 'react'
import type { McpServerConfig } from '@shared/types.js'

/** The person's MCP servers, as they are now. */
export function useMcpServers(): McpServerConfig[] {
  const [servers, setServers] = useState<McpServerConfig[]>([])
  useEffect(() => {
    void window.llama.mcp.list().then((now) => setServers(now.configs)).catch(() => {})
    return window.llama.mcp.onChanged((now) => setServers(now.configs))
  }, [])
  return servers
}
