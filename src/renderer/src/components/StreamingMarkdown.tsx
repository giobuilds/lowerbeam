import { useLayoutEffect, useRef } from 'react'
import { MarkdownStream } from '../api/markdown.js'

/**
 * A reply while it is being written. Only the blocks that changed are put in
 * the page again, usually the last one, so a long reply costs no more to
 * extend than a short one, and text above can be selected meanwhile.
 */
export function StreamingMarkdown({ source, onClick }: { source: string; onClick: React.MouseEventHandler<HTMLDivElement> }): React.JSX.Element {
  const ref = useRef<HTMLDivElement>(null)
  const drawn = useRef<{ stream: MarkdownStream; nodes: ChildNode[][] } | null>(null)

  useLayoutEffect(() => {
    const el = ref.current
    if (!el) return
    const { stream, nodes } = (drawn.current ??= { stream: new MarkdownStream(), nodes: [] })
    const { from, html } = stream.update(source)
    for (const block of nodes.splice(from)) for (const node of block) node.remove()
    for (const block of html) {
      const piece = document.createElement('template')
      // Sanitised by MarkdownStream; model output is never trusted raw.
      piece.innerHTML = block
      nodes.push([...piece.content.childNodes])
      el.append(piece.content)
    }
  }, [source])

  return <div ref={ref} className="markdown text-sm text-slate-100" onClick={onClick} />
}
