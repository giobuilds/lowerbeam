import assert from 'node:assert/strict'
import { openDialog } from '../../src/renderer/src/components/dialogStack.js'

let n = 0
const ok = (m: string) => {
  n++
  console.log('  ok', m)
}

console.log('stacked dialogs')
{
  // Each dialog listens on the document, as useDialog does.
  const doc = new EventTarget()
  const closed: string[] = []
  const show = (name: string) => {
    const dialog = openDialog()
    const onKey = (): void => {
      if (!dialog.isTop()) return
      closed.push(name)
      doc.removeEventListener('keydown', onKey)
      dialog.close()
    }
    doc.addEventListener('keydown', onKey)
  }
  show('settings')
  show('about')
  doc.dispatchEvent(new Event('keydown'))
  assert.deepEqual(closed, ['about'])
  ok('one Escape closes only the top dialog')
  doc.dispatchEvent(new Event('keydown'))
  assert.deepEqual(closed, ['about', 'settings'])
  ok('the next one closes the dialog beneath')
}
{
  const below = openDialog()
  const above = openDialog()
  below.close()
  assert.equal(above.isTop(), true)
  above.close()
  above.close()
  const fresh = openDialog()
  assert.equal(fresh.isTop(), true)
  fresh.close()
  ok('closing out of order, or twice, leaves the stack right')
}

console.log(`\n${n} assertions passed`)
