<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import {
	AppleButton, AppleCard, AppleDialog, AppleProvider, AppleSelect, AppleSwitch,
	AppleTag, AppleTextarea, AppleTooltip
} from 'apptify'
import { clockTime, hasCredentials, useClient, type Credentials, type Route, type Settings, type Snapshot } from './client'
import AdvancedSettings from './AdvancedSettings.vue'
import AccountMenu from './components/AccountMenu.vue'
import { IconCopy, IconDownload, IconKey, IconList, IconSettings, IconUser, IconWifi } from './components/Icons'
import { IconTool, IconRefresh, IconTrash } from '@tabler/icons-vue'
import IntroWizard from './components/IntroWizard.vue'
import TrafficCard from './TrafficCard.vue'
import logo from './assets/app-icon.png'

const { settings, snapshot, traffic, logs, release, tcpWarning, accounts, accountsSaving, initializing, reportError,
  save, saveAccounts, accept, clear } = useClient()
const advanced = ref(false)
const intro = ref(false)
const logBox = ref<HTMLElement>()
const logText = computed(() => logs.value.map(e => `[${clockTime(e.at)}] [${e.level.toUpperCase()}] ${e.message}\n`).join(''))
const loginBusy = ref(false)
const selectedAccount = computed(() => accounts.value?.entries[accounts.value.selected ?? -1])
const canLogin = computed(() => hasCredentials(selectedAccount.value) && !accountsSaving.value && !loginBusy.value)
const busy = ref<Record<string, boolean>>({})
const feedback = ref<Record<string, string>>({})
const checkingUpdate = ref(false)
const routes: { id: Route; label: string; help: string }[] = [
  { id: 'auto', label: '智能登录', help: '自动检测网络环境并尝试登录，登录后获取ipv4+ipv6；有网络时不会重复登录。' },
  { id: 'sushe', label: '宿舍登录', help: '宿舍区10.21.221.98红网认证一次，登录后获取ipv4+ipv6；点击将强制发起登录。' },
	{ id: 'lgn6', label: 'lgn6仅v6登录', help: '使用lgn6服务器单独为ipv6网络进行认证，通常在连接wlgn后或掉ipv6时需要；点击将强制发起登录。' },
  { id: 'wlgn', label: 'wlgn登录', help: '用于教学楼、图书馆等区域的 bjut_wifi 无线网络的ipv4登录；点击将强制发起登录。' },
  { id: 'lgn-dual', label: 'lgn双栈登录', help: '以lgn为入口，用于实训楼等非宿舍区的有线网络认证，登录后获取ipv4+ipv6；点击将强制发起登录。' },
  { id: 'lgn6-dual', label: 'lgn6双栈登录', help: '以lgn6为入口，用于实训楼等非宿舍区的有线网络认证，登录后获取ipv4+ipv6；点击将强制发起登录。' },
]
const themes = [{value:'auto', label:'自动'}, {value:'light', label:'浅色'}, {value:'dark', label:'深色'}]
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
async function action(key: string, errorContext: string, task: () => Promise<boolean>) {
  if (busy.value[key]) return
  busy.value[key] = true
  feedback.value[key] = ''
  try { feedback.value[key] = (await task()) ? '✓' : '×' }
  catch (e) { feedback.value[key] = '×'; await reportError(e, errorContext) }
  finally { busy.value[key] = false; setTimeout(() => { feedback.value[key] = '' }, 1500) }
}
async function authenticate(route: Route) {
  if (!canLogin.value) return
  loginBusy.value = true
  try {
    await action(route, '认证失败', async () => {
      accept(await invoke<Snapshot>('login', { route }))
      return true
    })
  } finally { loginBusy.value = false }
}
function saveIntroCredential(value: Credentials) {
  const current = accounts.value
  if (!current) return Promise.resolve(false)
  const entries = [...current.entries]
  const selected = current.selected ?? entries.length
  entries[selected] = value
  return saveAccounts({ entries, selected })
}
const refresh = () => action('refresh', '刷新网络状态失败', async () => {
  const value = await invoke<Snapshot>('refresh')
  accept(value)
  return value.connectivity.ipv4 !== false && value.connectivity.ipv6
})
const refreshTraffic = () => action('traffic', '刷新流量信息失败', async () => {
  await invoke('refresh_traffic')
  return true
})
async function checkUpdates() {
  checkingUpdate.value = true
  try { await action('update', '检查更新失败', async () => { await invoke('check_updates'); return true }) }
  finally { checkingUpdate.value = false }
}
async function copyLogs() {
  await action('copy', '复制日志失败', async () => {
    await navigator.clipboard.writeText(logText.value)
    return true
  })
}
async function dismiss() {
  try { await invoke('dismiss_release'); release.value = null } catch (e) { await reportError(e, '关闭更新提示失败') }
}
async function download() {
  try { await invoke('open_download'); await dismiss() } catch (e) { await reportError(e, '打开下载页失败') }
}
async function switchToHttp() {
  if (await save({ monitorMode: 'http' })) tcpWarning.value = false
}
</script>
<template>
  <AppleProvider :theme="light">
    <IntroWizard v-if="intro && settings" :credentials="selectedAccount ?? { username: '', password: '' }" :settings="settings" :save="save"
      :save-credential="saveIntroCredential" can-dismiss
      @complete="intro = false" @dismiss="intro = false" />
    <main v-else class="workspace">
      <header class="masthead">
        <div class="logo" aria-hidden="true"><img :src="logo" alt=""></div>
        <h1>BJUT 校园网自动认证</h1>
      </header>
      <div class="columns">
        <div v-if="settings" class="left">
          <AppleCard class="panel auth-card apple-glass" shadow="static" size="m">
            <template #title>
              <IconUser class="panel-icon" /><h3>认证信息</h3>
            </template>
            <AccountMenu :accounts="accounts" :loading="initializing" :busy="accountsSaving || loginBusy" :save-accounts="saveAccounts" />
          </AppleCard>

          <AppleCard class="panel manual-card apple-glass" shadow="static" size="m">
            <template #title>
              <IconKey class="panel-icon" /><h3>手动登录</h3>
            </template>
            <div class="routes">
              <AppleTooltip v-for="r in routes" :key="r.id" size="m" :text="r.help">
                <AppleButton size="m" variant="borderless" :data-result="feedback[r.id]" :loading="busy[r.id]"
                  :disabled="!canLogin || (settings.authMode === 'lgn6-only' && r.id !== 'auto' && r.id !== 'lgn6')"
                  @click="authenticate(r.id)">{{ r.label }}</AppleButton>
              </AppleTooltip>
            </div>
          </AppleCard>

          <AppleCard class="panel network-card apple-glass" shadow="static" size="m">
            <template #title>
              <IconWifi class="panel-icon" /><h3>网络状态</h3>
            </template>
            <div class="network-row">
              <div class="families">
                <AppleTag variant="tonal" size="xs" style="font-size: 14px" v-for="f in families" :key="f.label" class="family"
                  :class="f.skip || f.value == null ? '' : f.value ? 'online' : 'offline'"
                  :tone="f.skip || f.value == null ? 'neutral' : f.value ? '#292' : '#d22'">
                  {{ f.label }}: {{ f.skip ? 'skipped' : f.value == null ? 'Unknown' : f.value ? 'OK' : 'Failed' }}
                </AppleTag>
              </div>
              <AppleButton size="m" variant="borderless" aria-label="刷新网络状态" :data-result="feedback.refresh"
                           :loading="busy.refresh" @click="refresh" :icon="IconRefresh" style="width: 78px">刷新</AppleButton>
            </div>
            <p class="network-foot">上次检查：{{ clockTime(snapshot?.checkedAt) }}</p>
          </AppleCard>

          <AppleCard class="panel settings-card apple-glass" shadow="static" size="m">
            <template #title>
              <IconSettings class="panel-icon" /><h3>设置</h3>
            </template>
            <div class="settings-grid">
              <div class="settings-control">
                <span id="settings-auto-auth">自动认证</span>
                <AppleSwitch size="m" aria-labelledby="settings-auto-auth" :model-value="settings.autoAuthEnabled"
                  @change="v => save({ autoAuthEnabled: v })" />
              </div>
              <div class="settings-control settings-theme">
                <span id="settings-theme">主题模式</span>
                <AppleSelect size="s" aria-labelledby="settings-theme" :items="themes" :model-value="settings.theme"
                  @change="v => save({ theme: v as Settings['theme'] })" />
              </div>
              <div class="settings-control">
                <span id="settings-auto-update">自动更新</span>
                <AppleSwitch size="m" aria-labelledby="settings-auto-update" :model-value="settings.autoUpdate"
                  @change="v => save({ autoUpdate: v })" />
              </div>
              <div class="settings-control">
                <span id="settings-start-on-login">开机自启</span>
                <AppleSwitch size="m" aria-labelledby="settings-start-on-login" :model-value="settings.startOnLogin"
                  @change="v => save({ startOnLogin: v })" />
              </div>
            </div>
            <div class="settings-actions">
              <AppleButton size="m" :icon="IconRefresh" variant="borderless" :data-result="feedback.update" :loading="checkingUpdate" @click="checkUpdates">检查更新</AppleButton>
              <AppleButton size="m" :icon="IconTool" variant="borderless" @click="advanced = true">高级设置</AppleButton>
            </div>
          </AppleCard>
        </div>
        <p v-else-if="initializing" role="status">正在读取设置…</p>

        <div class="right">
          <TrafficCard :traffic="traffic" :loading="busy.traffic" :result="feedback.traffic" @refresh="refreshTraffic" />
          <AppleCard class="panel log-card apple-glass" shadow="static" size="m">
            <template #title>
              <IconList class="panel-icon" /><h3>运行日志</h3>
              <AppleButton size="m" variant="borderless" :disabled="!logs.length"
                           @click="clear" :icon="IconTrash">清空</AppleButton>
              <AppleButton size="m" variant="borderless" :disabled="!logs.length"
                :data-result="feedback.copy" @click="copyLogs" :icon="IconCopy">复制</AppleButton>
            </template>
            <div ref="logBox" class="log-output">
              <AppleTextarea size="m" readonly aria-label="运行日志" :rows="2" :resize="false" :model-value="logText" />
            </div>
          </AppleCard>
        </div>
        <AdvancedSettings v-if="settings" v-model="advanced" :settings="settings" :save="save" />
      </div>

      <AppleDialog :model-value="!!release" size="m" class="campus-dialog release-dialog" title="发现新版本" :width="480"
        :close-on-confirm="false"
        @confirm="download" @update:model-value="v => { if (!v) dismiss() }">
        <template #title><IconDownload />发现新版本</template>
        <div class="dialog-section">
          <h3 class="release-version">更新日志 <span>v{{ release?.version }}</span></h3>
          <pre class="release-notes">{{ release?.releaseNotes || '暂无更新说明' }}</pre>
        </div>
        <template #footer="{ cancel, confirm }">
          <AppleButton variant="borderless" size="m" @click="cancel">下次再说</AppleButton>
          <AppleButton size="m" @click="confirm">打开下载页</AppleButton>
        </template>
      </AppleDialog>
      <AppleDialog v-model="tcpWarning" size="m" class="campus-dialog tcp-dialog" title="TCP 保活建连失败" :width="440"
        :close-on-confirm="false" @confirm="switchToHttp">
        <template #title><IconWifi />TCP 保活建连失败</template>
        <p>HTTP 检查已通过，但无法建立 TCP 保活连接。建议切换到 HTTP 轮询，继续检测网络状态。</p>
        <template #footer="{ cancel, confirm }">
          <AppleButton variant="borderless" size="m" @click="cancel">保留 TCP 模式</AppleButton>
          <AppleButton size="m" @click="confirm">切换到 HTTP 轮询</AppleButton>
        </template>
      </AppleDialog>
    </main>
  </AppleProvider>
</template>
