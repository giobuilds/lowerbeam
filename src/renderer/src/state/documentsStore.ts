import { create } from 'zustand'
import type { DocumentsView } from '@shared/types.js'

interface DocumentsStore {
  view: DocumentsView | null
  error: string | null

  choose: () => Promise<void>
  forget: () => Promise<void>
}

const asText = (err: unknown): string => (err instanceof Error ? err.message : String(err))

export const useDocumentsStore = create<DocumentsStore>((set) => {
  const from = async (ask: () => Promise<DocumentsView>): Promise<void> => {
    set({ error: null })
    try {
      set({ view: await ask() })
    } catch (err) {
      set({ error: asText(err) })
    }
  }
  return {
    view: null,
    error: null,
    choose: () => from(() => window.llama.documents.choose()),
    forget: () => from(() => window.llama.documents.forget())
  }
})

export interface PdfReader {
  read: (base64: string) => Promise<string[]>
  close: () => void
}

/**
 * Follow the folder, and read the PDFs in it for the app, one after the other.
 * `reader` is asked for with the first PDF: most people who chat have none.
 * `onFolder` is told when there is a folder where there was none, or none any
 * more: that is what puts the tool on the list of a chat.
 */
export function subscribeToDocuments(onFolder: () => void, reader: () => Promise<PdfReader>): () => void {
  let busy = false
  let more = false
  let ended = false

  const readPdfs = async (): Promise<void> => {
    more = true
    if (busy) return
    busy = true
    let pdfs: PdfReader | null = null
    try {
      while (more && !ended) {
        more = false
        for (let pdf = await window.llama.documents.nextPdf(); pdf && !ended; pdf = await window.llama.documents.nextPdf()) {
          let pages: string[] = []
          let problem: string | null = null
          try {
            pdfs ??= await reader()
            pages = await pdfs.read(pdf.data)
          } catch (err) {
            problem = asText(err)
          }
          await window.llama.documents.pdfText(pdf.file, pdf.stamp, pages, problem)
        }
      }
    } catch (err) {
      useDocumentsStore.setState({ error: asText(err) })
    } finally {
      busy = false
      pdfs?.close()
    }
  }

  let folder: string | null = null
  const take = (view: DocumentsView): void => {
    useDocumentsStore.setState({ view })
    if (Boolean(view.folder) !== Boolean(folder)) onFolder()
    folder = view.folder
    if (view.waiting > 0) void readPdfs()
  }
  const off = window.llama.documents.onChanged(take)
  void window.llama.documents.state().then(take, () => {})
  return () => {
    ended = true
    off()
  }
}
