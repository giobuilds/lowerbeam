import { useServerStore } from '../state/serverStore.js'
import { BUTTON, Row } from './page.js'

/**
 * A binary that runs, reports a version and lists devices can still segfault on
 * its first compute kernel — every cheap check passes such a build. This loads
 * the model and generates real tokens, which is the only step that catches it,
 * and reports where it broke if it does.
 */
export function HealthCheck({ disabled }: { disabled: boolean }): React.JSX.Element {
  const health = useServerStore((s) => s.health)
  const running = useServerStore((s) => s.healthRunning)
  const run = useServerStore((s) => s.runHealthCheck)
  const broke = health?.steps.find((step) => !step.ok)

  return (
    <Row
      label="Test it"
      hint={
        !health ? 'Loads it and writes a few words.'
          : health.ok ? <span role="status" className="text-emerald-300">It works{health.tokensPerSecond ? `, ${health.tokensPerSecond.toFixed(0)} tokens a second` : ''}.</span>
            : <span role="alert" className="break-words text-rose-300">llama.cpp cannot run it{broke && ` (${broke.step}: ${broke.detail})`}. {health.error}</span>
      }
      title={health?.steps.map((step) => `${step.ok ? '✓' : '✕'} ${step.step}: ${step.detail} (${step.ms} ms)`).join('\n')}
    >
      <button type="button" onClick={() => void run()} disabled={disabled || running} title={disabled ? 'Stop the model first' : undefined} className={BUTTON}>{running ? 'Testing…' : 'Test'}</button>
    </Row>
  )
}
