/** What is written above a model's reasoning: how long it thought, once that is known. */
export function thoughtLabel(ms: number | undefined, thinking: boolean): string {
  if (thinking) return 'Thinking…'
  if (!ms) return 'Thought'
  const seconds = Math.max(1, Math.round(ms / 1000))
  if (seconds < 60) return `Thought for ${seconds} s`
  const rest = seconds % 60
  return `Thought for ${Math.floor(seconds / 60)} min${rest ? ` ${rest} s` : ''}`
}
