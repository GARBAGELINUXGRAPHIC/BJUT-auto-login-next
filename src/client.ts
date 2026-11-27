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
export interface Snapshot { checkedAt: number; connectivity: { ipv4: boolean | null; ipv6: boolean }; traffic: Traffic | null }
interface Entry { id: number; at: number; level: Level; message: string }
interface Release { version: string; releaseNotes: string }
interface Credentials { username: string; password: string }
interface View { settings: Settings; snapshot: Snapshot | null; logs: Entry[]; transport: string; release: Release | null }
export type Patch = Partial<Settings> | ((previous: Settings) => Partial<Settings>)
export type Save = (patch: Patch) => Promise<boolean>
export const clockTime = (at?: number) => at ? new Date(at).toLocaleTimeString('zh-CN', { hour12: false }) : '—'

export function useClient() {
  const settings = ref<Settings | null>(null)
  const snapshot = ref<Snapshot | null>(null)
  const logs = ref<Entry[]>([])
  const transport = ref('')
  const release = ref<Release | null>(null)
  const error = ref('')
  const credentials = ref<Credentials>({ username: '', password: '' })
  const credentialsReady = ref(false)
  const unlisten: UnlistenFn[] = []
  let disposed = false
  let cleared = 0
  let timer: ReturnType<typeof setTimeout> | undefined
  let credentialQueue = Promise.resolve()
  let settingsQueue = Promise.resolve()

  function mergeLogs(entries: Entry[]) {
    const merged = new Map(logs.value.map(entry => [entry.id, entry]))
    for (const entry of entries) if (entry.id > cleared) merged.set(entry.id, entry)
    logs.value = [...merged.values()].sort((a, b) => a.id - b.id).slice(-200)
  }
  function accept(value: Snapshot | null) {
    if (value && (!snapshot.value || snapshot.value.checkedAt <= value.checkedAt)) snapshot.value = value
  }
  onMounted(async () => {
    let sawTransport = false
    let sawRelease = false
    async function bind<T>(event: string, handler: (value: T) => void) {
      const stop = await listen<T>(event, ({ payload }) => handler(payload))
      if (disposed) stop()
      else unlisten.push(stop)
    }
    try {
      await Promise.all([
        bind<Entry>('log-entry', e => mergeLogs([e])), bind<Snapshot>('network-status', accept),
        bind<string>('transport', v => { sawTransport = true; transport.value = v }),
        bind<Release>('release', v => { sawRelease = true; release.value = v }),
      ])
      const initial = await invoke<View>('initial_state')
      settings.value = initial.settings
      accept(initial.snapshot)
      mergeLogs(initial.logs)
      if (!sawTransport) transport.value = initial.transport
      if (!sawRelease) release.value = initial.release
      try { credentials.value = await invoke<Credentials>('get_credentials') }
      finally { credentialsReady.value = true }
    } catch (e) { error.value = String(e) }
  })
  function saveCredentials() {
    if (timer) clearTimeout(timer)
    timer = undefined
    if (!credentialsReady.value) return
    const value = { ...credentials.value }
    credentialQueue = credentialQueue.then(async () => {
      try { await invoke('set_credentials', { value }) }
      catch (e) { error.value = String(e) }
    })
  }
  function editCredential(key: keyof Credentials, value: string | number) {
    credentials.value[key] = String(value)
    clearTimeout(timer)
    timer = setTimeout(saveCredentials, 350)
  }
  onBeforeUnmount(() => { disposed = true; unlisten.forEach(stop => stop()); if (timer) saveCredentials() })
  const save: Save = patch => {
    const job = settingsQueue.then(async () => {
      if (!settings.value) return false
      const changed = typeof patch === 'function' ? patch(settings.value) : patch
      const value = { ...settings.value, ...changed }
      try { settings.value = await invoke<Settings>('save_settings', { value }); return true }
      catch (e) { error.value = String(e); return false }
    })
    settingsQueue = job.then(() => {})
    return job
  }
  async function clear() {
    try {
      cleared = await invoke<number>('clear_logs')
      logs.value = logs.value.filter(e => e.id > cleared)
    } catch (e) { error.value = String(e) }
  }
  return { settings, snapshot, logs, transport, release, credentials, credentialsReady, error, save, clear, editCredential, saveCredentials, accept }
}
