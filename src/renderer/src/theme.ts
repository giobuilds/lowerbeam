import { resolveTheme, THEME_CHOICES, type ThemeChoice } from '@shared/theme.js'

/**
 * Paints the chosen theme onto <html data-theme>. index.css keys everything
 * off that attribute, so the choice takes effect at once and does not depend
 * on what the webview reports about the desktop.
 */

let choice: ThemeChoice = 'system'

function systemPrefersDark(): boolean {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return true
  return window.matchMedia('(prefers-color-scheme: dark)').matches
}

function paint(): void {
  document.documentElement.dataset.theme = resolveTheme(choice, systemPrefersDark())
}

/** Use `next` from now on and repaint. Called when the user picks a theme. */
export function applyTheme(next: ThemeChoice): void {
  choice = next
  paint()
}

/**
 * Paint dark straight away, so there is no flash of the wrong theme, then
 * adopt the saved choice and follow the desktop when it changes.
 */
export function startTheme(): void {
  paint()
  if (typeof window.matchMedia === 'function') {
    window.matchMedia('(prefers-color-scheme: dark)').addEventListener('change', paint)
  }
  void window.llama.settings
    .theme()
    .then((saved) => {
      if (THEME_CHOICES.includes(saved)) applyTheme(saved)
    })
    .catch(() => {})
}
