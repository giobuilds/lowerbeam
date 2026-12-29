/**
 * Files a model writes in a chat.
 *
 * A file is the arguments of the `create_file` call that made it: it lives in
 * the chat, goes with it, and reaches the disk only when the person downloads
 * it and picks where. So nothing here, and nothing the model does, writes
 * anywhere.
 */
import { parentName } from './paths.js'
import type { ToolCallView } from './types.js'

export const CREATE_FILE = 'create_file'

export interface ChatFile {
  name: string
  content: string
}

/** Names that are right without an extension. */
const BARE_NAMES = /^(makefile|dockerfile|containerfile|justfile|readme|license|licence|changelog|copying)$/i

/**
 * The file name a model gave, as a name and nothing more: no folders, no
 * leading dots, no characters a file manager or a save dialog trips over.
 */
export function safeFileName(raw: string): string {
  const base = raw.split(/[\\/]/).filter((part) => part.trim()).pop() ?? ''
  const clean = base
    // eslint-disable-next-line no-control-regex
    .replace(/[\u0000-\u001f\u007f\u202a-\u202e\u2066-\u2069?%*:|"<>]/g, ' ')
    .replace(/\s+/g, ' ')
    .trim()
    .replace(/^\.+/, '')
    .trim()
  if (!clean) return 'document.md'
  const dot = clean.lastIndexOf('.')
  const extension = dot > 0 ? clean.slice(dot).slice(0, 16) : BARE_NAMES.test(clean) ? '' : '.md'
  const stem = dot > 0 ? clean.slice(0, dot) : clean
  return [...stem].slice(0, 80).join('').trim() + extension
}

/** The file a call made, or null when it made none. */
export function chatFile(call: Pick<ToolCallView, 'name' | 'argumentsJson' | 'ok'>): ChatFile | null {
  if (call.name !== CREATE_FILE || call.ok !== true) return null
  try {
    const args = JSON.parse(call.argumentsJson) as Record<string, unknown>
    if (typeof args['name'] !== 'string' || typeof args['content'] !== 'string') return null
    return { name: safeFileName(args['name']), content: args['content'] }
  } catch {
    return null
  }
}

/** A name for a reply saved as it is: its first heading, or its first words. */
export function replyFileName(content: string): string {
  const lines = content.split('\n').map((line) => line.trim())
  const line = lines.find((l) => /^#{1,6}\s+\S/.test(l)) ?? lines.find((l) => /[\p{L}\p{N}]/u.test(l)) ?? ''
  const words = line.replace(/[^\p{L}\p{N}\s-]/gu, ' ').trim().split(/\s+/).filter(Boolean).slice(0, 8)
  return words.length ? safeFileName(`${words.join(' ')}.md`) : 'reply.md'
}

/** Whether the text is Markdown. A PDF's is, until it is downloaded. */
export function isMarkdown(name: string): boolean {
  return /\.(md|markdown|pdf)$/i.test(name)
}

export function isPdf(name: string): boolean {
  return /\.pdf$/i.test(name)
}

/** The name of a Markdown file's PDF. */
export function pdfName(name: string): string {
  return name.replace(/\.[^.]+$/, '') + '.pdf'
}

/** Where a file went, in a few words: the folder it is in. */
export function savedNote(path: string): string {
  const folder = parentName(path)
  return folder ? `Saved to ${folder}` : 'Saved'
}

export function fileSize(content: string): string {
  const bytes = new TextEncoder().encode(content).length
  return bytes < 1024 ? `${bytes} B` : `${(bytes / 1024).toFixed(1)} KB`
}
