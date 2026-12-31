import { useDialog } from './useDialog.js'

/** Offline help: explain the choices without putting a manual in the composer. */
export function CodingHelp({ onClose }: { onClose: () => void }): React.JSX.Element {
  const dialog = useDialog<HTMLDivElement>(onClose)
  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-6" onClick={onClose}>
      <div ref={dialog} role="dialog" aria-modal="true" aria-labelledby="coding-help-title" tabIndex={-1}
        onClick={(event) => event.stopPropagation()}
        className="flex max-h-full w-full max-w-2xl flex-col overflow-hidden rounded-lg border border-edge bg-panel">
        <header className="flex items-center justify-between border-b border-edge px-4 py-3">
          <h2 id="coding-help-title" className="text-sm font-semibold">Coding guide</h2>
          <button type="button" onClick={onClose} className="rounded px-2 py-1 text-xs text-muted hover:text-slate-200">Close</button>
        </header>
        <div className="space-y-4 overflow-y-auto p-4 text-xs leading-relaxed text-muted">
          <section>
            <h3 className="mb-1 font-semibold text-slate-100">Working in a project</h3>
            <p>Choose a folder and ask a question. Follow-ups stay in the same conversation, and a bounded portion of earlier prompts and answers is sent on the next turn. Start a new conversation for a separate task. Run journals remain readable when you return to a project. Click a project heading in the sidebar to hide or reveal its conversations without closing your current conversation.</p>
          </section>
          <section>
            <h3 className="mb-1 font-semibold text-slate-100">Modes and permissions</h3>
            <dl className="space-y-1">
              <div><dt className="inline font-medium text-slate-200">Inspect:</dt> <dd className="inline">read, list and search the project only. Nothing is changed.</dd></div>
              <div><dt className="inline font-medium text-slate-200">Edit in a copy:</dt> <dd className="inline">create or edit files in an isolated copy. Review the diff and Apply explicitly.</dd></div>
              <div><dt className="inline font-medium text-slate-200">Edit and run:</dt> <dd className="inline">also run commands and tests in the sandbox, where supported. Review changes before another editing turn.</dd></div>
              <div><dt className="inline font-medium text-slate-200">Extra read folders:</dt> <dd className="inline">explicitly grant read-only access beyond the project.</dd></div>
              <div><dt className="inline font-medium text-slate-200">Allow network:</dt> <dd className="inline">allow sandboxed commands to access the network. Off unless you grant it.</dd></div>
              <div><dt className="inline font-medium text-slate-200">Allow dependency installs:</dt> <dd className="inline">allow dependencies to be installed in the isolated copy, never directly into your project. Fetching packages may also require network access.</dd></div>
              <div><dt className="inline font-medium text-slate-200">MCP servers:</dt> <dd className="inline">under Tools you choose which modes a server is offered in. The run pauses before a call to an online service, or to a program that runs outside the sandbox, has internet access or can change a folder of yours. It shows what will be sent, and you allow it or not. Undo cannot take back what such a call did. A server in the sandbox with none of those runs without asking. It sees the copy, or the project read only in Inspect, and starts fresh in each run.</dd></div>
            </dl>
          </section>
          <section>
            <h3 className="mb-1 font-semibold text-slate-100">Context and compaction</h3>
            <p>The header meter shows the latest measured input plus output tokens and the context limit for that model slot. Open it to see per-turn totals. Repeated prompt processing counts toward totals, not context occupancy; a missing server reading is shown as unknown. The measurement updates after a model response, not token by token.</p>
            <p className="mt-2"><span className="font-medium text-slate-200">Project map:</span> provides a ranked outline of relevant project files and an extra lookup tool. It can help a model navigate unfamiliar code but consumes some context.</p>
            <p className="mt-2"><span className="font-medium text-slate-200">Automatic compaction (snapshot):</span> when enabled, asks the model to replace earlier rounds of a single coding turn with a checked account of the work. It preserves the current task and journal; if the snapshot fails its checks, the original rounds remain. Trigger is the share of the window at which compaction is attempted. Keep is the newest share of rounds retained. This is different from Chat's manual conversation compaction.</p>
            <p className="mt-2"><span className="font-medium text-slate-200">Compact now:</span> in the context readout, while a task is running. It does the same once, before the model's next step, also when automatic compaction is off.</p>
          </section>
          <section>
            <h3 className="mb-1 font-semibold text-slate-100">Model capability</h3>
            <p>Measure this model runs nine local coding tasks to see which modes the model can handle on your machine. It is optional and takes several minutes. A refused mode remains unavailable; unmeasured does not mean it has passed or failed. Detailed results are in Coding settings.</p>
          </section>
        </div>
      </div>
    </div>
  )
}
