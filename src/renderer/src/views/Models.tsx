import { useState } from 'react'
import { useDownloadStore } from '../state/downloadStore.js'
import { Engine } from '../components/Engine.js'
import { InstalledModels } from '../components/InstalledModels.js'
import { LocalApi } from '../components/LocalApi.js'
import { NextQuant } from '../components/NextQuant.js'
import { Fold, Page } from '../components/page.js'
import { ServerTrouble } from '../components/ServerTrouble.js'
import { SeveralModels } from '../components/SeveralModels.js'
import { DownloadJobs, FindModels } from './Downloads.js'
import { LogPane } from './LogPane.js'
import { ModelPage } from './ModelPage.js'

/** The models: which there are, where to get one, and what runs them. Each has a page of its own. */
export function Models({ log, onFlags }: {
  /** Someone wants to see why a model stopped. */
  log: boolean
  onFlags: () => void
}): React.JSX.Element {
  const [open, setOpen] = useState<string | null>(null)
  // How often the log was asked for. Each time it is shown first, and scrolled to.
  const [asked, setAsked] = useState(log ? 1 : 0)
  const showLog = (): void => {
    setOpen(null)
    setAsked(asked + 1)
  }
  const downloading = useDownloadStore((s) => s.jobs.length > 0)
  if (open) return <ModelPage key={open} path={open} onBack={() => setOpen(null)} onLog={showLog} onFlags={onFlags} />
  return (
    <Page title="Models">
      <ServerTrouble onWhy={showLog} />
      <NextQuant />
      <div className={`grid items-start gap-5 ${downloading ? 'lg:grid-cols-2' : ''}`}>
        <InstalledModels onOpen={setOpen} />
        {downloading && <DownloadJobs />}
      </div>
      <FindModels />
      <Engine />
      <Fold key={asked} title="Advanced" open={asked > 0}>
        {asked > 0 && <LogPane />}
        <SeveralModels />
        <LocalApi />
        {asked === 0 && <LogPane />}
      </Fold>
    </Page>
  )
}
