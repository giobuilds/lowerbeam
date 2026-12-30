/**
 * What the window says about the app's own network requests.
 *
 * Loopback to llama.cpp, a link the person opens, and what an MCP server does
 * outside the sandbox are not in this list: they do not go through Lowerbeam.
 */

export const NET_REASONS = {
  update: 'Checking for a new version',
  llama: 'Official llama.cpp build',
  models: 'Hugging Face',
  search: 'Web search',
  page: 'Fetching a page',
  profiles: 'Shared profiles',
  mcpPackage: 'Downloading an MCP server',
  mcpUpdate: 'Checking for a new version of an MCP server',
  mcpServer: 'An MCP server'
} as const

export type NetReason = keyof typeof NET_REASONS

export interface NetworkView {
  /** True when the switch is off: none of the requests above are sent. */
  offline: boolean
  /** Distinct reasons in flight, in the order the first of each started. */
  active: string[]
}

/** Shown when a click asks for something the switch is refusing. */
export const OFFLINE_MESSAGE =
  'Offline. Turn the network back on from the badge in the window.'
