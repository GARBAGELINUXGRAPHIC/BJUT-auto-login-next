<script setup lang="ts">
import { ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { AppleButton, AppleDialog, AppleInput, AppleSegmentedControl } from 'apptify'
import type { Settings, Service, Save } from './client'
const open = defineModel<boolean>({ required: true })
const props = defineProps<{ settings: Settings; save: Save }>()
const services: { value: Service; label: string }[] = [
  { value: 'sushe', label: '宿舍' }, { value: 'lgn', label: 'lgn' },
  { value: 'lgn6', label: 'lgn6' }, { value: 'wlgn', label: 'wlgn' },
]
const editing = ref<Partial<Record<Service, string>>>({})
const inputs = ref<Partial<Record<Service, string>>>({})
const saving = ref<Partial<Record<Service, boolean>>>({})
const groupErrors = ref<Partial<Record<Service, string>>>({})
const modes = [{ value: 'http', label: 'HTTP 轮询' }, { value: 'tcp_keep_alive', label: 'TCP 保活 (Beta)' }]
const auth = [{ value: 'dual', label: 'IPv4 + IPv6' }, { value: 'lgn6-only', label: '仅 lgn6' }]
const levels = [{ value: 'debug', label: '调试' }, { value: 'info', label: '信息' }, { value: 'warn', label: '警告' }, { value: 'error', label: '错误' }]
type Endpoint = 'ipv4TestUrl' | 'ipv6TestUrl'
const feedback = ref<Partial<Record<Endpoint, { url: string; mark: string }>>>({})
const testing = ref('')
const families = [{key: 'ipv4TestUrl', label: 'IPv4'}, {key: 'ipv6TestUrl', label: 'IPv6'}] as const
const draft = ref(JSON.parse(JSON.stringify(props.settings)) as Settings)
watch(open, visible => {
  if (visible) {
    draft.value = JSON.parse(JSON.stringify(props.settings))
    feedback.value = {}
    editing.value = {}
    inputs.value = {}
    groupErrors.value = {}
  }
})
async function saveField<K extends keyof Settings>(key: K, value: Settings[K]) {
  await props.save({ [key]: value })
}
function edit(key: Service, address: string) {
  editing.value[key] = address
  inputs.value[key] = address
  delete groupErrors.value[key]
}
function reset(key: Service) {
  delete editing.value[key]
  delete inputs.value[key]
}
async function changeGroup(key: Service, change: (group: string[]) => string[]) {
  if (saving.value[key]) return false
  saving.value[key] = true
  try {
    const ok = await props.save(s => ({ addressGroups: { ...s.addressGroups, [key]: change(s.addressGroups[key]) } }))
    groupErrors.value[key] = ok ? '' : '保存失败，请检查地址或重复项。'
    return ok
  } finally { saving.value[key] = false }
}
async function submitAddress(key: Service) {
  const value = inputs.value[key]?.trim()
  const previous = editing.value[key]
  if (!value) return
  if (await changeGroup(key, g => previous ? g.map(a => a === previous ? value : a) : [...g, value])) reset(key)
}
async function removeAddress(key: Service, address: string) {
  if (await changeGroup(key, g => g.filter(a => a !== address)) && editing.value[key] === address) reset(key)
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
</script>
<template>
  <AppleDialog v-model="open" class="campus-dialog settings-dialog" title="高级设置" :width="620" :show-footer="false">
    <div class="advanced">
      <div class="segment-row">
        <span>认证模式</span>
        <AppleSegmentedControl aria-label="认证模式" :items="auth" :model-value="settings.authMode"
          @change="v => saveField('authMode', v as Settings['authMode'])" />
      </div>
      <div class="segment-row">
        <span>日志等级</span>
        <AppleSegmentedControl aria-label="日志等级" :items="levels" :model-value="settings.logLevel"
          @change="v => saveField('logLevel', v as Settings['logLevel'])" />
      </div>

      <section class="address-groups" aria-label="认证地址群组">
        <div v-for="{ value: key, label } in services" :key="key" class="address-group" role="group" :aria-label="label + ' 地址群组'">
          <strong>{{ label }}</strong>
          <div>
            <div v-if="settings.addressGroups[key].length" class="group-members">
              <span v-for="address in settings.addressGroups[key]" :key="address" class="group-member">
                <button type="button" :title="'编辑 ' + address" :aria-label="'编辑 ' + address" :disabled="saving[key]"
                  @click="edit(key, address)">{{ address }}</button>
                <button type="button" :aria-label="'删除 ' + address" :title="'删除 ' + address" :disabled="saving[key]"
                  @click="removeAddress(key, address)">×</button>
              </span>
            </div>
            <form class="group-editor" @submit.prevent="submitAddress(key)">
              <AppleInput v-model="inputs[key]" :aria-label="label + ' 地址'" :disabled="saving[key]"
                placeholder="IP、域名或 HTTP(S) 地址" spellcheck="false" @keydown.esc.stop="reset(key)" />
              <AppleButton type="submit" variant="outline" :disabled="saving[key] || !inputs[key]?.trim()">{{ editing[key] ? '保存' : '添加' }}</AppleButton>
              <AppleButton v-if="editing[key]" variant="outline" :disabled="saving[key]" @click="reset(key)">取消</AppleButton>
            </form>
            <p v-if="groupErrors[key]" class="tip" role="alert">{{ groupErrors[key] }}</p>
          </div>
        </div>
      </section>

      <div v-for="{ key, label } in families" :key="key" class="endpoint">
        <AppleInput v-model="draft[key]" :label="label + ' 测试网址'" placeholder="IP、域名或 HTTP(S) 地址"
          @change="v => saveField(key, String(v).trim())" />
        <AppleButton variant="outline" :loading="testing === key" :disabled="!!testing"
          :data-result="feedback[key]?.url === draft[key].trim() ? feedback[key]?.mark : ''"
          :aria-label="label + ' 测试 ' + (feedback[key]?.url === draft[key].trim() ? feedback[key]?.mark : '')"
          @click="test(key)">测试</AppleButton>
      </div>

      <div class="monitor-settings">
        <div class="segment-row">
          <span>后台检测方式</span>
          <AppleSegmentedControl aria-label="后台检测方式" :items="modes" :model-value="settings.monitorMode"
            @change="v => saveField('monitorMode', v as Settings['monitorMode'])" />
        </div>
        <p v-if="settings.monitorMode === 'tcp_keep_alive'" class="tip">利用 TCP Keep-alive 特性探测网络状态，更省流量更省电。</p>
      </div>
    </div>
  </AppleDialog>
</template>
