import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import {
  SHELL_INFO_COMMAND,
  bridgeCommand,
  bridgeEvent,
  unwrapBridge,
  type LlamaGuiApi,
  type ShellInfo,
  type Unsubscribe
} from '@shared/llamaApi.js'
import type { IpcResponse } from '@shared/types.js'

/**
 * `window.llama` when the page is running inside Tauri.
 *
 * Every method has a command name and every `on…` subscription has an event
 * name, both from `llamaApi.ts`, and every call goes to Rust. Nothing here
 * answers in Rust's place: an error, or a command the shell does not have,
 * reaches the page as an error. The mock is for a browser tab only.
 */

const runIdentities = new Map<string, string>()

export interface BridgeTransport {
  invoke: <T>(command: string, args: Record<string, unknown>) => Promise<T>
  listen: <T>(event: string, cb: (payload: T) => void) => Promise<() => void>
}

export interface TauriLlamaOptions {
  transport?: BridgeTransport
}

export function tauriTransport(): BridgeTransport {
  return {
    invoke: (command, args) => invoke(command, args),
    listen: async <T>(event: string, cb: (payload: T) => void) => {
      const unlisten: UnlistenFn = await listen<T>(event, (emitted) => {
        cb(emitted.payload)
      })
      return unlisten
    }
  }
}

export function createTauriLlama(options: TauriLlamaOptions = {}): LlamaGuiApi {
  const transport = options.transport ?? tauriTransport()

  async function cmd<T>(group: string, method: string, args: Record<string, unknown>): Promise<T> {
    return invokeBridge<T>(bridgeCommand(group, method), args)
  }

  async function invokeBridge<T>(command: string, args: Record<string, unknown>): Promise<T> {
    let res: unknown
    try {
      res = await transport.invoke<unknown>(command, args)
    } catch (err) {
      // Tauri rejects with a plain string, and the page reads `.message`.
      throw err instanceof Error ? err : new Error(typeof err === 'string' && err ? err : `The app could not run ${command}.`)
    }
    return unwrapBridge(asEnvelope<T>(res))
  }

  function on<T>(group: string, method: string, cb: (payload: T) => void): Unsubscribe {
    const event = bridgeEvent(group, method)
    let unlisten: Unsubscribe | null = null
    let dead = false
    // `listen` rejects when the shell cannot register the listener. The page
    // still gets a function back, and the console says what it will miss.
    void Promise.resolve()
      .then(() => transport.listen<T>(event, cb))
      .then(
        (off) => {
          if (dead) off()
          else unlisten = off
        },
        (err) => console.error(`Could not listen for ${event}:`, err)
      )
    return () => {
      dead = true
      unlisten?.()
      unlisten = null
    }
  }

  return {
    server: {
      status: () => cmd('server', 'status', {}),
      start: (config) => cmd('server', 'start', { config }),
      startRouter: (launch) => cmd('server', 'startRouter', { launch }),
      ensureModel: (id) => cmd('server', 'ensureModel', { id }),
      stop: () => cmd('server', 'stop', {}),
      lastDue: () => cmd('server', 'lastDue', {}),
      onStatus: (cb) => on('server', 'onStatus', cb)
    },
    logs: {
      since: (afterSeq) => cmd('logs', 'since', { afterSeq }),
      onChanged: (cb) => on('logs', 'onChanged', cb)
    },
    binary: {
      info: () => cmd('binary', 'info', {}),
      list: () => cmd('binary', 'list', {}),
      select: (path) => cmd('binary', 'select', { path }),
      healthCheck: (modelPath, gpuLayers) =>
        cmd('binary', 'healthCheck', { modelPath, gpuLayers }),
      devices: () => cmd('binary', 'devices', {})
    },
    gpu: {
      sensors: () => cmd('gpu', 'sensors', {})
    },
    setup: {
      state: () => cmd('setup', 'state', {}),
      done: () => cmd('setup', 'done', {})
    },
    dictation: {
      state: () => cmd('dictation', 'state', {}),
      start: () => cmd('dictation', 'start', {}),
      stop: () => cmd('dictation', 'stop', {}),
      cancel: () => cmd('dictation', 'cancel', {}),
      download: () => cmd('dictation', 'download', {}),
      cancelDownload: () => cmd('dictation', 'cancelDownload', {}),
      remove: () => cmd('dictation', 'remove', {}),
      onChanged: (cb) => on('dictation', 'onChanged', cb),
      onText: (cb) => on('dictation', 'onText', cb)
    },
    documents: {
      state: () => cmd('documents', 'state', {}),
      choose: () => cmd('documents', 'choose', {}),
      forget: () => cmd('documents', 'forget', {}),
      open: (file) => cmd('documents', 'open', { file }),
      nextPdf: () => cmd('documents', 'nextPdf', {}),
      pdfText: (file, stamp, pages, problem) => cmd('documents', 'pdfText', { file, stamp, pages, problem }),
      onChanged: (cb) => on('documents', 'onChanged', cb)
    },
    graphics: {
      state: () => cmd('graphics', 'state', {}),
      test: (modelPath) => cmd('graphics', 'test', { modelPath }),
      cancel: () => cmd('graphics', 'cancel', {}),
      use: (choice) => cmd('graphics', 'use', { choice }),
      onStep: (cb) => on('graphics', 'onStep', cb)
    },
    official: {
      managed: () => cmd('official', 'managed', {}),
      bundled: () => cmd('official', 'bundled', {}),
      install: (choice) => cmd('official', 'install', { choice }),
      cancel: () => cmd('official', 'cancel', {}),
      open: () => cmd('official', 'open', {}),
      remove: () => cmd('official', 'remove', {}),
      pick: () => cmd('official', 'pick', {}),
      onProgress: (cb) => on('official', 'onProgress', cb),
      update: () => cmd('official', 'update', {}),
      setUpdate: (choice) => cmd('official', 'setUpdate', { choice }),
      installUpdate: () => cmd('official', 'installUpdate', {}),
      restoreUpdate: () => cmd('official', 'restoreUpdate', {}),
      onUpdate: (cb) => on('official', 'onUpdate', cb)
    },
    models: {
      list: () => cmd('models', 'list', {}),
      rescan: () => cmd('models', 'rescan', {}),
      remove: (path) => cmd('models', 'remove', { path }),
      fit: (modelPath) => cmd('models', 'fit', { modelPath }),
      plan: (req) => cmd('models', 'plan', { req }),
      planRouter: (launch) => cmd('models', 'planRouter', { launch }),
      measureSpeculation: (config) =>
        cmd('models', 'measureSpeculation', { config }),
      onMeasureSpeculationProgress: (cb) => on('models', 'onMeasureSpeculationProgress', cb)
    },
    downloads: {
      search: (query, chatOnly) =>
        cmd('downloads', 'search', { query, chatOnly: chatOnly ?? true }),
      files: (repo) => cmd('downloads', 'files', { repo }),
      fit: (repo) => cmd('downloads', 'fit', { repo }),
      look: (repo) => cmd('downloads', 'look', { repo }),
      start: (repo, file, expectedBytes) =>
        cmd('downloads', 'start', { repo, file, expectedBytes }),
      cancel: (id) => cmd('downloads', 'cancel', { id }),
      forget: (id) => cmd('downloads', 'forget', { id }),
      clearFinished: () => cmd('downloads', 'clearFinished', {}),
      list: () => cmd('downloads', 'list', {}),
      onChanged: (cb) => on('downloads', 'onChanged', cb)
    },
    frame: {
      state: () => cmd('frame', 'state', {}),
      act: (action) => cmd('frame', 'act', { action }),
      setLook: (look) => cmd('frame', 'setLook', { look })
    },
    machine: {
      profile: () => cmd('machine', 'profile', {})
    },
    bench: {
      start: (request) => cmd('bench', 'start', { request }),
      cancel: () => cmd('bench', 'cancel', {}),
      state: () => cmd('bench', 'state', {}),
      onChanged: (cb) => on('bench', 'onChanged', cb)
    },
    profiles: {
      get: (modelPath) => cmd('profiles', 'get', { modelPath }),
      list: () => cmd('profiles', 'list', {}),
      forget: (modelPath) => cmd('profiles', 'forget', { modelPath }),
      shared: () => cmd('profiles', 'shared', {}),
      confirm: () => cmd('profiles', 'confirm', {})
    },
    app: {
      about: async () => {
        const base = await cmd<Awaited<ReturnType<LlamaGuiApi['app']['about']>>>('app', 'about', {})
        const shell = await invokeBridge<ShellInfo>(SHELL_INFO_COMMAND, {})
        return { ...base, version: shell.version, electron: `Tauri ${shell.tauri}`, chrome: shell.webview }
      }
    },
    update: {
      state: () => cmd('update', 'state', {}),
      check: () => cmd('update', 'check', {}),
      setEnabled: (on) => cmd('update', 'setEnabled', { on }),
      onChanged: (cb) => on('update', 'onChanged', cb)
    },
    slots: {
      prepare: (conversationId) =>
        cmd('slots', 'prepare', { conversationId }),
      leave: (conversationId, tokens) =>
        cmd('slots', 'leave', { conversationId, tokens }),
      report: (conversationId, cacheTokens) =>
        cmd('slots', 'report', { conversationId, cacheTokens })
    },
    data: {
      usage: () => cmd('data', 'usage', {}),
      deleteRuns: () => cmd('data', 'deleteRuns', {}),
      deleteConversations: () =>
        cmd('data', 'deleteConversations', {}),
      deleteAll: () => cmd('data', 'deleteAll', {}),
      erased: () => cmd('data', 'erased', {}),
      setRetention: (days) => cmd('data', 'setRetention', { days })
    },
    coding: {
      pickProject: () => cmd('coding', 'pickProject', {}),
      pickReadRoot: () => cmd('coding', 'pickReadRoot', {}),
      start: async (req) => {
        const ticket = await cmd<
          | { run: Awaited<ReturnType<LlamaGuiApi['coding']['start']>>; identity: string }
          | Awaited<ReturnType<LlamaGuiApi['coding']['start']>>
        >('coding', 'start', { req })
        if (ticket && typeof ticket === 'object' && ticket !== null && 'run' in ticket) {
          if (ticket.identity) runIdentities.set(ticket.run.id, ticket.identity)
          return ticket.run
        }
        return ticket
      },
      cancel: (runId) =>
        cmd('coding', 'cancel', { runId, identity: runIdentities.get(runId) ?? null }),
      compact: (runId) =>
        cmd('coding', 'compact', { runId, identity: runIdentities.get(runId) ?? null }),
      decide: (runId, approval, allow) =>
        cmd('coding', 'decide', { runId, identity: runIdentities.get(runId) ?? null, approval, allow }),
      list: async () => {
        const listed = await cmd<{
          runs: Awaited<ReturnType<LlamaGuiApi['coding']['list']>>['runs']
          lastProject: string | null
          identities?: Record<string, string>
        }>('coding', 'list', {})
        for (const [id, identity] of Object.entries(listed?.identities ?? {})) runIdentities.set(id, identity)
        return { runs: listed?.runs ?? [], lastProject: listed?.lastProject ?? null }
      },
      get: (runId) =>
        cmd('coding', 'get', { runId, identity: runIdentities.get(runId) ?? null }),
      changes: (runId) =>
        cmd('coding', 'changes', { runId, identity: runIdentities.get(runId) ?? null }),
      apply: (runId, options) =>
        cmd(
          'coding',
          'apply',
          { runId, identity: runIdentities.get(runId) ?? null, options: options ?? {} }),
      git: (runId) =>
        cmd('coding', 'git', { runId, identity: runIdentities.get(runId) ?? null }),
      undo: (runId) =>
        cmd('coding', 'undo', { runId, identity: runIdentities.get(runId) ?? null }),
      discard: (runId) =>
        cmd('coding', 'discard', { runId, identity: runIdentities.get(runId) ?? null }),
      remove: async (runId) => {
        const result = await cmd<null>(
          'coding',
          'remove',
          { runId, identity: runIdentities.get(runId) ?? null })
        runIdentities.delete(runId)
        return result
      },
      sandbox: () => cmd('coding', 'sandbox', {}),
      capability: (model) =>
        cmd('coding', 'capability', { model: model ?? null }),
      capabilityOf: (modelPath) =>
        cmd('coding', 'capabilityOf', { modelPath }),
      evidence: (runId) =>
        cmd('coding', 'evidence', { runId, identity: runIdentities.get(runId) ?? null }),
      checkBaseline: (runId) =>
        cmd('coding', 'checkBaseline', { runId, identity: runIdentities.get(runId) ?? null }),
      measure: (model) => cmd('coding', 'measure', { model: model ?? null }),
      cancelMeasure: () => cmd('coding', 'cancelMeasure', {}),
      measureState: () => cmd('coding', 'measureState', {}),
      onMeasure: (cb) => on('coding', 'onMeasure', cb),
      onEvent: (cb) => on('coding', 'onEvent', cb),
      onRunsChanged: (cb) => on('coding', 'onRunsChanged', cb)
    },
    reader: {
      open: (url) => cmd('reader', 'open', { url }),
      openExternal: (url) => cmd('reader', 'openExternal', { url })
    },
    mcp: {
      list: () => cmd('mcp', 'list', {}),
      save: (servers) => cmd('mcp', 'save', { servers }),
      checkUpdate: (id) => cmd('mcp', 'checkUpdate', { id }),
      update: (id, version) => cmd('mcp', 'update', { id, version }),
      onChanged: (cb) => on('mcp', 'onChanged', cb)
    },
    search: {
      getBackend: () => cmd('search', 'getBackend', {}),
      setBackend: (url) => cmd('search', 'setBackend', { url })
    },
    tools: {
      list: () => cmd('tools', 'list', {}),
      run: (name, args, confirmed) =>
        cmd('tools', 'run', { name, args, confirmed: confirmed ?? false })
    },
    chat: {
      list: () => cmd('chat', 'list', {}),
      get: (id) => cmd('chat', 'get', { id }),
      create: (systemPrompt, tools) =>
        cmd('chat', 'create', { systemPrompt: systemPrompt ?? '', tools: tools ?? [] }),
      save: (conversation) => cmd('chat', 'save', { conversation }),
      remove: (id) => cmd('chat', 'remove', { id }),
      search: (query) => cmd('chat', 'search', { query }),
      export: (id, format) => cmd('chat', 'export', { id, format }),
      ask: (request) => cmd('chat', 'ask', { request }),
      saveFile: (name, content) => cmd('chat', 'saveFile', { name, content }),
      savePdf: (name, html) => cmd('chat', 'savePdf', { name, html })
    },
    localApi: {
      get: () => cmd('localApi', 'get', {}),
      set: (api) => cmd('localApi', 'set', { api }),
      lanAddresses: () => cmd('localApi', 'lanAddresses', {})
    },
    presets: {
      list: () => cmd('presets', 'list', {}),
      save: (presets) => cmd('presets', 'save', { presets })
    },
    settings: {
      theme: () => cmd('settings', 'theme', {}),
      setTheme: (theme) => cmd('settings', 'setTheme', { theme }),
      memory: () => cmd('settings', 'memory', {}),
      setMemory: (notes) => cmd('settings', 'setMemory', { notes }),
      startLast: () => cmd('settings', 'startLast', {}),
      setStartLast: (on) => cmd('settings', 'setStartLast', { on }),
      effort: () => cmd('settings', 'effort', {}),
      setEffort: (effort) => cmd('settings', 'setEffort', { effort })
    },
    network: {
      get: () => cmd('network', 'get', {}),
      setOffline: (offline) => cmd('network', 'setOffline', { offline }),
      onChanged: (cb) => on('network', 'onChanged', cb)
    },
    dialog: {
      pickModelFile: () => cmd('dialog', 'pickModelFile', {}),
      pickModelDir: () => cmd('dialog', 'pickModelDir', {})
    }
  }
}

function asEnvelope<T>(res: unknown): IpcResponse<T> {
  if (res && typeof res === 'object' && 'ok' in res) {
    const record = res as { ok: unknown; value?: T; error?: unknown }
    if (record.ok === true && 'value' in record) return { ok: true, value: record.value as T }
    if (record.ok === false && typeof record.error === 'string') return { ok: false, error: record.error }
  }
  throw new Error('Bridge response is missing the ok envelope.')
}
