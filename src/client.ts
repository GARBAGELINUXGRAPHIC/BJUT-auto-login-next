import { onMounted, onBeforeUnmount, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'

export type Service = 'sushe' | 'wlgn' | 'lgn' | 'lgn6'
export type Route = 'auto' | 'sushe' | 'wlgn' | 'lgn6' | 'lgn-dual' | 'lgn6-dual'
export type Level = 'debug' | 'info' | 'warn' | 'error'
export interface Settings {
  authMode: 'dual' | 'lgn6-only'
  monitorMode: 'http' | 'tcp_keep_alive'
  pollingInterval: number
  autoAuthEnabled: boolean
  autoUpdate: boolean
  startOnLogin: boolean
  theme: 'auto' | 'light' | 'dark'
  logLevel: Level
  ipv4TestUrl: string
  ipv6TestUrl: string
  addressGroups: Record<Service, string[]>
}
export interface Traffic { usedTraffic: string; totalTraffic: string; balance: string }
export interface Snapshot { checkedAt: number; connectivity: { ipv4: boolean | null; ipv6: boolean } }
export interface TrafficSnapshot { updatedAt: number; data: Traffic }
export interface Entry { id: number; at: number; level: Level; message: string }
function isLoggedError(value: unknown): value is Entry {
  if (!value || typeof value !== 'object') return false
  const entry = value as Partial<Entry>
  return entry.level === 'error' && typeof entry.id === 'number' &&
    typeof entry.at === 'number' && typeof entry.message === 'string'
}
export interface Release { version: string; releaseNotes: string }
export interface Credentials { username: string; password: string }
export interface Accounts { entries: Credentials[]; selected: number | null }
export const hasCredentials = (entry?: Credentials) => !!(entry?.username.trim() && entry.password.trim())
interface View { settings: Settings; snapshot: Snapshot | null; traffic: TrafficSnapshot | null; logs: Entry[]; transport: string; tcpWarning: boolean; release: Release | null }
export type Patch = Partial<Settings> | ((previous: Settings) => Partial<Settings>)
export type Save = (patch: Patch) => Promise<boolean>
export const clockTime = (at?: number) => at ? new Date(at).toLocaleTimeString('zh-CN', { hour12: false }) : '—'

export function useClient() {
  const settings = ref<Settings | null>(null)
  const snapshot = ref<Snapshot | null>(null)
  const traffic = ref<TrafficSnapshot | null>(null)
  const logs = ref<Entry[]>([])
  const transport = ref('')
  const tcpWarning = ref(false)
  const release = ref<Release | null>(null)
  const initializing = ref(true)
  const accounts = ref<Accounts | null>(null)
  const accountsSaving = ref(false)
  const unlisten: UnlistenFn[] = []
  let disposed = false
  let cleared = 0
  let localId = 0
  let settingsQueue = Promise.resolve()

  function mergeLogs(entries: Entry[]) {
    const merged = new Map(logs.value.map(entry => [entry.id, entry]))
    for (const entry of entries) if (entry.id > cleared) merged.set(entry.id, entry)
    logs.value = [...merged.values()].sort((a, b) => a.at - b.at || a.id - b.id).slice(-200)
  }
  async function reportError(reason: unknown, context?: string) {
    if (isLoggedError(reason)) {
      mergeLogs([reason])
      return
    }
    const message = context ? `${context}：${String(reason)}` : String(reason)
    try {
      mergeLogs([await invoke<Entry>('record_error', { message })])
    } catch {
      // The log must stay readable even when the desktop bridge is unavailable.
      logs.value = [...logs.value, { id: --localId, at: Date.now(), level: 'error' as const, message }].slice(-200)
    }
  }
  function accept(value: Snapshot | null) {
    if (value && (!snapshot.value || snapshot.value.checkedAt <= value.checkedAt)) snapshot.value = value
  }
  onMounted(async () => {
    let sawTraffic = false
    let sawTransport = false
    let sawTcpWarning = false
    let sawRelease = false
    async function bind<T>(event: string, handler: (value: T) => void) {
      const stop = await listen<T>(event, ({ payload }) => handler(payload))
      if (disposed) stop()
      else unlisten.push(stop)
    }
    try {
      await Promise.all([
        bind<Entry>('log-entry', e => mergeLogs([e])), bind<Snapshot>('network-status', accept),
        bind<TrafficSnapshot | null>('traffic-status', v => { sawTraffic = true; traffic.value = v }),
        bind<string>('transport', v => { sawTransport = true; transport.value = v }),
        bind<boolean>('tcp-warning', v => { sawTcpWarning = true; tcpWarning.value = v }),
        bind<Release>('release', v => { sawRelease = true; release.value = v }),
      ])
      const initial = await invoke<View>('initial_state')
      settings.value = initial.settings
      accept(initial.snapshot)
      if (!sawTraffic) traffic.value = initial.traffic
      mergeLogs(initial.logs)
      if (!sawTransport) transport.value = initial.transport
      if (!sawTcpWarning) tcpWarning.value = initial.tcpWarning
      if (!sawRelease) release.value = initial.release
      try { accounts.value = await invoke<Accounts>('get_accounts') }
      catch (e) { await reportError(e, '读取凭证失败') }
    } catch (e) { await reportError(e, '初始化失败') }
    finally { initializing.value = false }
  })
  async function saveAccounts(value: Accounts): Promise<boolean> {
    if (!accounts.value || accountsSaving.value) return false
    accountsSaving.value = true
    try {
      await invoke('set_accounts', { value })
      accounts.value = value
      return true
    } catch (e) {
      await reportError(e, '保存凭证失败')
      return false
    } finally { accountsSaving.value = false }
  }
  onBeforeUnmount(() => { disposed = true; unlisten.forEach(stop => stop()) })
  const save: Save = patch => {
    const job = settingsQueue.then(async () => {
      if (!settings.value) return false
      const changed = typeof patch === 'function' ? patch(settings.value) : patch
      const value = { ...settings.value, ...changed }
      try { settings.value = await invoke<Settings>('save_settings', { value }); return true }
      catch (e) { await reportError(e, '保存设置失败'); return false }
    })
    settingsQueue = job.then(() => {})
    return job
  }
  async function clear() {
    const localCutoff = localId
    try {
      const cutoff = await invoke<number>('clear_logs')
      cleared = Math.max(cleared, cutoff)
      logs.value = logs.value.filter(e => e.id > cleared || e.id < localCutoff)
    } catch (e) { await reportError(e, '清空日志失败') }
  }
  return { settings, snapshot, traffic, logs, transport, tcpWarning, release, accounts, accountsSaving, initializing, reportError, save, clear, saveAccounts, accept }
}
