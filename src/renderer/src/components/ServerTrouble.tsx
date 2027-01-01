import { useServerStore } from '../state/serverStore.js'
import { Problem } from './page.js'

/** That a model could not be started, or stopped by itself. */
export function ServerTrouble({ onWhy }: { onWhy: () => void }): React.JSX.Element | null {
  const error = useServerStore((s) => s.error)
  const crash = useServerStore((s) => (s.status?.phase === 'crashed' ? s.status.error : null))
  const clearError = useServerStore((s) => s.clearError)
  if (error) return <Problem onDismiss={clearError}>{error}</Problem>
  return crash ? <Problem onWhy={onWhy}>{crash}</Problem> : null
}
