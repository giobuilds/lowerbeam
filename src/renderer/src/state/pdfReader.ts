import type { PDFWorker } from 'pdfjs-dist'
import workerUrl from 'pdfjs-dist/legacy/build/pdf.worker.min.mjs?url'
import { pageText, type PdfRun } from '@shared/documents.js'

/** A book has fewer. More would keep the window busy for minutes. */
const MOST_PAGES = 3000
const LONGEST_MS = 120_000

let worker: PDFWorker | null = null

/**
 * The text of each page of a PDF, read by Mozilla's pdf.js in a thread of its
 * own.
 */
export async function read(base64: string): Promise<string[]> {
  const pdfjs = await import('pdfjs-dist/legacy/build/pdf.mjs')
  pdfjs.GlobalWorkerOptions.workerSrc = workerUrl
  worker ??= new pdfjs.PDFWorker()
  const data = Uint8Array.from(atob(base64), (c) => c.charCodeAt(0))
  // Only the text is wanted: no fonts are loaded, and nothing in the file is run.
  const loading = pdfjs.getDocument({ data, worker, disableFontFace: true, useSystemFonts: false, stopAtErrors: false, verbosity: 0 })
  let late = 0
  const tooLong = new Promise<never>((_, reject) => {
    late = window.setTimeout(() => reject(new Error('it takes too long to read')), LONGEST_MS)
  })
  const pages = async (): Promise<string[]> => {
    const file = await loading.promise
    const texts: string[] = []
    for (let number = 1; number <= Math.min(file.numPages, MOST_PAGES); number++) {
      const page = await file.getPage(number)
      const { items } = await page.getTextContent()
      texts.push(pageText(items.filter((item): item is (typeof item & PdfRun) => 'str' in item)))
      page.cleanup()
    }
    return texts
  }
  try {
    return await Promise.race([pages(), tooLong])
  } catch (err) {
    const { name, message } = err as Error
    throw new Error(name === 'PasswordException' ? 'it needs a password' : name === 'InvalidPDFException' ? 'it is damaged' : message)
  } finally {
    window.clearTimeout(late)
    void loading.destroy().catch(() => {})
  }
}

/** Let go of the thread, once there is nothing left to read. */
export function close(): void {
  worker?.destroy()
  worker = null
}
