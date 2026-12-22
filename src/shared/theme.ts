/** Window colours: the desktop's, or a choice kept with the app's settings. */
export const THEME_CHOICES = ['system', 'light', 'dark'] as const

export type ThemeChoice = (typeof THEME_CHOICES)[number]

/** What actually gets painted. */
export type ResolvedTheme = 'light' | 'dark'

/** "Follow the system" is the only choice that depends on the desktop. */
export function resolveTheme(choice: ThemeChoice, systemPrefersDark: boolean): ResolvedTheme {
  if (choice === 'light') return 'light'
  if (choice === 'dark') return 'dark'
  return systemPrefersDark ? 'dark' : 'light'
}
