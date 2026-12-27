import { hostOf } from '@shared/url.js'
import type { HeldLink } from '@shared/types.js'
import { useDialog } from './useDialog.js'

/** A link that was not opened, and why, with the choice to open it after all. */
export function HeldLinkDialog({ link, onClose }: { link: HeldLink; onClose: () => void }): React.JSX.Element {
  const panel = useDialog<HTMLDivElement>(onClose)
  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-6" onClick={onClose}>
      <div
        ref={panel}
        role="dialog"
        aria-modal="true"
        aria-label="Open this link?"
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-md rounded-lg border border-edge bg-panel p-4 text-xs text-slate-300"
      >
        <p>
          This link goes to <span className="font-mono text-amber-200">{hostOf(link.url)}</span>, which is {link.why}.
        </p>
        <p className="mt-2 text-muted">
          A page there is a router, a printer or a server on this computer, not the web. A link from a model or a page
          should not open one unasked.
        </p>
        <p className="mt-1 truncate font-mono text-[10px] text-muted" title={link.url}>
          {link.url}
        </p>
        <div className="mt-3 flex justify-end gap-2">
          <button type="button" autoFocus onClick={onClose} className="rounded bg-ink px-3 py-1 text-slate-200 hover:text-slate-100">
            Don’t open
          </button>
          <button
            type="button"
            onClick={() => {
              void window.llama.reader.openExternal(link.url).catch(() => {})
              onClose()
            }}
            className="rounded border border-edge px-3 py-1 text-muted hover:text-slate-200"
          >
            Open in your browser
          </button>
        </div>
      </div>
    </div>
  )
}
