/** How the rows and the small buttons of the column on the left look. */
export const ROW = 'flex h-8.5 min-w-0 flex-1 items-center gap-2.5 rounded-md px-2.5 text-left text-[13px]'
export const ICON_BUTTON = 'grid size-8 shrink-0 place-items-center rounded-md text-muted hover:bg-hover hover:text-text disabled:opacity-40'
export const LABEL = 'px-2.5 pb-1 pt-3 text-[11px] font-semibold text-muted'

export const row = (current: boolean): string => `${ROW} ${current ? 'bg-raised font-semibold text-text' : 'text-muted hover:bg-hover hover:text-text'}`
