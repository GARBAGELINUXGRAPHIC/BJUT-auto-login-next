<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { AppleButton, AppleCard, AppleDialog, AppleInput, AppleProvider, AppleSelect, AppleSwitch, AppleTextarea } from 'apptify'
import { clockTime, useClient, type Route, type Settings, type Snapshot } from './client'
import AdvancedSettings from './AdvancedSettings.vue'
import TrafficCard from './TrafficCard.vue'
import logo from './assets/app-icon.png'

const { settings, snapshot, logs, release, credentials, credentialsReady, error,
  save, editCredential, saveCredentials, accept, clear } = useClient()
const advanced = ref(false), help = ref(false)
const logBox = ref<HTMLElement>()
const logText = computed(() => logs.value.map(e => `[${clockTime(e.at)}] [${e.level.toUpperCase()}] ${e.message}\n`).join(''))
const loginBusy = ref(false)
const busy = ref<Record<string, boolean>>({})
const feedback = ref<Record<string, string>>({})
const checkingUpdate = ref(false)
const routes: { id: Route; label: string; help: string }[] = [
  { id: 'sushe', label: '宿舍登录', help: '宿舍区10.21.221.98红网认证一次，登录后获取ipv4+ipv6。' },
  { id: 'wlgn', label: 'wlgn登录', help: '用于教学楼、图书馆等区域的 bjut_wifi 无线网络的ipv4登录。' },
  { id: 'lgn6', label: 'lgn6仅ipv6登录', help: '使用lgn6服务器单独为ipv6网络进行认证，通常在连接wlgn后或掉ipv6时需要。' },
  { id: 'lgn-dual', label: 'lgn双栈登录', help: '以lgn为入口，用于实训楼等非宿舍区的有线网络认证，登录后获取ipv4+ipv6。' },
  { id: 'lgn6-dual', label: 'lgn6双栈登录', help: '以lgn6为入口，用于实训楼等非宿舍区的有线网络认证，登录后获取ipv4+ipv6。' },
]
const themes = [{value:'auto', label:'自动'}, {value:'light', label:'浅色'}, {value:'dark', label:'深色'}]
const intervals = [
  [5000,'5s'], [10000,'10s'], [30000,'30s'], [60000,'60s'], [600000,'10min'], [3600000,'1h'], [21600000,'6h'],
].map(([value,label]) => ({ value:Number(value), label:String(label) }))
const intervalOptions = computed(() => {
  const value = settings.value?.pollingInterval
  return value && !intervals.some(x => x.value === value) ? [...intervals,{value,label:value + ' 毫秒'}] : intervals
})
const light = computed(() => settings.value?.theme === 'auto' ? 'system' : settings.value?.theme || 'system')
const families = computed(() => [
  { label:'IPv4', value:settings.value?.authMode === 'lgn6-only' ? null : snapshot.value?.connectivity.ipv4, skip:settings.value?.authMode === 'lgn6-only' },
  { label:'IPv6', value:snapshot.value?.connectivity.ipv6, skip:false },
])
watch(() => logs.value.at(-1)?.id, async () => {
  const previous = logBox.value?.querySelector('textarea')
  if (previous && previous.scrollHeight - previous.scrollTop - previous.clientHeight > 40) return
  await nextTick()
  const el = logBox.value?.querySelector('textarea')
  if (el) el.scrollTop = el.scrollHeight
})
async function action(key: string, task: () => Promise<boolean>) {
  if (busy.value[key]) return
  busy.value[key] = true
  feedback.value[key] = ''
  try { feedback.value[key] = (await task()) ? '✓' : '×' }
  catch (e) { error.value = String(e); feedback.value[key] = '×' }
  finally { busy.value[key] = false; setTimeout(() => { feedback.value[key] = '' }, 1500) }
}
async function authenticate(route: Route) {
  if (loginBusy.value) return
  if (!credentials.value.username.trim() || !credentials.value.password) { error.value = '请输入学号和密码'; return }
  loginBusy.value = true
  try {
    await action(route,async () => {
      saveCredentials()
      const value = await invoke<Snapshot>('login', { route, credentials: { ...credentials.value, username:credentials.value.username.trim() } })
      accept(value)
      return true
    })
  } finally { loginBusy.value = false }
}
const refresh = () => action('refresh', async () => {
  const value = await invoke<Snapshot>('refresh')
  accept(value)
  return value.connectivity.ipv4 !== false && value.connectivity.ipv6
})
async function checkUpdates() {
  checkingUpdate.value = true
  try { await action('update',async () => { await invoke('check_updates'); return true }) }
  finally { checkingUpdate.value = false }
}
async function dismiss() {
  try { await invoke('dismiss_release'); release.value = null } catch (e) { error.value = String(e) }
}
async function download() {
  try { await invoke('open_download'); await dismiss() } catch (e) { error.value = String(e) }
}
</script>
<template>
  <AppleProvider :theme="light">
    <main class="workspace">
      <header class="masthead">
        <div class="logo" aria-hidden="true"><img :src="logo" alt=""></div>
        <h1>BJUT 校园网自动认证</h1>
      </header>
      <div v-if="error" class="error-bar" role="alert">
        <span>{{ error }}</span><AppleButton size="small" variant="outline" @click="error = ''">关闭</AppleButton>
      </div>
      <div v-if="settings" class="columns">
        <div class="left">
          <AppleCard class="panel auth-card" shadow="static">
            <h2 class="section-title">认证信息（输入学号密码自动保存）</h2>
            <div class="pair credentials">
              <div class="credential-column">
                <AppleInput id="username" label="学号" tabindex="1" autocomplete="username" placeholder="请输入学号"
                  :model-value="credentials.username" :disabled="!credentialsReady"
                  @update:model-value="v => editCredential('username', v)" @change="saveCredentials" @keydown.enter="authenticate('auto')" />
                <AppleButton variant="outline" class="main-action" :data-result="feedback.auto" :loading="busy.auto"
                  :disabled="loginBusy || !credentialsReady" @click="authenticate('auto')">手动认证一次</AppleButton>
              </div>
              <div class="credential-column">
                <AppleInput id="password" label="密码" tabindex="2" type="password" autocomplete="current-password" placeholder="请输入密码"
                  :model-value="credentials.password" :disabled="!credentialsReady"
                  @update:model-value="v => editCredential('password', v)" @change="saveCredentials" @keydown.enter="authenticate('auto')" />
                <div class="switch-setting">
                  <AppleSwitch label="自动认证" :model-value="settings.autoAuthEnabled" @change="v => save({ autoAuthEnabled: v })" />
                </div>
              </div>
            </div>
            <hr class="auth-divider">
            <div class="routes">
              <AppleButton v-for="r in routes" :key="r.id" variant="outline" :data-result="feedback[r.id]" :loading="busy[r.id]"
                :disabled="!credentialsReady || loginBusy || (settings.authMode === 'lgn6-only' && r.id !== 'lgn6')"
                @click="authenticate(r.id)">{{ r.label }}</AppleButton>
              <AppleButton class="help-button" variant="outline" label="登录按钮说明" @click="help = true">?</AppleButton>
            </div>
          </AppleCard>

          <AppleCard class="panel network-card" shadow="static">
            <h2 class="section-title">网络状态</h2>
            <div class="network-row">
              <div class="families">
                <span v-for="f in families" :key="f.label" class="family"
                  :class="{ online: !f.skip && f.value === true, offline: !f.skip && f.value === false }">
                  {{ f.label }}: {{ f.skip ? '未检测' : f.value == null ? 'Unknown' : f.value ? 'OK' : 'Failed' }}
                </span>
              </div>
              <AppleButton variant="outline" :data-result="feedback.refresh" :loading="busy.refresh" @click="refresh">刷新</AppleButton>
            </div>
            <p class="network-foot">上次检查：{{ clockTime(snapshot?.checkedAt) }}</p>
          </AppleCard>

          <AppleCard class="panel settings-card" shadow="static">
            <h2 class="section-title">设置</h2>
            <div class="pair settings-row">
              <div class="select-setting">
                <span>轮询间隔</span>
                <AppleSelect aria-label="轮询间隔" :items="intervalOptions" :model-value="settings.pollingInterval" @change="v => save({ pollingInterval: Number(v) })" />
              </div>
              <div class="select-setting">
                <span>主题</span>
                <AppleSelect aria-label="主题" :items="themes" :model-value="settings.theme" @change="v => save({ theme: v as Settings['theme'] })" />
              </div>
            </div>
            <div class="pair settings-row">
              <div class="switch-setting"><AppleSwitch label="自动更新" :model-value="settings.autoUpdate" @change="v => save({ autoUpdate: v })" /></div>
              <div class="switch-setting"><AppleSwitch label="开机自启" :model-value="settings.startOnLogin" @change="v => save({ startOnLogin: v })" /></div>
            </div>
            <div class="pair settings-row">
              <AppleButton variant="outline" :data-result="feedback.update" :loading="checkingUpdate" @click="checkUpdates">检查更新</AppleButton>
              <AppleButton variant="outline" @click="advanced = true">高级设置</AppleButton>
            </div>
          </AppleCard>
        </div>

        <div class="right">
          <TrafficCard :snapshot="snapshot" />
          <AppleCard class="panel log-card" shadow="static">
            <div class="log-header">
              <h2 class="section-title">运行日志</h2>
              <AppleButton variant="outline" class="clear-button" @click="clear">清空</AppleButton>
            </div>
            <div ref="logBox" class="log-output">
              <AppleTextarea readonly aria-label="运行日志" :rows="2" :resize="false" :model-value="logText" />
            </div>
          </AppleCard>
        </div>
        <AdvancedSettings v-model="advanced" :settings="settings" :save="save" />
      </div>
      <p v-else-if="!error" role="status">正在读取设置…</p>

      <AppleDialog v-model="help" class="campus-dialog help-dialog" title="登录按钮说明" :width="500" :show-footer="false">
        <ul class="help-list">
          <li><b>手动认证一次:</b> 自动检测网络环境并尝试登录，登录后获取ipv4+ipv6。</li>
          <li v-for="r in routes" :key="r.id"><b>{{ r.label }}:</b> {{ r.help }}</li>
          <li>注：手动认证一次在有网络时不会登录，但如果点击其他手动登录则仍会强制发起登录请求。</li>
        </ul>
      </AppleDialog>
      <AppleDialog :model-value="!!release" class="campus-dialog release-dialog" title="更新" :width="560"
        confirm-text="打开下载页" cancel-text="下次再说" :close-on-confirm="false"
        @confirm="download" @update:model-value="v => { if (!v) dismiss() }">
        <p class="release-version">发现新版本 V{{ release?.version }}</p>
        <pre class="release-notes">更新日志：{{ '\n' + (release?.releaseNotes || '暂无更新说明') }}</pre>
      </AppleDialog>
    </main>
  </AppleProvider>
</template>
