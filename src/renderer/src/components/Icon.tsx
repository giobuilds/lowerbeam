const LINES = {
  chat: 'M4 5h16v11H9l-5 4z',
  work: 'M3 7h18v13H3zM9 7V4h6v3',
  models: 'M12 3l8 4.5v9L12 21l-8-4.5v-9zM4 7.5l8 4.5 8-4.5M12 12v9',
  tools: 'M4 5h16v14H4zM7 9l3 3-3 3M12 15h5',
  settings: 'M4 7h10M18 7h2M4 17h4M12 17h8M14 7a2 2 0 1 0 4 0a2 2 0 1 0-4 0M8 17a2 2 0 1 0 4 0a2 2 0 1 0-4 0',
  pen: 'M4 20l4-1L19 8l-3-3L5 16zM14 7l3 3',
  plus: 'M12 5v14M5 12h14',
  search: 'M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM20 20l-4-4',
  folder: 'M3 6h6l2 2h10v11H3z',
  trash: 'M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13',
  mic: 'M12 3a3 3 0 0 0-3 3v6a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3zM5 11a7 7 0 0 0 14 0M12 18v3',
  send: 'M12 19V5M6 11l6-6 6 6',
  stop: 'M7 7h10v10H7z',
  check: 'M5 12l5 5 9-10',
  eye: 'M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12zM12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6',
  play: 'M7 5l12 7-12 7z',
  copy: 'M9 9h11v11H9zM5 15H4V4h11v1',
  retry: 'M20 12a8 8 0 1 1-2.3-5.7M20 4v5h-5',
  flag: 'M5 21V4M5 4h12l-2 4 2 4H5',
  more: 'M5 12h.01M12 12h.01M19 12h.01',
  menu: 'M5 7h14M5 12h14M5 17h14',
  column: 'M4 5h16v14H4zM10 5v14',
  file: 'M6 3h8l4 4v14H6zM14 3v4h4',
  brain: 'M9 4a3 3 0 0 0-3 3 3 3 0 0 0-2 5 3 3 0 0 0 2 5 3 3 0 0 0 3 3 3 3 0 0 0 3-2V6a3 3 0 0 0-3-2zM15 4a3 3 0 0 1 3 3 3 3 0 0 1 2 5 3 3 0 0 1-2 5 3 3 0 0 1-3 3',
  summarise: 'M5 6h14M5 10h14M5 14h9M5 18h6',
  bulb: 'M9 18h6M10 21h4M12 3a6 6 0 0 0-3.5 10.9c.6.5.9 1.2 1 2.1h5c.1-.9.4-1.6 1-2.1A6 6 0 0 0 12 3z',
  code: 'M8 7l-5 5 5 5M16 7l5 5-5 5',
  image: 'M4 5h16v14H4zM4 16l5-5 4 4 3-3 4 4M13.5 9a1.5 1.5 0 1 0 3 0a1.5 1.5 0 1 0-3 0',
  globe: 'M3 12a9 9 0 1 0 18 0a9 9 0 1 0-18 0M3 12h18M12 3c3 3.5 3 14.5 0 18M12 3c-3 3.5-3 14.5 0 18',
  clock: 'M3 12a9 9 0 1 0 18 0a9 9 0 1 0-18 0M12 7v5l3 2',
  sum: 'M5 3h14v18H5zM8 7h8M8 12h.01M12 12h.01M16 12h.01M8 16h.01M12 16h.01M16 16h.01',
  download: 'M12 4v11M7 11l5 5 5-5M5 20h14',
  lock: 'M6 11h12v9H6zM8.5 11V8a3.5 3.5 0 0 1 7 0v3',
  close: 'M6 6l12 12M18 6L6 18',
  back: 'M15 5l-7 7 7 7',
  open: 'M6 9l6 6 6-6',
  closed: 'M9 6l6 6-6 6'
}

export type IconName = keyof typeof LINES

/** A line drawing. The words or the label beside it say what it is, so a screen reader is told nothing. */
export function Icon({ name, className = 'size-4' }: { name: IconName; className?: string }): React.JSX.Element {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" className={`shrink-0 ${className}`}>
      <path d={LINES[name]} />
    </svg>
  )
}
