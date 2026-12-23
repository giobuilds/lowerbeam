/** Open dialogs, most recent last. Every dialog listens on `document`, so only the top one acts on a key. */
const open: object[] = []

export interface OpenDialog {
  isTop: () => boolean
  close: () => void
}

export function openDialog(): OpenDialog {
  const self = {}
  open.push(self)
  return {
    isTop: () => open[open.length - 1] === self,
    close: () => {
      const at = open.indexOf(self)
      if (at >= 0) open.splice(at, 1)
    }
  }
}
