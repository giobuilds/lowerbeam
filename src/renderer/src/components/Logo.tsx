import picture from '../assets/logo.png'

/**
 * The logo: `brand/icon.png`, cut to its edges and made smaller. Its outline is
 * too thin to see at the size of a word, so it is drawn over it.
 */
export function Logo({ className }: { className: string }): React.JSX.Element {
  return (
    <svg viewBox="366 106 682 1148" aria-hidden="true" className={`overflow-visible ${className}`}>
      <image href={picture} x="366" y="106" width="682" height="1148" />
      <path
        d="M371 109H667L805 248V766H1042V1247H557L481 1169H371Z"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.5"
        vectorEffect="non-scaling-stroke"
      />
    </svg>
  )
}
