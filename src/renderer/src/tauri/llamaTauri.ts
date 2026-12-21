import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import {
  SHELL_INFO_COMMAND,
  bridgeCommand,
  bridgeEvent,
  isUnimplementedCommand,
  unwrapBridge,
  type LlamaGuiApi,
  type ShellInfo,
  type Unsubscribe
} from '@shared/llamaApi.js'
import type { IpcResponse } from '@shared/types.js'
import { createLlamaMock } from './llamaMock.js'

/**
 * `window.llama` when the page is running inside Tauri.
 *
 * Every method has a command name and every `on…` subscription has an event
 * name, both from `llamaApi.ts`. Rust registers `shell_info`, the Phase 2
 * settings commands, the Phase 3 server, hardware, planner, and official
 * llama.cpp commands, and the Phase 4 model-library, Hugging Face, and
 * conversation commands. Anything else is answered by the mock, without calling
 * `invoke`, so a missing command never shows up as a console or stderr error.
 * `app.about` also calls `shell_info`.
 */

/** Commands the running shell has registered. */
export const LIVE_TAURI_COMMANDS: ReadonlySet<string> = new Set([
  SHELL_INFO_COMMAND,
  'settings_theme',
  'settings_set_theme',
  'network_get',
  'network_set_offline',
  'profiles_get',
  'profiles_list',
  'profiles_forget',
  'app_about',
  'server_status',
  'server_start',
  'server_start_router',
  'server_ensure_model',
  'server_stop',
  'logs_since',
  'binary_info',
  'binary_list',
  'binary_select',
  'binary_health_check',
  'binary_devices',
  'gpu_sensors',
  'official_managed',
  'official_install',
  'official_cancel',
  'official_open',
  'official_remove',
  'official_pick',
  'models_list',
  'models_rescan',
  'models_fit',
  'models_plan',
  'models_plan_router',
  'models_remove',
  'machine_profile',
  'downloads_search',
  'downloads_files',
  'downloads_fit',
  'downloads_start',
  'downloads_cancel',
  'downloads_forget',
  'downloads_clear_finished',
  'downloads_list',
  'chat_list',
  'chat_get',
  'chat_create',
  'chat_save',
  'chat_remove',
  'chat_search',
  'chat_export'
])

export interface BridgeTransport {
  invoke: <T>(command: string, args: Record<string, unknown>) => Promise<T>
  listen: <T>(event: string, cb: (payload: T) => void) => Promise<() => void>
}

export interface TauriLlamaOptions {
  transport?: BridgeTransport
  /** When omitted, the commands in `LIVE_TAURI_COMMANDS` are invoked; every other call uses the mock. */
  live?: ReadonlySet<string>
  fallback?: LlamaGuiApi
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
  const fallback = options.fallback ?? createLlamaMock()
  const live = options.live ?? LIVE_TAURI_COMMANDS
  const transport = options.transport ?? tauriTransport()

  async function cmd<T>(
    group: string,
    method: string,
    args: Record<string, unknown>,
    mock: () => Promise<T>
  ): Promise<T> {
    const command = bridgeCommand(group, method)
    if (!live.has(command)) return mock()
    try {
      const res = await transport.invoke<unknown>(command, args)
      return unwrapBridge(asEnvelope<T>(res))
    } catch (err) {
      if (isUnimplementedCommand(err)) return mock()
      throw err
    }
  }

  function on<T>(group: string, method: string, cb: (payload: T) => void): Unsubscribe {
    const event = bridgeEvent(group, method)
    let unlisten: Unsubscribe | null = null
    let dead = false
    // `listen` rejects when the shell cannot register the listener. The page
    // still gets a function back, the same shape as the mock's no-op.
    void Promise.resolve()
      .then(() => transport.listen<T>(event, cb))
      .then(
        (off) => {
          if (dead) off()
          else unlisten = off
        },
        () => {}
      )
    return () => {
      dead = true
      unlisten?.()
      unlisten = null
    }
  }

  return {
    server: {
      status: () => cmd('server', 'status', {}, () => fallback.server.status()),
      start: (config) => cmd('server', 'start', { config }, () => fallback.server.start(config)),
      startRouter: (launch) => cmd('server', 'startRouter', { launch }, () => fallback.server.startRouter(launch)),
      ensureModel: (id) => cmd('server', 'ensureModel', { id }, () => fallback.server.ensureModel(id)),
      stop: () => cmd('server', 'stop', {}, () => fallback.server.stop()),
      onStatus: (cb) => on('server', 'onStatus', cb)
    },
    logs: {
      since: (afterSeq) => cmd('logs', 'since', { afterSeq }, () => fallback.logs.since(afterSeq)),
      onChanged: (cb) => on('logs', 'onChanged', cb)
    },
    binary: {
      info: () => cmd('binary', 'info', {}, () => fallback.binary.info()),
      list: () => cmd('binary', 'list', {}, () => fallback.binary.list()),
      select: (path) => cmd('binary', 'select', { path }, () => fallback.binary.select(path)),
      healthCheck: (modelPath, gpuLayers) =>
        cmd('binary', 'healthCheck', { modelPath, gpuLayers }, () => fallback.binary.healthCheck(modelPath, gpuLayers)),
      devices: () => cmd('binary', 'devices', {}, () => fallback.binary.devices())
    },
    gpu: {
      sensors: () => cmd('gpu', 'sensors', {}, () => fallback.gpu.sensors())
    },
    official: {
      managed: () => cmd('official', 'managed', {}, () => fallback.official.managed()),
      install: (choice) => cmd('official', 'install', { choice }, () => fallback.official.install(choice)),
      cancel: () => cmd('official', 'cancel', {}, () => fallback.official.cancel()),
      open: () => cmd('official', 'open', {}, () => fallback.official.open()),
      remove: () => cmd('official', 'remove', {}, () => fallback.official.remove()),
      pick: () => cmd('official', 'pick', {}, () => fallback.official.pick()),
      onProgress: (cb) => on('official', 'onProgress', cb),
      update: () => cmd('official', 'update', {}, () => fallback.official.update()),
      setUpdate: (choice) => cmd('official', 'setUpdate', { choice }, () => fallback.official.setUpdate(choice)),
      installUpdate: () => cmd('official', 'installUpdate', {}, () => fallback.official.installUpdate()),
      restoreUpdate: () => cmd('official', 'restoreUpdate', {}, () => fallback.official.restoreUpdate()),
      onUpdate: (cb) => on('official', 'onUpdate', cb)
    },
    models: {
      list: () => cmd('models', 'list', {}, () => fallback.models.list()),
      rescan: () => cmd('models', 'rescan', {}, () => fallback.models.rescan()),
      remove: (path) => cmd('models', 'remove', { path }, () => fallback.models.remove(path)),
      fit: (modelPath) => cmd('models', 'fit', { modelPath }, () => fallback.models.fit(modelPath)),
      plan: (req) => cmd('models', 'plan', { req }, () => fallback.models.plan(req)),
      planRouter: (launch) => cmd('models', 'planRouter', { launch }, () => fallback.models.planRouter(launch)),
      measureSpeculation: (config) =>
        cmd('models', 'measureSpeculation', { config }, () => fallback.models.measureSpeculation(config)),
      onMeasureSpeculationProgress: (cb) => on('models', 'onMeasureSpeculationProgress', cb)
    },
    downloads: {
      search: (query, chatOnly) =>
        cmd('downloads', 'search', { query, chatOnly: chatOnly ?? true }, () => fallback.downloads.search(query, chatOnly)),
      files: (repo) => cmd('downloads', 'files', { repo }, () => fallback.downloads.files(repo)),
      fit: (repo) => cmd('downloads', 'fit', { repo }, () => fallback.downloads.fit(repo)),
      start: (repo, file, expectedBytes) =>
        cmd('downloads', 'start', { repo, file, expectedBytes }, () => fallback.downloads.start(repo, file, expectedBytes)),
      cancel: (id) => cmd('downloads', 'cancel', { id }, () => fallback.downloads.cancel(id)),
      forget: (id) => cmd('downloads', 'forget', { id }, () => fallback.downloads.forget(id)),
      clearFinished: () => cmd('downloads', 'clearFinished', {}, () => fallback.downloads.clearFinished()),
      list: () => cmd('downloads', 'list', {}, () => fallback.downloads.list()),
      onChanged: (cb) => on('downloads', 'onChanged', cb)
    },
    contextMenu: {
      onShow: (cb) => on('contextMenu', 'onShow', cb),
      send: (command) => {
        void cmd('contextMenu', 'send', { command }, async () => {
          fallback.contextMenu.send(command)
        }).catch(() => {})
      }
    },
    menu: {
      onAction: (cb) => on('menu', 'onAction', cb)
    },
    machine: {
      profile: () => cmd('machine', 'profile', {}, () => fallback.machine.profile())
    },
    bench: {
      start: (request) => cmd('bench', 'start', { request }, () => fallback.bench.start(request)),
      cancel: () => cmd('bench', 'cancel', {}, () => fallback.bench.cancel()),
      state: () => cmd('bench', 'state', {}, () => fallback.bench.state()),
      onChanged: (cb) => on('bench', 'onChanged', cb)
    },
    profiles: {
      get: (modelPath) => cmd('profiles', 'get', { modelPath }, () => fallback.profiles.get(modelPath)),
      list: () => cmd('profiles', 'list', {}, () => fallback.profiles.list()),
      forget: (modelPath) => cmd('profiles', 'forget', { modelPath }, () => fallback.profiles.forget(modelPath)),
      shared: (modelPath) => cmd('profiles', 'shared', { modelPath }, () => fallback.profiles.shared(modelPath)),
      share: (modelPath, tokPerSec) =>
        cmd('profiles', 'share', { modelPath, tokPerSec }, () => fallback.profiles.share(modelPath, tokPerSec)),
      confirm: () => cmd('profiles', 'confirm', {}, () => fallback.profiles.confirm())
    },
    app: {
      about: async () => {
        const base = await cmd('app', 'about', {}, () => fallback.app.about())
        if (!live.has(SHELL_INFO_COMMAND)) return base
        try {
          const shell = unwrapBridge(asEnvelope<ShellInfo>(await transport.invoke<unknown>(SHELL_INFO_COMMAND, {})))
          if (shell.shell !== 'tauri' || shell.ping !== 'pong') return base
          return {
            ...base,
            version: shell.version,
            electron: `Tauri ${shell.tauri}`,
            chrome: shell.webview
          }
        } catch (err) {
          if (isUnimplementedCommand(err)) return base
          throw err
        }
      }
    },
    update: {
      state: () => cmd('update', 'state', {}, () => fallback.update.state()),
      check: () => cmd('update', 'check', {}, () => fallback.update.check()),
      restart: () => cmd('update', 'restart', {}, () => fallback.update.restart()),
      setEnabled: (on) => cmd('update', 'setEnabled', { on }, () => fallback.update.setEnabled(on)),
      onChanged: (cb) => on('update', 'onChanged', cb)
    },
    slots: {
      prepare: (conversationId) =>
        cmd('slots', 'prepare', { conversationId }, () => fallback.slots.prepare(conversationId)),
      leave: (conversationId, tokens) =>
        cmd('slots', 'leave', { conversationId, tokens }, () => fallback.slots.leave(conversationId, tokens)),
      report: (conversationId, cacheTokens) =>
        cmd('slots', 'report', { conversationId, cacheTokens }, () => fallback.slots.report(conversationId, cacheTokens))
    },
    data: {
      usage: () => cmd('data', 'usage', {}, () => fallback.data.usage()),
      deleteRuns: () => cmd('data', 'deleteRuns', {}, () => fallback.data.deleteRuns()),
      deleteConversations: () =>
        cmd('data', 'deleteConversations', {}, () => fallback.data.deleteConversations()),
      deleteAll: () => cmd('data', 'deleteAll', {}, () => fallback.data.deleteAll()),
      setRetention: (days) => cmd('data', 'setRetention', { days }, () => fallback.data.setRetention(days))
    },
    coding: {
      pickProject: () => cmd('coding', 'pickProject', {}, () => fallback.coding.pickProject()),
      pickReadRoot: () => cmd('coding', 'pickReadRoot', {}, () => fallback.coding.pickReadRoot()),
      start: (req) => cmd('coding', 'start', { req }, () => fallback.coding.start(req)),
      cancel: (runId) => cmd('coding', 'cancel', { runId }, () => fallback.coding.cancel(runId)),
      list: () => cmd('coding', 'list', {}, () => fallback.coding.list()),
      get: (runId) => cmd('coding', 'get', { runId }, () => fallback.coding.get(runId)),
      changes: (runId) => cmd('coding', 'changes', { runId }, () => fallback.coding.changes(runId)),
      apply: (runId, options) =>
        cmd('coding', 'apply', { runId, options: options ?? {} }, () => fallback.coding.apply(runId, options)),
      git: (runId) => cmd('coding', 'git', { runId }, () => fallback.coding.git(runId)),
      undo: (runId) => cmd('coding', 'undo', { runId }, () => fallback.coding.undo(runId)),
      discard: (runId) => cmd('coding', 'discard', { runId }, () => fallback.coding.discard(runId)),
      remove: (runId) => cmd('coding', 'remove', { runId }, () => fallback.coding.remove(runId)),
      sandbox: () => cmd('coding', 'sandbox', {}, () => fallback.coding.sandbox()),
      capability: (model) =>
        cmd('coding', 'capability', { model: model ?? null }, () => fallback.coding.capability(model)),
      capabilityOf: (modelPath) =>
        cmd('coding', 'capabilityOf', { modelPath }, () => fallback.coding.capabilityOf(modelPath)),
      evidence: (runId) => cmd('coding', 'evidence', { runId }, () => fallback.coding.evidence(runId)),
      checkBaseline: (runId) =>
        cmd('coding', 'checkBaseline', { runId }, () => fallback.coding.checkBaseline(runId)),
      measure: (model) => cmd('coding', 'measure', { model: model ?? null }, () => fallback.coding.measure(model)),
      cancelMeasure: () => cmd('coding', 'cancelMeasure', {}, () => fallback.coding.cancelMeasure()),
      measureState: () => cmd('coding', 'measureState', {}, () => fallback.coding.measureState()),
      onMeasure: (cb) => on('coding', 'onMeasure', cb),
      onEvent: (cb) => on('coding', 'onEvent', cb),
      onRunsChanged: (cb) => on('coding', 'onRunsChanged', cb)
    },
    reader: {
      open: (url) => cmd('reader', 'open', { url }, () => fallback.reader.open(url)),
      close: () => cmd('reader', 'close', {}, () => fallback.reader.close()),
      back: () => cmd('reader', 'back', {}, () => fallback.reader.back()),
      setBounds: (bounds) => cmd('reader', 'setBounds', { bounds }, () => fallback.reader.setBounds(bounds)),
      openExternal: (url) => cmd('reader', 'openExternal', { url }, () => fallback.reader.openExternal(url)),
      decideHeld: (open) => cmd('reader', 'decideHeld', { open }, () => fallback.reader.decideHeld(open)),
      onChanged: (cb) => on('reader', 'onChanged', cb)
    },
    mcp: {
      list: () => cmd('mcp', 'list', {}, () => fallback.mcp.list()),
      save: (servers) => cmd('mcp', 'save', { servers }, () => fallback.mcp.save(servers)),
      onChanged: (cb) => on('mcp', 'onChanged', cb)
    },
    search: {
      getBackend: () => cmd('search', 'getBackend', {}, () => fallback.search.getBackend()),
      setBackend: (url) => cmd('search', 'setBackend', { url }, () => fallback.search.setBackend(url))
    },
    tools: {
      list: () => cmd('tools', 'list', {}, () => fallback.tools.list()),
      run: (name, args, confirmed) =>
        cmd('tools', 'run', { name, args, confirmed: confirmed ?? false }, () => fallback.tools.run(name, args, confirmed))
    },
    chat: {
      list: () => cmd('chat', 'list', {}, () => fallback.chat.list()),
      get: (id) => cmd('chat', 'get', { id }, () => fallback.chat.get(id)),
      create: (systemPrompt, tools) =>
        cmd('chat', 'create', { systemPrompt: systemPrompt ?? '', tools: tools ?? [] }, () =>
          fallback.chat.create(systemPrompt, tools)
        ),
      save: (conversation) => cmd('chat', 'save', { conversation }, () => fallback.chat.save(conversation)),
      remove: (id) => cmd('chat', 'remove', { id }, () => fallback.chat.remove(id)),
      search: (query) => cmd('chat', 'search', { query }, () => fallback.chat.search(query)),
      export: (id, format) => cmd('chat', 'export', { id, format }, () => fallback.chat.export(id, format))
    },
    localApi: {
      get: () => cmd('localApi', 'get', {}, () => fallback.localApi.get()),
      set: (api) => cmd('localApi', 'set', { api }, () => fallback.localApi.set(api)),
      lanAddresses: () => cmd('localApi', 'lanAddresses', {}, () => fallback.localApi.lanAddresses())
    },
    presets: {
      list: () => cmd('presets', 'list', {}, () => fallback.presets.list()),
      save: (presets) => cmd('presets', 'save', { presets }, () => fallback.presets.save(presets))
    },
    settings: {
      theme: () => cmd('settings', 'theme', {}, () => fallback.settings.theme()),
      setTheme: (theme) => cmd('settings', 'setTheme', { theme }, () => fallback.settings.setTheme(theme))
    },
    network: {
      get: () => cmd('network', 'get', {}, () => fallback.network.get()),
      setOffline: (offline) => cmd('network', 'setOffline', { offline }, () => fallback.network.setOffline(offline)),
      onChanged: (cb) => on('network', 'onChanged', cb)
    },
    dialog: {
      pickModelFile: () => cmd('dialog', 'pickModelFile', {}, () => fallback.dialog.pickModelFile()),
      pickModelDir: () => cmd('dialog', 'pickModelDir', {}, () => fallback.dialog.pickModelDir())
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
