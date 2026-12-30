/**
 * The Copy button of a code block. The blocks are rendered as HTML, so their
 * buttons cannot carry React handlers: whatever shows markdown gives this to
 * its container, and one listener handles them all. The source text travels in
 * a data attribute, so the un-highlighted original is what gets copied.
 */
export function copyCode(e: React.MouseEvent<HTMLElement>): void {
  const button = (e.target as HTMLElement).closest('.code-copy')
  const encoded = button?.closest('.code-block')?.getAttribute('data-code')
  if (!button || !encoded) return
  void navigator.clipboard.writeText(decodeURIComponent(encoded))
  button.textContent = 'Copied'
  setTimeout(() => {
    button.textContent = 'Copy'
  }, 1200)
}
