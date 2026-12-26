<script setup lang="ts">
import { ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { AppleButton, AppleDialog, AppleInput, AppleSegmentedControl, AppleTooltip } from 'apptify'
import type { Settings, Service, Save } from './client'
import AddressGroup from './components/AddressGroup.vue'
import { IconKey, IconList, IconSettings, IconWifi } from './components/Icons'
import { IconTerminal2 } from '@tabler/icons-vue'

const open = defineModel<boolean>({ required: true })
const props = defineProps<{ settings: Settings; save: Save }>()
const services: { value: Service; label: string }[] = [
  { value: 'sushe', label: '宿舍' }, { value: 'lgn', label: 'lgn' },
  { value: 'lgn6', label: 'lgn6' }, { value: 'wlgn', label: 'wlgn' },
]
const modes = [{ value: 'http', label: 'HTTP 轮询' }, { value: 'tcp_keep_alive', label: 'HTTP 保活 (Beta)' }]
const auth = [{ value: 'dual', label: 'IPv4 + IPv6' }, { value: 'lgn6-only', label: '仅 lgn6' }]
const levels = [{ value: 'debug', label: '调试' }, { value: 'info', label: '信息' }, { value: 'warn', label: '警告' }, { value: 'error', label: '错误' }]
type Endpoint = 'ipv4TestUrl' | 'ipv6TestUrl'
const feedback = ref<Partial<Record<Endpoint, { url: string; mark: string }>>>({})
const testing = ref('')
const families = [{key: 'ipv4TestUrl', label: 'IPv4'}, {key: 'ipv6TestUrl', label: 'IPv6'}] as const
const draft = ref(JSON.parse(JSON.stringify(props.settings)) as Settings)
const minimumSeconds = 5
const maximumSeconds = 2_147_483.647
const intervalSeconds = ref(String(props.settings.pollingInterval / 1000))
const intervalError = ref('')
watch(open, visible => {
  if (visible) {
    draft.value = JSON.parse(JSON.stringify(props.settings))
    intervalSeconds.value = String(props.settings.pollingInterval / 1000)
    intervalError.value = ''
    feedback.value = {}
  }
})
async function saveField<K extends keyof Settings>(key: K, value: Settings[K]) {
  await props.save({ [key]: value })
}
async function saveInterval(value: string) {
  const seconds = Number(value)
  const milliseconds = Math.round(seconds * 1000)
  if (!Number.isFinite(seconds) || seconds < minimumSeconds) {
    intervalError.value = '轮询间隔不得低于 5 秒。'
    return
  }
  if (seconds > maximumSeconds || Math.abs(seconds * 1000 - milliseconds) > 1e-6) {
    intervalError.value = '请输入有效的秒数，最多三位小数。'
    return
  }
  if (!await props.save({ pollingInterval: milliseconds }) && intervalSeconds.value === value) {
    intervalError.value = '保存轮询间隔失败。'
  }
}
async function test(key: Endpoint) {
  const results = feedback.value
  const url = draft.value[key].trim()
  results[key] = { url, mark: '' }
  const entry = results[key]
  testing.value = key
  try {
    const ok = await invoke<boolean>('test_endpoint', { url })
    entry.mark = ok ? '✓' : '×'
  } catch {
    entry.mark = '×'
  } finally {
    testing.value = ''
    setTimeout(() => { if (results[key] === entry) delete results[key] }, 1500)
  }
}
async function openDevtools() {
  try { await invoke('open_devtools') } catch { /* ignore */ }
}
</script>
<template>
  <AppleDialog v-model="open" size="m" class="campus-dialog settings-dialog" title="高级设置" :width="640" :show-footer="false">
    <template #title><IconSettings />高级设置</template>
    <div class="advanced">
      <section class="dialog-section" aria-labelledby="endpoints-title">
        <h3 id="endpoints-title"><IconKey />认证端点</h3>
        <div class="segment-row">
          <span>认证模式</span>
          <AppleSegmentedControl size="m" aria-label="认证模式" :items="auth" :model-value="settings.authMode"
            @change="v => saveField('authMode', v as Settings['authMode'])" />
        </div>
	      <span>端点配置</span><span id="endpoints-hint" class="tip">&nbsp;&nbsp;并发检测组内地址，使用最先成功响应的地址。点击地址编辑，按 Enter 保存，Esc 取消。</span>
        <div class="address-groups">
          <AddressGroup v-for="{ value: key, label } in services" :key="key" :service="key" :label="label"
            :addresses="settings.addressGroups[key]" :save="save" />
        </div>
      </section>

      <section class="dialog-section monitor-settings" aria-labelledby="monitor-title">
        <h3 id="monitor-title"><IconWifi />网络检测</h3>
        <div class="segment-row">
          <span>后台检测方式</span>
          <AppleSegmentedControl size="m" aria-label="后台检测方式" :items="modes" :model-value="settings.monitorMode"
            @change="v => saveField('monitorMode', v as Settings['monitorMode'])" />
        </div>
        <p v-if="settings.monitorMode === 'tcp_keep_alive'" class="tip">按设定间隔复用 HTTP 连接检测网络并刷新流量。检测连接断开时立即复查。</p>
        <div class="monitor-fields">
          <div v-for="{ key, label } in families" :key="key" class="endpoint">
            <label :for="key">{{ label }}</label>
            <AppleInput :id="key" v-model="draft[key]" size="m" :aria-label="label + ' 测试网址'"
              placeholder="IP、域名或 HTTP(S) 地址" autocomplete="off" spellcheck="false"
              @change="v => saveField(key, String(v).trim())">
              <template #suffix>
                <AppleTooltip size="m" :disabled="settings.monitorMode !== 'tcp_keep_alive'"
                  text="测试仅检查连通性，不能确认服务器支持 HTTP 保活。连接无法复用时，应用会新建连接继续检测。">
                  <AppleButton size="s" variant="borderless" :loading="testing === key" :disabled="!!testing"
                    :data-result="feedback[key]?.url === draft[key].trim() ? feedback[key]?.mark : ''"
                    :aria-label="label + ' 测试 ' + (feedback[key]?.url === draft[key].trim() ? feedback[key]?.mark : '')"
                    @click="test(key)">测试</AppleButton>
                </AppleTooltip>
              </template>
            </AppleInput>
          </div>
          <div class="interval-row">
            <label for="poll-interval">轮询间隔</label>
            <span class="tip">最短 5 秒，可输入三位以内小数</span>
            <AppleInput id="poll-interval" v-model="intervalSeconds" size="m" type="number" aria-label="轮询间隔（秒）"
              :min="minimumSeconds" :max="maximumSeconds" step="0.001"
              :aria-describedby="intervalError ? 'poll-error' : undefined"
              @update:model-value="intervalError = ''" @change="saveInterval"
              @keydown.enter.prevent="($event.target as HTMLInputElement).blur()">
              <template #suffix>秒</template>
            </AppleInput>
          </div>
          <p v-if="intervalError" id="poll-error" role="alert" class="dialog-error">{{ intervalError }}</p>
        </div>
      </section>

      <section class="dialog-section" aria-labelledby="misc-title">
        <h3 id="misc-title"><IconList />杂项</h3>
        <div class="segment-row">
          <span>日志等级</span>
          <AppleSegmentedControl size="m" aria-label="日志等级" :items="levels" :model-value="settings.logLevel"
            @change="v => saveField('logLevel', v as Settings['logLevel'])" />
        </div>
        <div class="devtools-row">
          <span>开发者工具</span>
          <AppleButton size="m" variant="borderless" :icon="IconTerminal2" @click="openDevtools">打开 DevTools</AppleButton>
        </div>
      </section>
    </div>
  </AppleDialog>
</template>

<style scoped>
.advanced { display: grid; gap: 10px; }
.advanced > .dialog-section { padding-block: 12px; }
.segment-row, .devtools-row, .interval-row {
  display: flex; align-items: center; justify-content: space-between; gap: 8px;
}
.dialog-section > h3 { display: flex; align-items: center; gap: 7px; margin: 0 0 8px; font-size: 16px; font-weight: 600; }
.dialog-section > h3 svg { color: var(--primary); }
.segment-row > .apple-field { width: min(66%, 19rem); }
.address-groups, .monitor-fields { display: grid; gap: 8px; margin-top: 10px; }
.tip { margin: 6px 0 0; }
.endpoint { display: grid; grid-template-columns: 3rem minmax(0, 1fr); gap: 10px; align-items: center; }
.endpoint label { font-weight: 500; }
.endpoint .apple-button { color: var(--apple-accent); min-width: 3.5rem; }
.interval-row .tip { margin: 0 auto 0 0; }
.interval-row > .apple-field { width: 7rem; }
.interval-row :deep(input) { text-align: right; }
.devtools-row { margin-top: 8px; }
@media (max-width: 34rem) {
  .segment-row { align-items: stretch; flex-direction: column; }
  .segment-row > .apple-field { width: 100%; }
  .segment-row :deep(.apple-segmented__item) { flex-basis: 0; padding-inline: 3px; }
  .interval-row > .apple-field { width: 6rem; }
}
</style>
