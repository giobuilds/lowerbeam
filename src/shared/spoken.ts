/**
 * Puts what was dictated where the cursor is, with the spaces someone would
 * have typed around it. What was selected there is replaced, as by typing.
 */
export function insertSpoken(text: string, from: number, to: number, spoken: string): { text: string; caret: number } {
  const before = text.slice(0, from)
  const after = text.slice(to)
  const words = spoken.trim()
  if (!words) return { text, caret: to }
  const opens = before === '' || /[\s([{"'“‘«/]$/.test(before)
  const closes = after === '' || /^[\s)\]}.,;:!?"'”’»/]/.test(after)
  const middle = `${opens ? '' : ' '}${words}${closes ? '' : ' '}`
  return { text: before + middle + after, caret: before.length + middle.length }
}
