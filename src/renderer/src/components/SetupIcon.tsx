export type SetupIconName = 'processor' | 'graphics' | 'memory' | 'model' | 'download' | 'check'

const LINES: Record<SetupIconName, string> = {
  processor: 'M6 6h12v12H6zM9 9h6v6H9zM9 3v3M15 3v3M9 18v3M15 18v3M3 9h3M3 15h3M18 9h3M18 15h3',
  graphics: 'M3 6h18v11H3zM7 17v3M17 17v3M10 8.5a3 3 0 1 0 0 6a3 3 0 1 0 0-6',
  memory: 'M3 7h18v9H3zM7 16v3M12 16v3M17 16v3M7 10v3M12 10v3M17 10v3',
  model: 'M12 3l8 4.5v9L12 21l-8-4.5v-9zM4 7.5l8 4.5 8-4.5M12 12v9',
  download: 'M12 4v11M7 10l5 5 5-5M5 20h14',
  check: 'M5 12l5 5 9-10'
}

/** The pictures of the setup. The words beside them say the same, so a screen reader is told nothing. */
export function SetupIcon({ name, className }: { name: SetupIconName; className: string }): React.JSX.Element {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" className={className}>
      <path d={LINES[name]} />
    </svg>
  )
}
